//! The print dialog of Windows, and printing with GDI.
#![expect(unsafe_code, reason = "Windows prints only through its C interface")]
#![warn(clippy::undocumented_unsafe_blocks)]

use std::ffi::c_void;
use std::path::Path;
use std::{io, mem, ptr, thread};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{
    ERROR_CANCELLED, ERROR_PRINT_CANCELLED, ERROR_SUCCESS, GetLastError, GlobalFree, HGLOBAL, HWND,
    SetLastError,
};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, COLORONCOLOR, CreateDCW, DEVMODE_FIELD_FLAGS, DEVMODEW,
    DIB_RGB_COLORS, DM_COLLATE, DM_COPIES, DM_DUPLEX, DM_ORIENTATION, DM_OUT_BUFFER,
    DMCOLLATE_FALSE, DMCOLLATE_TRUE, DMDUP_HORIZONTAL, DMDUP_VERTICAL, DMORIENT_LANDSCAPE,
    DMORIENT_PORTRAIT, DeleteDC, GDI_ERROR, GET_DEVICE_CAPS_INDEX, GetDeviceCaps, HDC, HORZRES,
    LOGPIXELSX, LOGPIXELSY, PHYSICALHEIGHT, PHYSICALOFFSETX, PHYSICALOFFSETY, PHYSICALWIDTH,
    RGBQUAD, ResetDCW, SRCCOPY, SetStretchBltMode, StretchDIBits, VERTRES,
};
use windows::Win32::Graphics::Printing::{
    ClosePrinter, DocumentPropertiesW, EnumPrintersW, OpenPrinterW, PRINTER_ENUM_CONNECTIONS,
    PRINTER_ENUM_LOCAL, PRINTER_HANDLE,
};
use windows::Win32::Storage::Xps::{
    AbortDoc, DC_COLLATE, DC_COPIES, DOCINFOW, DeviceCapabilitiesW, EndDoc, EndPage,
    PRINTER_DEVICE_CAPABILITIES, StartDocW, StartPage,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Controls::Dialogs::{
    DEVNAMES, PD_ALLPAGES, PD_COLLATE, PD_CURRENTPAGE, PD_HIDEPRINTTOFILE, PD_NOSELECTION,
    PD_NOWARNING, PD_PAGENUMS, PD_RESULT_PRINT, PRINTDLGEXW, PRINTPAGERANGE, PrintDlgExW,
    START_PAGE_GENERAL,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::job::{Error, Printer};
use crate::order::{Copies, Selection};
use crate::paper::{Area, Paper};
use crate::picture::Picture;

/// Most ranges of pages that the dialog takes, such as “1-3, 7, 9-12”.
const MAX_RANGES: usize = 64;

/// The window that the dialog belongs to and that takes no input meanwhile.
#[derive(Debug, Clone, Copy)]
pub struct Owner(isize);

impl Owner {
    /// Takes a window by its handle, which has to exist until the dialog has been answered.
    ///
    /// # Errors
    ///
    /// Fails if it is no window of Windows.
    pub fn new(window: &impl HasWindowHandle) -> io::Result<Self> {
        let handle = window
            .window_handle()
            .map_err(|e| io::Error::other(e.to_string()))?;
        match handle.as_raw() {
            RawWindowHandle::Win32(window) => Ok(Self(window.hwnd.get())),
            _ => Err(io::ErrorKind::Unsupported.into()),
        }
    }
}

/// What the user has chosen in the dialog.
#[derive(Debug, Clone)]
pub struct Choice {
    pub target: Target,
    pub selection: Selection,
    /// The copies that the printer leaves to the program.
    pub copies: Copies,
}

/// A printer with the settings of its driver.
#[derive(Debug, Clone)]
pub struct Target {
    name: HSTRING,
    port: HSTRING,
    settings: Settings,
}

impl Target {
    /// Returns the printer of this name with its usual settings.
    ///
    /// # Errors
    ///
    /// Fails if there is no such printer or if it does not tell its settings.
    pub fn named(name: &str) -> Result<Self, Error> {
        let name = HSTRING::from(name);
        Ok(Self {
            settings: Settings::of_printer(&name)?,
            name,
            port: HSTRING::new(),
        })
    }

    /// Returns the name of the printer as Windows shows it.
    pub fn name(&self) -> String {
        self.name.to_string_lossy()
    }

    /// Returns whether both sides of the paper are printed on.
    pub fn prints_on_both_sides(&self) -> bool {
        let settings = self.settings.get();
        settings.dmFields.contains(DM_DUPLEX)
            && [DMDUP_VERTICAL, DMDUP_HORIZONTAL].contains(&settings.dmDuplex)
    }

    /// Lets the printer make the copies if it can, and returns those that are left to do.
    ///
    /// That way the pages are drawn and sent only once.
    fn take_over(&mut self, copies: Copies) -> Copies {
        let most = self.capability(DC_COPIES);
        let is_able = i64::from(copies.count) <= i64::from(most)
            && (!copies.is_collated || self.capability(DC_COLLATE) == 1);
        let printed = if copies.count > 1 && is_able {
            copies.count
        } else {
            1
        };
        // What the dialog has left here must not multiply the copies made by the program.
        let settings = self.settings.get_mut();
        settings.dmFields |= DM_COPIES | DM_COLLATE;
        settings.Anonymous1.Anonymous1.dmCopies = i16::try_from(printed).unwrap_or(1);
        settings.dmCollate = if copies.is_collated {
            DMCOLLATE_TRUE
        } else {
            DMCOLLATE_FALSE
        };
        if printed == copies.count {
            Copies::ONE
        } else {
            copies
        }
    }

    /// Asks the driver for a number; -1 if it does not know.
    fn capability(&self, which: PRINTER_DEVICE_CAPABILITIES) -> i32 {
        let settings = self.settings.get();
        // SAFETY: Names and settings are valid, and these questions have no other answer than
        // the number, so nothing is written.
        unsafe { DeviceCapabilitiesW(&self.name, &self.port, which, None, Some(settings)) }
    }
}

/// A `DEVMODEW` with the data of the driver behind it.
#[derive(Debug, Clone)]
struct Settings(Vec<u32>);

impl Settings {
    /// Makes room for `size` bytes, or for the part that all drivers share if that is more.
    fn with_room(size: usize) -> Self {
        let size = size.max(size_of::<DEVMODEW>());
        const { assert!(align_of::<DEVMODEW>() <= align_of::<u32>()) }
        Self(vec![0; size.div_ceil(size_of::<u32>())])
    }

    fn of_printer(name: &HSTRING) -> Result<Self, Error> {
        let mut printer = PRINTER_HANDLE::default();
        // SAFETY: The name ends with a zero, and the handle is written to a valid place.
        unsafe { OpenPrinterW(name, &mut printer, None) }
            .map_err(|e| Error::Printer(e.message()))?;
        let ask = |output: Option<*mut DEVMODEW>, mode: u32| {
            // SAFETY: The printer is open. `output` has the size that the driver has asked for.
            unsafe { DocumentPropertiesW(None, printer, name, output, None, mode) }
        };
        let size = ask(None, 0);
        let mut settings = Self::with_room(usize::try_from(size).unwrap_or(0));
        let done = if size > 0 {
            ask(Some(settings.get_mut()), DM_OUT_BUFFER.0)
        } else {
            size
        };
        let result = if done >= 0 {
            Ok(settings)
        } else {
            Err(last_error())
        };
        // SAFETY: The printer is open and not used any more.
        let _ = unsafe { ClosePrinter(printer) };
        result
    }

    fn get(&self) -> &DEVMODEW {
        // SAFETY: The buffer is large enough and aligned, and a DEVMODEW has only numbers,
        // for which every value is valid.
        unsafe { &*self.0.as_ptr().cast() }
    }

    fn get_mut(&mut self) -> &mut DEVMODEW {
        // SAFETY: As in `get`.
        unsafe { &mut *self.0.as_mut_ptr().cast() }
    }

    fn has(&self, field: DEVMODE_FIELD_FLAGS) -> bool {
        self.get().dmFields.contains(field)
    }

    fn is_wide(&self) -> bool {
        // SAFETY: Printers use this part of the union, and it has only numbers.
        let orientation = unsafe { self.get().Anonymous1.Anonymous1.dmOrientation };
        self.has(DM_ORIENTATION) && orientation == DMORIENT_LANDSCAPE as i16
    }

    fn set_wide(&mut self, is_wide: bool) {
        let settings = self.get_mut();
        settings.dmFields |= DM_ORIENTATION;
        settings.Anonymous1.Anonymous1.dmOrientation = if is_wide {
            DMORIENT_LANDSCAPE as i16
        } else {
            DMORIENT_PORTRAIT as i16
        };
    }
}

/// Memory that the dialog has allocated and that the caller has to free.
struct Global(HGLOBAL);

impl Global {
    /// Returns a copy of the content, in whole numbers of four bytes; the rest is zero.
    fn read(&self) -> Option<Vec<u32>> {
        if self.0.is_invalid() {
            return None;
        }
        // SAFETY: The memory belongs to this, is not written to by anybody, and is unlocked
        // after it has been copied. The copy has room for all of it.
        unsafe {
            let size = GlobalSize(self.0);
            let from = GlobalLock(self.0);
            if from.is_null() {
                return None;
            }
            let mut copy = vec![0u32; size.div_ceil(size_of::<u32>())];
            ptr::copy_nonoverlapping(from.cast::<u8>(), copy.as_mut_ptr().cast(), size);
            let _ = GlobalUnlock(self.0);
            Some(copy)
        }
    }
}

impl Drop for Global {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: The dialog has left it to the caller, and nobody uses it after this.
            let _ = unsafe { GlobalFree(Some(self.0)) };
        }
    }
}

/// COM on this thread, from the creation of this until it is dropped.
struct Com;

impl Com {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: Has no requirements; what succeeds is undone in `drop`, on the same thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
            .ok()
            .map(|()| Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `new` has succeeded. The only owner is `ask`, which drops this last.
        unsafe { CoUninitialize() }
    }
}

/// The pages that the dialog offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    /// How many there are to choose from.
    pub pages: u32,
    /// The one that is being read, counted from 0.
    pub current: u32,
    /// Whether the dialog begins with this page instead of all.
    ///
    /// The dialog of Windows 11 has no other way to print it than to enter its number.
    pub begins_with_current: bool,
}

/// Shows the print dialog in front of `owner` and waits for the answer.
///
/// Returns `None` if the user cancels.
///
/// # Errors
///
/// Fails if there is no printer or if Windows cannot show the dialog.
pub fn choose(owner: Owner, offer: Offer) -> Result<Option<Choice>, Error> {
    // The dialog ties its thread to that of the owner: if one of them did not look after its
    // windows, the other would hang. So its thread ends with it, before the long work begins.
    let dialog = thread::Builder::new()
        .name("print dialog".into())
        .spawn(move || ask(owner, offer))
        .map_err(|e| Error::Printer(e.to_string()))?;
    let answer = dialog.join();
    answer.unwrap_or_else(|_| Err(Error::Printer("the dialog has failed".into())))
}

fn ask(owner: Owner, offer: Offer) -> Result<Option<Choice>, Error> {
    if !has_printer() {
        return Err(Error::NoPrinter);
    }
    let failed = |e: windows::core::Error| Error::Printer(e.message());
    let _com = Com::new().map_err(failed)?;
    let mut ranges = [PRINTPAGERANGE::default(); MAX_RANGES];
    let last = offer.pages.max(1);
    let (first_choice, used) = if offer.begins_with_current {
        // The dialog counts from 1.
        let page = offer.current.saturating_add(1).min(last);
        ranges[0] = PRINTPAGERANGE {
            nFromPage: page,
            nToPage: page,
        };
        (PD_PAGENUMS, 1)
    } else {
        (PD_ALLPAGES, 0)
    };
    let mut dialog = PRINTDLGEXW {
        lStructSize: size_of::<PRINTDLGEXW>() as u32,
        hwndOwner: HWND(owner.0 as *mut c_void),
        // Errors go to the caller, not into a box of their own. Without the flag for copies,
        // older dialogs offer them for every printer; that of Windows 11 asks the driver.
        Flags: first_choice | PD_NOSELECTION | PD_HIDEPRINTTOFILE | PD_NOWARNING | PD_COLLATE,
        nPageRanges: used,
        nMaxPageRanges: MAX_RANGES as u32,
        lpPageRanges: ranges.as_mut_ptr(),
        nMinPage: 1,
        nMaxPage: last,
        nCopies: 1,
        nStartPage: START_PAGE_GENERAL,
        ..Default::default()
    };
    // SAFETY: The structure is complete, its size is right, and the ranges outlive the call.
    // The owner is a window by the promise of `Owner::new`; any other handle is an error.
    let shown = unsafe { PrintDlgExW(&mut dialog) };
    // Both are to be freed even if there is an error.
    let (settings, names) = (Global(dialog.hDevMode), Global(dialog.hDevNames));
    shown.map_err(failed)?;
    if dialog.dwResultAction != PD_RESULT_PRINT {
        return Ok(None);
    }
    let selection = if dialog.Flags.contains(PD_CURRENTPAGE) {
        Selection::Current(offer.current)
    } else if dialog.Flags.contains(PD_PAGENUMS) {
        let used = ranges.iter().take(dialog.nPageRanges as usize);
        let from_0 = |page: u32| page.saturating_sub(1);
        Selection::Ranges(
            used.map(|r| (from_0(r.nFromPage), from_0(r.nToPage)))
                .collect(),
        )
    } else {
        Selection::All
    };
    let copies = Copies {
        count: dialog.nCopies.max(1),
        is_collated: dialog.Flags.contains(PD_COLLATE),
    };
    let mut target = target(&settings, &names)
        .ok_or_else(|| Error::Printer("the dialog names no printer".into()))?;
    Ok(Some(Choice {
        copies: target.take_over(copies),
        target,
        selection,
    }))
}

/// Reads what the dialog tells about the printer.
fn target(settings: &Global, names: &Global) -> Option<Target> {
    let mut settings = Settings(settings.read()?);
    let room = Settings::with_room(0).0.len();
    if settings.0.len() < room {
        settings.0.resize(room, 0);
    }
    let names = names.read()?;
    let mut units: Vec<u16> = Vec::with_capacity(names.len() * 2);
    for number in &names {
        let [a, b, c, d] = number.to_ne_bytes();
        units.extend([u16::from_ne_bytes([a, b]), u16::from_ne_bytes([c, d])]);
    }
    // The structure begins with the places of driver, printer and port, counted in characters.
    const { assert!(mem::offset_of!(DEVNAMES, wDeviceOffset) == 2) }
    const { assert!(mem::offset_of!(DEVNAMES, wOutputOffset) == 4) }
    let text = |field: usize| {
        let rest = units.get(usize::from(*units.get(field)?)..)?;
        let end = rest.iter().position(|&unit| unit == 0)?;
        Some(HSTRING::from_wide(&rest[..end]))
    };
    Some(Target {
        name: text(1)?,
        port: text(2)?,
        settings,
    })
}

fn has_printer() -> bool {
    let (mut size, mut count) = (0, 0);
    let kinds = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    // SAFETY: Without a buffer, this only writes the size of the list to a valid place.
    let _ = unsafe { EnumPrintersW(kinds, PCWSTR::null(), 4, None, &mut size, &mut count) };
    size > 0
}

/// A document that is being printed with GDI.
pub struct WindowsPrinter {
    dc: HDC,
    settings: Settings,
    /// Whether all pages keep the orientation of the first one.
    keeps_orientation: bool,
    has_pages: bool,
    /// Whether the document has begun and not ended.
    is_open: bool,
}

impl WindowsPrinter {
    /// Begins a document, which the queue of the printer shows under the name `title`.
    ///
    /// With `output`, a printer that writes files does not ask for the name of the file. If it
    /// does ask, this waits for the answer.
    ///
    /// # Errors
    ///
    /// Fails if the printer is not there or does not take the document, and with
    /// [`Error::Cancelled`] if the user names no file.
    pub fn start(target: &Target, title: &str, output: Option<&Path>) -> Result<Self, Error> {
        clear_error();
        // SAFETY: Names and settings are valid during the call, which copies them.
        let dc = unsafe {
            CreateDCW(
                w!("WINSPOOL"),
                &target.name,
                PCWSTR::null(),
                Some(target.settings.get()),
            )
        };
        if dc.is_invalid() {
            return Err(last_error());
        }
        let mut printer = Self {
            dc,
            settings: target.settings.clone(),
            keeps_orientation: target.prints_on_both_sides(),
            has_pages: false,
            is_open: false,
        };
        let title = HSTRING::from(title);
        let output = output.map(HSTRING::from);
        let document = DOCINFOW {
            cbSize: size_of::<DOCINFOW>() as i32,
            lpszDocName: PCWSTR(title.as_ptr()),
            lpszOutput: output
                .as_ref()
                .map_or(PCWSTR::null(), |o| PCWSTR(o.as_ptr())),
            ..Default::default()
        };
        clear_error();
        // SAFETY: The device context is valid, and all texts outlive the call.
        check(unsafe { StartDocW(printer.dc, &document) })?;
        printer.is_open = true;
        Ok(printer)
    }

    /// Asks for paper of the other orientation. If the driver does not have it, nothing changes.
    fn turn_paper(&mut self, is_wide: bool) {
        let before = self.settings.is_wide();
        self.settings.set_wide(is_wide);
        // SAFETY: The device context is valid and between two pages, and the settings are those
        // it was made with except for the orientation.
        let dc = unsafe { ResetDCW(self.dc, self.settings.get()) };
        if dc.is_invalid() {
            self.settings.set_wide(before);
        }
    }

    fn paper(&self) -> Paper {
        let ask = |what: GET_DEVICE_CAPS_INDEX| {
            // SAFETY: The device context is valid.
            let answer = unsafe { GetDeviceCaps(Some(self.dc), what) };
            u32::try_from(answer).unwrap_or(0)
        };
        Paper {
            size: (ask(PHYSICALWIDTH), ask(PHYSICALHEIGHT)),
            margin: (ask(PHYSICALOFFSETX), ask(PHYSICALOFFSETY)),
            printable: (ask(HORZRES), ask(VERTRES)),
            dpi: (ask(LOGPIXELSX), ask(LOGPIXELSY)),
        }
    }
}

impl Printer for WindowsPrinter {
    fn begin_page(&mut self, is_wide: bool) -> Result<Paper, Error> {
        // On a sheet with two sides, the back cannot have another orientation than the front:
        // Windows would leave it empty and take a new sheet.
        let is_fixed = self.keeps_orientation && self.has_pages;
        if self.settings.is_wide() != is_wide && !is_fixed {
            self.turn_paper(is_wide);
        }
        self.has_pages = true;
        clear_error();
        // SAFETY: The device context is valid and has an open document.
        check(unsafe { StartPage(self.dc) })?;
        // SAFETY: As before. With this mode, every pixel becomes a block of dots.
        unsafe { SetStretchBltMode(self.dc, COLORONCOLOR) };
        Ok(self.paper())
    }

    fn draw(&mut self, picture: &Picture<'_>, area: Area) -> Result<(), Error> {
        let bitmap = Bitmap::describe(picture);
        let number = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
        clear_error();
        // SAFETY: The device context is valid. The description matches the bytes, whose rows are
        // padded as expected, and lives as long as the call.
        let rows = unsafe {
            StretchDIBits(
                self.dc,
                number(area.x),
                number(area.y),
                number(area.width),
                number(area.height),
                0,
                0,
                number(picture.width),
                number(picture.height),
                Some(picture.bytes.as_ptr().cast()),
                ptr::from_ref(&bitmap).cast(),
                DIB_RGB_COLORS,
                SRCCOPY,
            )
        };
        if rows == GDI_ERROR {
            return Err(last_error());
        }
        check(rows)
    }

    fn end_page(&mut self) -> Result<(), Error> {
        clear_error();
        // SAFETY: The device context is valid and has an open page.
        check(unsafe { EndPage(self.dc) })
    }

    fn finish(mut self) -> Result<(), Error> {
        clear_error();
        // SAFETY: The device context is valid and has an open document without an open page.
        check(unsafe { EndDoc(self.dc) })?;
        self.is_open = false;
        Ok(())
    }
}

impl Drop for WindowsPrinter {
    fn drop(&mut self) {
        // SAFETY: The device context is valid until the end of this, and nobody else has it.
        unsafe {
            if self.is_open {
                AbortDoc(self.dc);
            }
            let _ = DeleteDC(self.dc);
        }
    }
}

/// A `BITMAPINFO` with room for all shades of gray.
#[repr(C)]
struct Bitmap {
    header: BITMAPINFOHEADER,
    colors: [RGBQUAD; 256],
}

impl Bitmap {
    fn describe(picture: &Picture<'_>) -> Self {
        const { assert!(mem::offset_of!(Bitmap, colors) == mem::offset_of!(BITMAPINFO, bmiColors)) }
        Self {
            header: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: picture.width as i32,
                // Negative, because the first row is on top.
                biHeight: -(picture.height as i32),
                biPlanes: 1,
                biBitCount: if picture.is_gray { 8 } else { 24 },
                ..Default::default()
            },
            colors: std::array::from_fn(|value| RGBQUAD {
                rgbBlue: value as u8,
                rgbGreen: value as u8,
                rgbRed: value as u8,
                rgbReserved: 0,
            }),
        }
    }
}

/// Returns an error if a function of GDI says so by a number that is not positive.
fn check(result: i32) -> Result<(), Error> {
    if result > 0 {
        Ok(())
    } else {
        Err(last_error())
    }
}

/// Forgets errors of earlier calls, because not every function of GDI that fails sets one.
fn clear_error() {
    // SAFETY: Has no requirements.
    unsafe { SetLastError(ERROR_SUCCESS) };
}

fn last_error() -> Error {
    // SAFETY: Has no requirements.
    match unsafe { GetLastError() } {
        ERROR_CANCELLED | ERROR_PRINT_CANCELLED => Error::Cancelled,
        ERROR_SUCCESS => Error::Printer("it does not take the document".into()),
        error => Error::Printer(error.to_hresult().message()),
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc};

    use super::*;

    /// Memory as the dialog returns it.
    fn global(units: &[u16]) -> Global {
        // SAFETY: The memory is new, locked while it is written, and as large as the copy.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units)).unwrap();
            let to = GlobalLock(memory);
            assert!(!to.is_null());
            ptr::copy_nonoverlapping(units.as_ptr(), to.cast(), units.len());
            let _ = GlobalUnlock(memory);
            Global(memory)
        }
    }

    /// Settings of a driver with this data of its own behind the shared part.
    fn settings(own: &[u16]) -> Global {
        let mut units = vec![0; size_of::<DEVMODEW>() / 2];
        units.extend(own);
        global(&units)
    }

    /// Names in the layout of the dialog: offsets of driver, printer and port, then the texts.
    fn names(printer: &str) -> Global {
        let texts = ["winspool", printer, "Ne00:"];
        let mut units = vec![0; 4];
        for (i, text) in texts.into_iter().enumerate() {
            units[i] = units.len() as u16;
            units.extend(text.encode_utf16().chain([0]));
        }
        global(&units)
    }

    #[test]
    fn printer_and_settings_are_read_from_the_dialog() {
        let found = target(&settings(&[7, 8, 9]), &names("Drucker im Büro")).unwrap();
        assert_eq!(found.name(), "Drucker im Büro");
        assert_eq!(found.port.to_string_lossy(), "Ne00:");
        // What the driver keeps for itself has to come along.
        let first = size_of::<DEVMODEW>() / 4;
        assert!(found.settings.0[first..].starts_with(&[7 | 8 << 16, 9]));
        assert!(!found.prints_on_both_sides());
    }

    #[test]
    fn a_dialog_without_an_answer_names_no_printer() {
        let nothing = || Global(HGLOBAL::default());
        assert!(target(&nothing(), &names("Drucker")).is_none());
        assert!(target(&settings(&[]), &nothing()).is_none());
        // An offset that leads out of the memory.
        assert!(target(&settings(&[]), &global(&[4, 900, 4, 0, 65, 0])).is_none());
    }

    #[test]
    fn paper_is_turned_in_the_settings_only() {
        let mut settings = Settings::with_room(0);
        assert!(!settings.is_wide());
        settings.set_wide(true);
        assert!(settings.is_wide() && settings.has(DM_ORIENTATION));
        settings.set_wide(false);
        assert!(!settings.is_wide());
    }

    #[test]
    #[ignore = "needs the printer “Microsoft Print to PDF”"]
    fn a_printer_that_makes_no_copies_leaves_them_to_the_program() {
        let mut target = Target::named("Microsoft Print to PDF").unwrap();
        let copies = Copies {
            count: 3,
            is_collated: true,
        };
        assert_eq!(target.take_over(copies), copies);
        // Otherwise there would be nine.
        // SAFETY: Printers use this part of the union, and it has only numbers.
        let printed = unsafe { target.settings.get().Anonymous1.Anonymous1.dmCopies };
        assert_eq!(printed, 1);
        assert_eq!(target.take_over(Copies::ONE), Copies::ONE);
    }
}
