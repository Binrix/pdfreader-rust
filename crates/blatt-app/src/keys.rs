//! Commands, and the keys and buttons that stand for them.

use slint::platform::Key;

use blatt_pdf::MarkupKind;

use crate::Action;
use crate::marks::Ink;

/// Returns the character that `text` consists of, or `None` if it is longer or empty.
fn single_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

/// The modifier keys that are held down.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// What a key press in one of the lists in the sidebar asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKey {
    Up,
    Down,
    Left,
    Right,
    First,
    Last,
    PageUp,
    PageDown,
    /// Go to the selected row.
    Activate,
    /// Select all rows.
    All,
}

impl ListKey {
    /// Returns the meaning of a key, with or without Ctrl, or `None` if it has none.
    pub fn from_key(text: &str, ctrl: bool) -> Option<Self> {
        let key = single_char(text)?;
        let is = |k: Key| key == char::from(k);
        Some(match key {
            ' ' => Self::Activate,
            'a' | 'A' if ctrl => Self::All,
            _ if is(Key::Return) => Self::Activate,
            _ if is(Key::UpArrow) => Self::Up,
            _ if is(Key::DownArrow) => Self::Down,
            _ if is(Key::LeftArrow) => Self::Left,
            _ if is(Key::RightArrow) => Self::Right,
            _ if is(Key::Home) => Self::First,
            _ if is(Key::End) => Self::Last,
            _ if is(Key::PageUp) => Self::PageUp,
            _ if is(Key::PageDown) => Self::PageDown,
            _ => return None,
        })
    }
}

/// What the user asks for with a key, a button or the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Open,
    Save,
    SaveAs,
    /// Show the tools for changing the document, or hide them.
    ToggleEditing,
    Undo,
    Redo,
    /// Turn the selected pages clockwise; only while the tools are there.
    RotateRight,
    RotateLeft,
    /// Mark the selected text, or take a tool in hand to mark with; only while the tools are there.
    /// This goes for all of the next ones.
    Mark(MarkupKind),
    /// Take a note in hand, to put it on the page with the next click.
    TakeNote,
    /// Put a note where the context menu has opened.
    AddNote,
    /// Put the note in hand on the page, or write on the one that is selected.
    Write,
    /// Write about the marking or on the note that the context menu is about.
    WriteThere,
    /// Choose the color of the selected markings and of the tool.
    PickInk(Ink),
    /// Select the next marking or note in the document, and go there. Without the tools, only those
    /// that have something to read.
    NextMark,
    PreviousMark,
    /// Select the marking that the context menu is about.
    SelectMark,
    /// Delete that one, or the selected ones.
    DeleteMark,
    /// Delete what is selected: markings or else pages.
    Delete,
    /// Delete the selected pages, or the current one if none is selected.
    DeletePages,
    /// Move them by one place or all the way.
    MovePagesUp,
    MovePagesDown,
    MovePagesFirst,
    MovePagesLast,
    Print,
    /// The same, but the dialog begins with the current page.
    PrintPage,
    /// Move the keyboard focus to the page number.
    EnterPage,
    /// Open the search bar.
    Find,
    /// Show the list of all matches and move the keyboard focus there.
    ListMatches,
    FindNext,
    FindPrevious,
    /// Leave what is going on: a copy, the selection or the search.
    Leave,
    ToggleSidebar,
    /// Return to where the last jump began.
    Back,
    /// Undo going back.
    Forward,
    Copy,
    SelectAll,
    ZoomIn,
    ZoomOut,
    ActualSize,
    FitWidth,
    FitPage,
    /// Show two pages side by side, or one again.
    TogglePairs,
    /// Give the first page a row of its own, or a partner again.
    ToggleCover,
    /// Turn pages instead of scrolling from one to the next, or scroll again.
    TogglePaged,
    LineUp,
    LineDown,
    LineLeft,
    LineRight,
    ScreenUp,
    ScreenDown,
    Start,
    End,
}

impl Command {
    /// Returns the command for a key, or `None` if the key means nothing here.
    ///
    /// `text` is what Slint reports: the typed character, or a private
    /// character for keys such as Page Down.
    pub fn from_key(text: &str, modifiers: Modifiers) -> Option<Self> {
        let key = single_char(text)?;
        let Modifiers { ctrl, shift, alt } = modifiers;
        let is = |k: Key| key == char::from(k);
        if alt {
            return match key {
                _ if ctrl || shift => None,
                _ if is(Key::LeftArrow) => Some(Self::Back),
                _ if is(Key::RightArrow) => Some(Self::Forward),
                _ if is(Key::UpArrow) => Some(Self::MovePagesUp),
                _ if is(Key::DownArrow) => Some(Self::MovePagesDown),
                _ if is(Key::Home) => Some(Self::MovePagesFirst),
                _ if is(Key::End) => Some(Self::MovePagesLast),
                _ => None,
            };
        }
        if ctrl {
            return Some(match key.to_ascii_lowercase() {
                'o' => Self::Open,
                's' if shift => Self::SaveAs,
                's' => Self::Save,
                // The second one is what people know from the Mac.
                'z' if shift => Self::Redo,
                'z' => Self::Undo,
                'y' => Self::Redo,
                // Elsewhere there is nothing yet that could print.
                'p' if cfg!(windows) => Self::Print,
                'g' => Self::EnterPage,
                'f' if shift => Self::ListMatches,
                'f' => Self::Find,
                'c' => Self::Copy,
                'a' => Self::SelectAll,
                // On US keyboards plus needs Shift, and Ctrl with the bare key is what people press.
                '+' | '=' => Self::ZoomIn,
                '-' | '_' => Self::ZoomOut,
                '0' => Self::ActualSize,
                '1' => Self::FitPage,
                '2' => Self::FitWidth,
                '3' => Self::TogglePairs,
                '4' => Self::TogglePaged,
                _ if is(Key::Home) => Self::Start,
                _ if is(Key::End) => Self::End,
                _ => return None,
            });
        }
        Some(match key {
            // With Caps Lock on, only the modifier tells.
            'e' | 'E' if !shift => Self::ToggleEditing,
            'r' | 'R' if shift => Self::RotateLeft,
            'r' | 'R' => Self::RotateRight,
            'h' | 'H' if !shift => Self::Mark(MarkupKind::Highlight),
            'u' | 'U' if !shift => Self::Mark(MarkupKind::Underline),
            's' | 'S' if !shift => Self::Mark(MarkupKind::StrikeOut),
            'n' | 'N' if !shift => Self::TakeNote,
            _ if is(Key::Return) => Self::Write,
            'm' | 'M' if shift => Self::PreviousMark,
            'm' | 'M' => Self::NextMark,
            '1'..='4' => Self::PickInk(Ink::ALL[key as usize - '1' as usize]),
            ' ' if shift => Self::ScreenUp,
            ' ' => Self::ScreenDown,
            _ if is(Key::Escape) => Self::Leave,
            _ if is(Key::Delete) && !shift => Self::Delete,
            // The only key of that name on most keyboards for the Mac.
            _ if is(Key::Backspace) && cfg!(target_os = "macos") => Self::Delete,
            _ if is(Key::F3) && shift => Self::FindPrevious,
            _ if is(Key::F3) => Self::FindNext,
            _ if is(Key::F4) => Self::ToggleSidebar,
            _ if is(Key::UpArrow) => Self::LineUp,
            _ if is(Key::DownArrow) => Self::LineDown,
            _ if is(Key::LeftArrow) => Self::LineLeft,
            _ if is(Key::RightArrow) => Self::LineRight,
            _ if is(Key::PageUp) => Self::ScreenUp,
            _ if is(Key::PageDown) => Self::ScreenDown,
            _ if is(Key::Home) => Self::Start,
            _ if is(Key::End) => Self::End,
            _ => return None,
        })
    }
}

impl From<Action> for Command {
    fn from(action: Action) -> Self {
        match action {
            Action::Open => Self::Open,
            Action::Save => Self::Save,
            Action::SaveAs => Self::SaveAs,
            Action::ToggleEditing => Self::ToggleEditing,
            Action::Undo => Self::Undo,
            Action::Redo => Self::Redo,
            Action::RotateRight => Self::RotateRight,
            Action::RotateLeft => Self::RotateLeft,
            Action::Highlight => Self::Mark(MarkupKind::Highlight),
            Action::Underline => Self::Mark(MarkupKind::Underline),
            Action::StrikeOut => Self::Mark(MarkupKind::StrikeOut),
            Action::TakeNote => Self::TakeNote,
            Action::AddNote => Self::AddNote,
            Action::Write => Self::Write,
            Action::WriteThere => Self::WriteThere,
            Action::SelectMark => Self::SelectMark,
            Action::DeleteMark => Self::DeleteMark,
            Action::DeletePages => Self::DeletePages,
            Action::MovePagesUp => Self::MovePagesUp,
            Action::MovePagesDown => Self::MovePagesDown,
            Action::MovePagesFirst => Self::MovePagesFirst,
            Action::MovePagesLast => Self::MovePagesLast,
            Action::Print => Self::Print,
            Action::PrintPage => Self::PrintPage,
            Action::Copy => Self::Copy,
            Action::SelectAll => Self::SelectAll,
            Action::ZoomIn => Self::ZoomIn,
            Action::ZoomOut => Self::ZoomOut,
            Action::ActualSize => Self::ActualSize,
            Action::FitWidth => Self::FitWidth,
            Action::FitPage => Self::FitPage,
            Action::TogglePairs => Self::TogglePairs,
            Action::ToggleCover => Self::ToggleCover,
            Action::TogglePaged => Self::TogglePaged,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Modifiers = Modifiers {
        ctrl: true,
        shift: false,
        alt: false,
    };

    fn plain(key: impl Into<char>) -> Option<Command> {
        Command::from_key(&key.into().to_string(), Modifiers::default())
    }

    fn ctrl(key: char) -> Option<Command> {
        Command::from_key(&key.to_string(), CTRL)
    }

    #[test]
    fn navigation_keys_scroll() {
        assert_eq!(plain(Key::DownArrow), Some(Command::LineDown));
        assert_eq!(plain(Key::PageUp), Some(Command::ScreenUp));
        assert_eq!(plain(Key::Home), Some(Command::Start));
        assert_eq!(plain(Key::End), Some(Command::End));
        assert_eq!(plain(' '), Some(Command::ScreenDown));
    }

    #[test]
    fn zoom_keys_work_on_german_and_us_keyboards() {
        assert_eq!(ctrl('+'), Some(Command::ZoomIn));
        assert_eq!(ctrl('='), Some(Command::ZoomIn));
        assert_eq!(ctrl('-'), Some(Command::ZoomOut));
        assert_eq!(ctrl('0'), Some(Command::ActualSize));
    }

    #[test]
    fn the_arrangement_has_the_keys_next_to_those_of_the_zoom() {
        assert_eq!(ctrl('3'), Some(Command::TogglePairs));
        assert_eq!(ctrl('4'), Some(Command::TogglePaged));
        assert_eq!(ctrl('5'), None);
    }

    #[test]
    fn search_keys_follow_common_practice() {
        assert_eq!(ctrl('f'), Some(Command::Find));
        assert_eq!(plain(Key::F3), Some(Command::FindNext));
        let f3 = char::from(Key::F3).to_string();
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let back = Command::from_key(&f3, shift);
        let list = Command::from_key(
            "F",
            Modifiers {
                ctrl: true,
                ..shift
            },
        );
        assert_eq!(list, Some(Command::ListMatches));
        assert_eq!(back, Some(Command::FindPrevious));
        assert_eq!(plain(Key::Escape), Some(Command::Leave));
        assert_eq!(plain('f'), None);
    }

    #[test]
    fn lists_leave_other_keys_to_the_document() {
        let key = |k: Key| ListKey::from_key(&char::from(k).to_string(), false);
        assert_eq!(key(Key::DownArrow), Some(ListKey::Down));
        assert_eq!(key(Key::Return), Some(ListKey::Activate));
        assert_eq!(key(Key::PageDown), Some(ListKey::PageDown));
        assert_eq!(key(Key::F3), None);
        assert_eq!(ListKey::from_key("", false), None);
        assert_eq!(ListKey::from_key("a", false), None);
        assert_eq!(ListKey::from_key("a", true), Some(ListKey::All));
    }

    #[test]
    fn letters_need_ctrl() {
        assert_eq!(ctrl('o'), Some(Command::Open));
        // With Caps Lock on, the letter arrives in upper case.
        assert_eq!(ctrl('O'), Some(Command::Open));
        assert_eq!(ctrl('c'), Some(Command::Copy));
        assert_eq!(ctrl('a'), Some(Command::SelectAll));
        assert_eq!((plain('o'), plain('c'), plain('a')), (None, None, None));
    }

    #[test]
    fn editing_has_the_usual_keys() {
        let shifted = |key: char, ctrl| {
            let modifiers = Modifiers {
                ctrl,
                shift: true,
                alt: false,
            };
            Command::from_key(&key.to_string(), modifiers)
        };
        assert_eq!(
            (plain('e'), plain('E')),
            (Some(Command::ToggleEditing), plain('e'))
        );
        assert_eq!(ctrl('z'), Some(Command::Undo));
        assert_eq!(
            (ctrl('y'), shifted('Z', true)),
            (Some(Command::Redo), ctrl('y'))
        );
        assert_eq!(ctrl('s'), Some(Command::Save));
        assert_eq!(shifted('S', true), Some(Command::SaveAs));
        assert_eq!(plain('r'), Some(Command::RotateRight));
        assert_eq!(shifted('R', false), Some(Command::RotateLeft));
        assert_eq!(
            (ctrl('e'), ctrl('r'), shifted('E', false)),
            (None, None, None)
        );
    }

    #[test]
    fn pages_are_deleted_and_moved_with_keys_that_do_nothing_else() {
        let key = |key: Key, alt, shift| {
            let modifiers = Modifiers {
                ctrl: false,
                shift,
                alt,
            };
            Command::from_key(&char::from(key).to_string(), modifiers)
        };
        assert_eq!(plain(Key::Delete), Some(Command::Delete));
        assert_eq!(key(Key::Delete, false, true), None);
        let is_mac = cfg!(target_os = "macos");
        assert_eq!(plain(Key::Backspace).is_some(), is_mac);
        assert_eq!(key(Key::UpArrow, true, false), Some(Command::MovePagesUp));
        assert_eq!(
            key(Key::DownArrow, true, false),
            Some(Command::MovePagesDown)
        );
        assert_eq!(key(Key::Home, true, false), Some(Command::MovePagesFirst));
        assert_eq!(key(Key::End, true, false), Some(Command::MovePagesLast));
        assert_eq!(key(Key::End, true, true), None);
    }

    #[test]
    fn marking_has_letters_and_digits() {
        let mark = |kind| Some(Command::Mark(kind));
        // With Caps Lock on as well.
        assert_eq!(
            (plain('h'), plain('H')),
            (mark(MarkupKind::Highlight), plain('h'))
        );
        assert_eq!(plain('u'), mark(MarkupKind::Underline));
        assert_eq!(plain('s'), mark(MarkupKind::StrikeOut));
        assert_eq!(ctrl('s'), Some(Command::Save));
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let shifted = |key| Command::from_key(key, shift);
        assert_eq!(plain('m'), Some(Command::NextMark));
        assert_eq!(shifted("M"), Some(Command::PreviousMark));
        assert_eq!(shifted("H"), None);
        assert_eq!(plain('1'), Some(Command::PickInk(Ink::Yellow)));
        assert_eq!(plain('4'), Some(Command::PickInk(Ink::Red)));
        assert_eq!((plain('0'), plain('5')), (None, None));
    }

    #[test]
    fn printing_has_a_key_only_where_it_works() {
        assert_eq!(ctrl('p'), cfg!(windows).then_some(Command::Print));
        assert_eq!(plain('p'), None);
    }

    #[test]
    fn alt_and_the_arrows_go_back_and_forward() {
        const ALT: Modifiers = Modifiers {
            ctrl: false,
            shift: false,
            alt: true,
        };
        let key = |key: Key, modifiers| Command::from_key(&char::from(key).to_string(), modifiers);
        assert_eq!(key(Key::LeftArrow, ALT), Some(Command::Back));
        assert_eq!(key(Key::RightArrow, ALT), Some(Command::Forward));
        assert_eq!(key(Key::PageUp, ALT), None);
        assert_eq!(key(Key::LeftArrow, Modifiers { ctrl: true, ..ALT }), None);
    }

    #[test]
    fn anything_else_is_left_alone() {
        assert_eq!(Command::from_key("", Modifiers::default()), None);
        assert_eq!(Command::from_key("ab", CTRL), None);
        assert_eq!(
            Command::from_key("0", Modifiers { alt: true, ..CTRL }),
            None
        );
    }
}
