//! Keyboard shortcuts.

use slint::platform::Key;

/// What a key press in one of the lists in the sidebar asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKey {
    Up,
    Down,
    Left,
    Right,
    First,
    Last,
    /// Go to the selected row.
    Activate,
}

impl ListKey {
    /// Returns the meaning of a key without modifiers, or `None` if it has none.
    pub fn from_key(text: &str) -> Option<Self> {
        let mut chars = text.chars();
        let (key, None) = (chars.next()?, chars.next()) else {
            return None;
        };
        let is = |k: Key| key == char::from(k);
        Some(match key {
            ' ' => Self::Activate,
            _ if is(Key::Return) => Self::Activate,
            _ if is(Key::UpArrow) => Self::Up,
            _ if is(Key::DownArrow) => Self::Down,
            _ if is(Key::LeftArrow) => Self::Left,
            _ if is(Key::RightArrow) => Self::Right,
            _ if is(Key::Home) => Self::First,
            _ if is(Key::End) => Self::Last,
            _ => return None,
        })
    }
}

/// What a key press asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Open,
    /// Move the keyboard focus to the page number.
    EnterPage,
    /// Open the search bar.
    Find,
    FindNext,
    FindPrevious,
    /// Close the search bar and return to the document.
    Leave,
    ToggleSidebar,
    ZoomIn,
    ZoomOut,
    ActualSize,
    FitWidth,
    FitPage,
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
    pub fn from_key(text: &str, ctrl: bool, shift: bool, alt: bool) -> Option<Self> {
        let mut chars = text.chars();
        let (key, None) = (chars.next()?, chars.next()) else {
            return None;
        };
        if alt {
            return None;
        }
        let is = |k: Key| key == char::from(k);
        if ctrl {
            return Some(match key.to_ascii_lowercase() {
                'o' => Self::Open,
                'g' => Self::EnterPage,
                'f' => Self::Find,
                // On US keyboards plus needs Shift, and Ctrl with the bare key is what people press.
                '+' | '=' => Self::ZoomIn,
                '-' | '_' => Self::ZoomOut,
                '0' => Self::ActualSize,
                '1' => Self::FitPage,
                '2' => Self::FitWidth,
                _ if is(Key::Home) => Self::Start,
                _ if is(Key::End) => Self::End,
                _ => return None,
            });
        }
        Some(match key {
            ' ' if shift => Self::ScreenUp,
            ' ' => Self::ScreenDown,
            _ if is(Key::Escape) => Self::Leave,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(key: impl Into<char>) -> Option<Command> {
        Command::from_key(&key.into().to_string(), false, false, false)
    }

    fn ctrl(key: char) -> Option<Command> {
        Command::from_key(&key.to_string(), true, false, false)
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
    fn search_keys_follow_common_practice() {
        assert_eq!(ctrl('f'), Some(Command::Find));
        assert_eq!(plain(Key::F3), Some(Command::FindNext));
        let f3 = char::from(Key::F3).to_string();
        let back = Command::from_key(&f3, false, true, false);
        assert_eq!(back, Some(Command::FindPrevious));
        assert_eq!(plain(Key::Escape), Some(Command::Leave));
        assert_eq!(plain('f'), None);
    }

    #[test]
    fn lists_leave_other_keys_to_the_document() {
        let key = |k: Key| ListKey::from_key(&char::from(k).to_string());
        assert_eq!(key(Key::DownArrow), Some(ListKey::Down));
        assert_eq!(key(Key::Return), Some(ListKey::Activate));
        assert_eq!(key(Key::PageDown), None);
        assert_eq!(key(Key::F3), None);
        assert_eq!(ListKey::from_key(""), None);
    }

    #[test]
    fn letters_need_ctrl() {
        assert_eq!(ctrl('o'), Some(Command::Open));
        // With Caps Lock on, the letter arrives in upper case.
        assert_eq!(ctrl('O'), Some(Command::Open));
        assert_eq!(plain('o'), None);
    }

    #[test]
    fn anything_else_is_left_alone() {
        assert_eq!(Command::from_key("", false, false, false), None);
        assert_eq!(Command::from_key("ab", true, false, false), None);
        assert_eq!(Command::from_key("0", true, false, true), None);
    }
}
