//! The Windows dialog for choosing a file to open, without the wait at its end.
//!
//! When the user accepts or cancels, the dialog disappears at once, but Windows
//! may take another five seconds before it returns to the program. This has been
//! seen with every program that shows this dialog, and shell extensions may be
//! the reason. [`OpenDialog`] therefore tells the file as soon as the user has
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
use std::path::PathBuf;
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
    FOS_FORCEFILESYSTEM, FileOpenDialog, IFileDialog, IFileDialogEvents, IFileDialogEvents_Impl,
    IFileOpenDialog, IShellItem, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
use windows_core::{HSTRING, Interface, PCWSTR, Ref, Result, implement};

/// A dialog that asks for a file to open.
///
/// Dropping this does not close it.
pub struct OpenDialog(Arc<State>);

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

impl OpenDialog {
    /// Shows the dialog in front of the window `owner`, which takes no input meanwhile.
    ///
    /// `chosen` gets the file on another thread. If the user cancels, it is never called.
    ///
    /// # Errors
    ///
    /// Fails if `owner` is no window of Windows or if there is no thread to be had.
    pub fn show(
        owner: &impl HasWindowHandle,
        texts: Texts,
        chosen: impl FnOnce(PathBuf) + Send + 'static,
    ) -> io::Result<Self> {
        let handle = owner
            .window_handle()
            .map_err(|e| io::Error::other(e.to_string()))?;
        let RawWindowHandle::Win32(owner) = handle.as_raw() else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        Self::start(owner.hwnd.get(), texts, chosen)
    }

    /// Shows the dialog; with 0 as the `owner` it belongs to no window.
    fn start(
        owner: isize,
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
            .name("open dialog".into())
            .spawn(move || {
                // Without a dialog there is no file, just as if the user had cancelled.
                let _ = run(owner, &title, &filters, events);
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
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(title)?;
        dialog.SetFileTypes(&filters)?;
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
        BM_CLICK, GetDlgItem, IDCANCEL, IDOK, IsWindowVisible, PostMessageW, SendMessageW,
        WM_SETTEXT,
    };

    use super::*;

    /// Far less than Windows can take to end the dialog, and far more than it should need.
    const SOON: Duration = Duration::from_secs(2);
    /// The field for the name of the file, `cmb13` in `dlgs.h`.
    const NAME: i32 = 0x47c;

    fn wait_until(what: &str, is_done: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_done() {
            assert!(start.elapsed() < Duration::from_secs(10), "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn show() -> (OpenDialog, Receiver<PathBuf>) {
        let (tx, rx) = mpsc::channel();
        let texts = Texts {
            title: "Test of blatt-dialog",
            filters: &[("Manifests", "*.toml"), ("All files", "*.*")],
        };
        let dialog = OpenDialog::start(0, texts, move |path| tx.send(path).unwrap()).unwrap();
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

    impl OpenDialog {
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

        fn type_name(&self, path: &Path) {
            let text = HSTRING::from(path);
            let at = LPARAM(text.as_ptr() as isize);
            // SAFETY: The text ends with a zero and lives until the message has been handled.
            unsafe { SendMessageW(self.control(NAME), WM_SETTEXT, None, Some(at)) };
        }
    }

    #[test]
    #[ignore = "shows a dialog on the desktop"]
    fn the_file_arrives_before_windows_has_ended_the_dialog() {
        let (dialog, chosen) = show();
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
        let (dialog, chosen) = show();
        let start = Instant::now();
        dialog.click(IDCANCEL.0);
        wait_until("still open", || !dialog.is_open());
        assert!(start.elapsed() < SOON);
        let (again, _) = show();
        again.click(IDCANCEL.0);
        let end = chosen.recv_timeout(Duration::from_secs(20));
        assert_eq!(end, Err(RecvTimeoutError::Disconnected), "no file");
    }
}
