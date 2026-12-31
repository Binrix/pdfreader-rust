//! The Windows dialogs for choosing a file to open or to save, without the wait at their end.
//!
//! When the user accepts or cancels, the dialog disappears at once, but Windows
//! may take another five seconds before it returns to the program. This has been
//! seen with every program that shows this dialog, and shell extensions may be
//! the reason. [`FileDialog`] therefore tells the file as soon as the user has
//! accepted it, and leaves the rest of the dialog to a thread of its own.
//!
//! On other systems this crate is empty.
#![cfg(windows)]
#![expect(unsafe_code, reason = "Windows offers its dialogs only through COM")]
#![warn(clippy::undocumented_unsafe_blocks)]

use std::cell::Cell;
use std::ffi::{OsString, c_void};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::thread;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Ole::IOleWindow;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FDE_OVERWRITE_RESPONSE, FDE_SHAREVIOLATION_RESPONSE, FDEOR_DEFAULT, FDESVR_DEFAULT,
    FOS_FORCEFILESYSTEM, FileOpenDialog, FileSaveDialog, IFileDialog, IFileDialogEvents,
    IFileDialogEvents_Impl, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
use windows_core::{HSTRING, Interface, PCWSTR, Ref, Result, implement};

/// A dialog that asks for a file.
///
/// Dropping this does not close it.
pub struct FileDialog(Arc<State>);

#[derive(Default)]
struct State {
    /// Handle of the dialog's window, 0 until there is one.
    window: AtomicIsize,
    has_returned: AtomicBool,
}

/// What the dialog says and shows.
#[derive(Debug, Clone, Copy)]
pub struct Texts<'a> {
    pub title: &'a str,
    /// Names of the kinds of files to choose from, each with a pattern like `*.pdf`.
    pub filters: &'a [(&'a str, &'a str)],
}

/// What the user is asked for.
enum Kind {
    Open,
    Save {
        /// A name to begin with, and the folder that the dialog shows first.
        name: HSTRING,
        folder: Option<HSTRING>,
        /// What a name gets that the user types without one.
        extension: HSTRING,
    },
}

impl FileDialog {
    /// Asks for a file to open, in front of the window `owner`, which takes no input meanwhile.
    ///
    /// `chosen` gets the file on another thread. If the user cancels, it is never called.
    ///
    /// # Errors
    ///
    /// Fails if `owner` is no window of Windows or if there is no thread to be had.
    pub fn open(
        owner: &impl HasWindowHandle,
        texts: Texts,
        chosen: impl FnOnce(PathBuf) + Send + 'static,
    ) -> io::Result<Self> {
        Self::start(handle(owner)?, Kind::Open, texts, chosen)
    }

    /// Asks where to save a file, beginning with the name and the folder of `proposal`.
    ///
    /// A name without an extension gets the one of the selected kind of files, or that of
    /// `proposal`. If there is a file already, Windows asks whether to replace it, and `chosen`
    /// gets it only if the user agrees.
    /// Everything else is as with [`open`](Self::open).
    ///
    /// # Errors
    ///
    /// Fails if `owner` is no window of Windows or if there is no thread to be had.
    pub fn save(
        owner: &impl HasWindowHandle,
        texts: Texts,
        proposal: &Path,
        chosen: impl FnOnce(PathBuf) + Send + 'static,
    ) -> io::Result<Self> {
        Self::start(handle(owner)?, Kind::save(proposal), texts, chosen)
    }

    /// Shows the dialog; with 0 as the `owner` it belongs to no window.
    fn start(
        owner: isize,
        kind: Kind,
        texts: Texts,
        chosen: impl FnOnce(PathBuf) + Send + 'static,
    ) -> io::Result<Self> {
        let title = HSTRING::from(texts.title);
        let filters = texts.filters.iter();
        let filters = filters.map(|&(name, pattern)| (name.into(), pattern.into()));
        let filters: Vec<(HSTRING, HSTRING)> = filters.collect();

        let state = Arc::new(State::default());
        let events = Events {
            state: Arc::clone(&state),
            chosen: Cell::new(Some(Box::new(chosen))),
        };
        let shown = Arc::clone(&state);
        thread::Builder::new()
            .name("file dialog".into())
            .spawn(move || {
                // Without a dialog there is no file, just as if the user had cancelled.
                let _ = run(owner, &kind, &title, &filters, events);
                shown.has_returned.store(true, Ordering::Release);
            })?;
        Ok(Self(state))
    }

    /// Returns whether the user still sees the dialog, or is about to.
    pub fn is_open(&self) -> bool {
        if self.0.has_returned.load(Ordering::Acquire) {
            return false;
        }
        let window = self.0.window.load(Ordering::Acquire);
        // SAFETY: This accepts any handle, also of a window that no longer exists.
        window == 0 || unsafe { IsWindow(Some(hwnd(window))) }.as_bool()
    }
}

impl Kind {
    fn save(proposal: &Path) -> Self {
        Self::Save {
            name: proposal.file_name().unwrap_or_default().into(),
            folder: proposal.parent().map(HSTRING::from),
            extension: proposal.extension().unwrap_or_default().into(),
        }
    }
}

fn handle(window: &impl HasWindowHandle) -> io::Result<isize> {
    let handle = window
        .window_handle()
        .map_err(|e| io::Error::other(e.to_string()))?;
    match handle.as_raw() {
        RawWindowHandle::Win32(window) => Ok(window.hwnd.get()),
        _ => Err(io::ErrorKind::Unsupported.into()),
    }
}

/// COM on this thread, from the creation of this until it is dropped.
struct Com;

impl Com {
    fn new() -> Result<Self> {
        // SAFETY: Has no requirements; what succeeds is undone in `drop`, on the same thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
            .ok()
            .map(|()| Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `new` has succeeded. The only owner is `run`, which drops this last.
        unsafe { CoUninitialize() }
    }
}

/// Shows the dialog and returns when Windows is done with it.
fn run(
    owner: isize,
    kind: &Kind,
    title: &HSTRING,
    filters: &[(HSTRING, HSTRING)],
    events: Events,
) -> Result<()> {
    let _com = Com::new()?;
    let events: IFileDialogEvents = events.into();
    let filters: Vec<COMDLG_FILTERSPEC> = filters
        .iter()
        .map(|(name, pattern)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(pattern.as_ptr()),
        })
        .collect();
    // SAFETY: COM is initialized until the end of this function, and the dialog stays on this
    // thread. All texts live longer than the dialog. `Show` accepts any handle as the owner.
    unsafe {
        let class = match kind {
            Kind::Open => &FileOpenDialog,
            Kind::Save { .. } => &FileSaveDialog,
        };
        let dialog: IFileDialog = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(title)?;
        dialog.SetFileTypes(&filters)?;
        if let Kind::Save {
            name,
            folder,
            extension,
        } = kind
        {
            dialog.SetFileName(name)?;
            dialog.SetDefaultExtension(extension)?;
            // Without it, the dialog begins where the user has been the last time.
            if let Some(folder) = folder
                && let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(folder, None)
            {
                dialog.SetFolder(&folder)?;
            }
        }
        let cookie = dialog.Advise(&events)?;
        let shown = dialog.Show(Some(hwnd(owner)));
        dialog.Unadvise(cookie)?;
        shown
    }
}

fn hwnd(handle: isize) -> HWND {
    HWND(handle as *mut c_void)
}

type Chosen = Box<dyn FnOnce(PathBuf) + Send>;

/// What the dialog reports while it is on screen, always on its own thread.
#[implement(IFileDialogEvents, Agile = false)]
struct Events {
    state: Arc<State>,
    /// Taken with the first file.
    chosen: Cell<Option<Chosen>>,
}

impl IFileDialogEvents_Impl for Events_Impl {
    fn OnFileOk(&self, dialog: Ref<IFileDialog>) -> Result<()> {
        // SAFETY: The dialog calls this on its own thread and has a result while it does.
        let path = path_of(&unsafe { dialog.ok()?.GetResult() }?)?;
        if let Some(chosen) = self.chosen.take() {
            chosen(path);
        }
        Ok(())
    }

    fn OnFolderChanging(&self, _: Ref<IFileDialog>, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }

    fn OnFolderChange(&self, dialog: Ref<IFileDialog>) -> Result<()> {
        // This comes for the first time while the dialog opens.
        // SAFETY: The dialog calls this on its own thread.
        let window = unsafe { dialog.ok()?.cast::<IOleWindow>()?.GetWindow() }?;
        self.state
            .window
            .store(window.0 as isize, Ordering::Release);
        Ok(())
    }

    fn OnSelectionChange(&self, _: Ref<IFileDialog>) -> Result<()> {
        Ok(())
    }

    fn OnShareViolation(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> Result<FDE_SHAREVIOLATION_RESPONSE> {
        Ok(FDESVR_DEFAULT)
    }

    fn OnTypeChange(&self, _: Ref<IFileDialog>) -> Result<()> {
        Ok(())
    }

    fn OnOverwrite(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> Result<FDE_OVERWRITE_RESPONSE> {
        Ok(FDEOR_DEFAULT)
    }
}

fn path_of(item: &IShellItem) -> Result<PathBuf> {
    // SAFETY: On success the name is a valid text that belongs to the caller, who frees it
    // once and does not use it afterwards.
    unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = OsString::from_wide(name.as_wide());
        CoTaskMemFree(Some(name.0.cast()));
        Ok(path.into())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        BM_CLICK, EnumChildWindows, GW_ENABLEDPOPUP, GetClassNameW, GetDlgItem, GetWindow,
        IDCANCEL, IDNO, IDOK, IDYES, IsWindowVisible, PostMessageW, SendMessageW, WM_SETTEXT,
        WM_USER,
    };
    use windows_core::BOOL;

    use super::*;

    /// Far less than Windows can take to end the dialog, and far more than it should need.
    const SOON: Duration = Duration::from_secs(2);
    /// Clicks on a button of a question of Windows, `TDM_CLICK_BUTTON` in `CommCtrl.h`.
    const CLICK_BUTTON: u32 = WM_USER + 102;

    fn wait_until(what: &str, is_done: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_done() {
            assert!(start.elapsed() < Duration::from_secs(10), "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn show(kind: Kind) -> (FileDialog, Receiver<PathBuf>) {
        let (tx, rx) = mpsc::channel();
        // Names get the extension of the kind that is selected, whatever else is proposed.
        let first = match kind {
            Kind::Open => ("Manifests", "*.toml"),
            Kind::Save { .. } => ("PDF documents", "*.pdf"),
        };
        let texts = Texts {
            title: "Test of blatt-dialog",
            filters: &[first, ("All files", "*.*")],
        };
        let dialog = FileDialog::start(0, kind, texts, move |path| tx.send(path).unwrap()).unwrap();
        assert!(dialog.is_open());
        wait_until("no dialog", || {
            let window = hwnd(dialog.0.window.load(Ordering::Acquire));
            // SAFETY: This accepts any handle.
            unsafe { IsWindowVisible(window) }.as_bool()
        });
        // It takes input only once it has been filled.
        thread::sleep(Duration::from_millis(500));
        assert!(dialog.is_open());
        (dialog, rx)
    }

    impl FileDialog {
        fn control(&self, id: i32) -> HWND {
            let window = hwnd(self.0.window.load(Ordering::Acquire));
            // SAFETY: This accepts any handle.
            unsafe { GetDlgItem(Some(window), id) }.unwrap()
        }

        fn click(&self, id: i32) {
            // SAFETY: The message carries no pointers.
            unsafe { PostMessageW(Some(self.control(id)), BM_CLICK, WPARAM(0), LPARAM(0)) }
                .unwrap();
        }

        /// Returns the field for the name of the file, which has a number only while opening.
        fn name(&self) -> HWND {
            unsafe extern "system" fn find(window: HWND, found: LPARAM) -> BOOL {
                let mut class = [0; 8];
                // SAFETY: The window exists while it is being enumerated, and `found` points to
                // the variable below, which nobody else uses meanwhile.
                unsafe {
                    let length = GetClassNameW(window, &mut class) as usize;
                    let is_field = String::from_utf16_lossy(&class[..length]) == "Edit";
                    if is_field && IsWindowVisible(window).as_bool() {
                        *(found.0 as *mut HWND) = window;
                        return false.into();
                    }
                }
                true.into()
            }

            let window = hwnd(self.0.window.load(Ordering::Acquire));
            let mut found = HWND::default();
            // SAFETY: `found` outlives the call, which only ends after the last window.
            unsafe {
                let _ = EnumChildWindows(Some(window), Some(find), LPARAM(&raw mut found as isize));
            }
            assert!(!found.is_invalid(), "no field for the name");
            found
        }

        fn type_name(&self, path: &Path) {
            let text = HSTRING::from(path);
            let at = LPARAM(text.as_ptr() as isize);
            // SAFETY: The text ends with a zero and lives until the message has been handled.
            unsafe { SendMessageW(self.name(), WM_SETTEXT, None, Some(at)) };
        }
    }

    #[test]
    #[ignore = "shows a dialog on the desktop"]
    fn the_file_arrives_before_windows_has_ended_the_dialog() {
        let (dialog, chosen) = show(Kind::Open);
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        dialog.type_name(&file);
        dialog.click(IDOK.0);
        assert_eq!(chosen.recv_timeout(SOON).unwrap(), file);
        let start = Instant::now();
        wait_until("still open", || !dialog.is_open());
        assert!(start.elapsed() < SOON);
    }

    #[test]
    #[ignore = "shows a dialog on the desktop"]
    fn another_dialog_can_follow_soon_after_cancelling() {
        let (dialog, chosen) = show(Kind::Open);
        let start = Instant::now();
        dialog.click(IDCANCEL.0);
        wait_until("still open", || !dialog.is_open());
        assert!(start.elapsed() < SOON);
        let (again, _) = show(Kind::Open);
        again.click(IDCANCEL.0);
        let end = chosen.recv_timeout(Duration::from_secs(20));
        assert_eq!(end, Err(RecvTimeoutError::Disconnected), "no file");
    }

    /// Returns the window that asks something in front of the dialog.
    fn question(dialog: &FileDialog) -> Option<HWND> {
        let window = hwnd(dialog.0.window.load(Ordering::Acquire));
        // SAFETY: Both accept any handle.
        unsafe {
            let popup = GetWindow(window, GW_ENABLEDPOPUP).ok()?;
            (popup != window && IsWindowVisible(popup).as_bool()).then_some(popup)
        }
    }

    #[test]
    #[ignore = "shows a dialog on the desktop"]
    fn a_new_file_is_proposed_and_gets_its_extension() {
        let folder = std::env::temp_dir().join(format!("blatt-dialog-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (dialog, chosen) = show(Kind::save(&folder.join("Übung 1.pdf")));
        dialog.click(IDOK.0);
        assert_eq!(
            chosen.recv_timeout(SOON).unwrap(),
            folder.join("Übung 1.pdf")
        );
        wait_until("still open", || !dialog.is_open());

        let (dialog, chosen) = show(Kind::save(&folder.join("a.pdf")));
        dialog.type_name(&folder.join("b"));
        dialog.click(IDOK.0);
        assert_eq!(chosen.recv_timeout(SOON).unwrap(), folder.join("b.pdf"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    #[ignore = "shows a dialog on the desktop"]
    fn a_file_that_exists_is_chosen_only_once_the_user_has_agreed() {
        let file = std::env::temp_dir().join(format!("blatt-dialog-{}.pdf", std::process::id()));
        std::fs::write(&file, "old").unwrap();
        for agrees in [false, true] {
            let (dialog, chosen) = show(Kind::save(&file));
            dialog.click(IDOK.0);
            wait_until("no question", || question(&dialog).is_some());
            assert_eq!(chosen.recv_timeout(SOON), Err(RecvTimeoutError::Timeout));
            let answer = WPARAM(if agrees { IDYES } else { IDNO }.0 as usize);
            // SAFETY: The message carries no pointers.
            unsafe { PostMessageW(question(&dialog), CLICK_BUTTON, answer, LPARAM(0)) }.unwrap();
            if agrees {
                assert_eq!(chosen.recv_timeout(SOON).unwrap(), file);
            } else {
                wait_until("the question stays", || question(&dialog).is_none());
                assert_eq!(chosen.recv_timeout(SOON), Err(RecvTimeoutError::Timeout));
                dialog.click(IDCANCEL.0);
            }
            wait_until("still open", || !dialog.is_open());
        }
        std::fs::remove_file(&file).unwrap();
    }
}
