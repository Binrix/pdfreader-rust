//! Filling in the fields of a form: what becomes of a text that somebody types, and which field comes
//! after which.

use blatt_pdf::{FieldId, FieldKind, FieldValue, Form, Layout, MAX_FIELD_TEXT, clean_text};

/// A field and one of the places where that is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Spot {
    pub field: FieldId,
    /// The place among the widgets of the field.
    pub widget: u32,
}

/// Why something that somebody has typed is not there, worded for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Left {
    /// The fonts do not have these characters.
    Characters(Vec<char>),
    /// The same for characters that have been there before, and stay.
    Boxes(Vec<char>),
    /// There is only room for so many.
    TooLong(usize),
    /// The box is full, and the form does not want any more in it.
    Full,
}

impl std::fmt::Display for Left {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let listed = |chars: &[char]| {
            let shown = chars.iter().take(8).map(|c| format!("“{c}”"));
            shown.collect::<Vec<String>>().join(", ")
        };
        match self {
            Self::Characters(chars) => {
                let shown = listed(chars);
                write!(f, "The font of this form cannot show {shown}")
            }
            Self::Boxes(chars) => {
                let shown = listed(chars);
                write!(
                    f,
                    "The font of this form cannot show {shown}, so boxes take their place"
                )
            }
            Self::TooLong(1) => f.write_str("There is room for one character"),
            Self::TooLong(most) => write!(f, "There is room for {most} characters"),
            Self::Full => f.write_str("There is no more room in this field"),
        }
    }
}

/// A text after somebody has changed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    pub text: String,
    /// Where the caret is, in bytes.
    pub cursor: usize,
    /// What has not been taken over.
    pub left: Option<Left>,
}

/// Takes over what somebody has made of a text, as far as the field can have it. Only what is new can
/// be left out: what the file has had before stays until somebody deletes it, and can come back.
pub fn typed(form: &Form, spot: Spot, old: &str, new: &str, cursor: usize) -> Typed {
    let unchanged = Typed {
        text: new.into(),
        cursor: cursor.min(new.len()),
        left: None,
    };
    let Some(field) = form.field(spot.field) else {
        return unchanged;
    };
    // Somebody has deleted some of it, or taken that back.
    if field.is_left_over(new) {
        return unchanged;
    }
    let (is_multiline, most, scrolls) = match field.kind {
        FieldKind::Text {
            is_multiline,
            max_len,
            scrolls,
            ..
        } => {
            let most = max_len.map_or(MAX_FIELD_TEXT, |most| most as usize);
            (is_multiline, most.min(MAX_FIELD_TEXT), scrolls)
        }
        _ => (false, MAX_FIELD_TEXT, true),
    };
    let (start, added) = inserted(old, new);
    let end = start + added.len();
    if added.is_empty() {
        return unchanged;
    }
    let (before, after) = (&new[..start], &new[end..]);
    let mut left = None;
    let cleaned = clean_text(added);
    let mut fitting: String = match is_multiline {
        true => cleaned,
        // Somebody has pasted several lines.
        false => cleaned.trim_end_matches('\n').replace('\n', " "),
    };
    let mut missing = form.unwritable(spot.field, &fitting);
    let in_file = field.shown(&field.value);
    missing.retain(|c| !in_file.contains(*c));
    if !missing.is_empty() {
        fitting.retain(|c| !missing.contains(&c));
        left = Some(Left::Characters(missing));
    }
    let free = most.saturating_sub(before.chars().count() + after.chars().count());
    if let Some((end, _)) = fitting.char_indices().nth(free) {
        fitting.truncate(end);
        left = Some(Left::TooLong(most));
    }
    if !scrolls {
        let is_overfull = |added: &str| {
            let text = [before, added, after].concat();
            let layout = form.layout(spot.field, spot.widget as usize, &text);
            layout.is_some_and(|layout| layout.is_overfull)
        };
        if !fitting.is_empty() && is_overfull(&fitting) {
            let mut ends: Vec<usize> = fitting.char_indices().map(|(at, _)| at).collect();
            ends.push(fitting.len());
            let count = ends.partition_point(|end| !is_overfull(&fitting[..*end]));
            fitting.truncate(ends[count.saturating_sub(1)]);
            left = Some(Left::Full);
        }
    }
    Typed {
        text: [before, &fitting, after].concat(),
        cursor: start + fitting.len(),
        left,
    }
}

/// Returns what has come into a text, and where it begins.
fn inserted<'t>(old: &str, new: &'t str) -> (usize, &'t str) {
    let same = |a: (char, char)| a.0 == a.1;
    let start = old.chars().zip(new.chars()).take_while(|a| same(*a));
    let start: usize = start.map(|(c, _)| c.len_utf8()).sum();
    let ends = old[start..].chars().rev().zip(new[start..].chars().rev());
    let end: usize = ends
        .take_while(|a| same(*a))
        .map(|(c, _)| c.len_utf8())
        .sum();
    (start, &new[start..new.len() - end])
}

/// Returns the part of a text that a double click at `at` selects: a word, or what is between two.
pub fn word_at(text: &str, at: usize) -> (usize, usize) {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let after = text[at..].chars().next();
    let before = text[..at].chars().next_back();
    // At the end of a word, that word is meant.
    let kind = after.is_some_and(is_word) || before.is_some_and(is_word);
    let same = |c: &char| is_word(*c) == kind && *c != '\n';
    let back: usize = text[..at]
        .chars()
        .rev()
        .take_while(same)
        .map(char::len_utf8)
        .sum();
    let on: usize = text[at..]
        .chars()
        .take_while(same)
        .map(char::len_utf8)
        .sum();
    (at - back, at + on)
}

/// Returns the places on a page where the Tab key stops, in their order. Of buttons of which only one
/// can be switched on, it is the one that is, or the first.
pub fn stops(form: &Form, page: u32, value: impl Fn(FieldId) -> Option<FieldValue>) -> Vec<Spot> {
    let mut stops: Vec<Spot> = Vec::new();
    for &(id, widget) in form.on_page(page) {
        let Some(field) = form.field(id).filter(|field| field.is_open()) else {
            continue;
        };
        let spot = Spot { field: id, widget };
        if !matches!(field.kind, FieldKind::Radio { .. }) {
            stops.push(spot);
            continue;
        }
        let is_on = value(id).is_some_and(|value| field.is_on(widget as usize, &value));
        match stops.iter_mut().find(|stop| stop.field == id) {
            Some(stop) if is_on => stop.widget = widget,
            Some(_) => {}
            None => stops.push(spot),
        }
    }
    stops
}

/// Returns the option to go to from `current` with a letter: the next one that begins with it.
pub fn option_with(labels: &[&str], current: Option<u32>, letter: char) -> Option<u32> {
    let count = labels.len();
    let begins = |nth: &usize| {
        let first = labels[*nth].trim_start().chars().next();
        first.is_some_and(|first| first.to_lowercase().eq(letter.to_lowercase()))
    };
    let start = current.map_or(0, |current| current as usize + 1);
    let found = (0..count).map(|step| (start + step) % count).find(begins);
    found.map(|nth| nth as u32)
}

/// Returns where the caret goes with Up or Down, or where it is already if there is no such line.
pub fn line_beside(layout: &Layout, text: &str, at: usize, is_down: bool, x: f32) -> usize {
    let end = if is_down { text.len() } else { 0 };
    layout.beside(at, is_down, x).unwrap_or(end)
}

#[cfg(test)]
mod tests {
    use blatt_pdf::{Original, PdfFile};
    use blatt_testkit::form::{self, place, sample};

    use super::*;

    fn form_of(file: &std::sync::Arc<[u8]>) -> Form {
        let original = Original::open(&PdfFile::new(std::sync::Arc::clone(file))).unwrap();
        (**original.form()).clone()
    }

    fn spot(field: FieldId) -> Spot {
        Spot { field, widget: 0 }
    }

    #[test]
    fn only_what_fits_gets_into_a_field() {
        let form = form_of(&sample());
        let after = |field, old, new: &str| {
            let typed = typed(&form, spot(field), old, new, new.len());
            (typed.text, typed.cursor, typed.left)
        };
        let (name, notes, code) = (place::NAME, place::NOTES, place::CODE);
        assert_eq!(after(name, "", "Grün"), ("Grün".into(), 5, None));
        let missing = Some(Left::Characters(vec!['ж', '漢']));
        assert_eq!(after(name, "ab", "aж漢жxb"), ("axb".into(), 2, missing));
        assert_eq!(after(name, "", "one\r\ntwo\n"), ("one two".into(), 7, None));
        assert_eq!(after(notes, "", "one\r\ntwo"), ("one\ntwo".into(), 7, None));
        // Eight cells, and something goes into the middle.
        let full = Some(Left::TooLong(8));
        assert_eq!(
            after(code, "abcdef", "abcXYZdef"),
            ("abcXYdef".into(), 5, full)
        );
        // Deleting always works, also if there is too much.
        assert_eq!(after(code, "0123456789", "012345678").0, "012345678");
        assert_eq!(after(code, "0123456789", "012345678x9").0, "0123456789");
    }

    /// A form with one field that has this text.
    fn with_text(more: &str) -> Form {
        let widget = "/Type /Annot /Subtype /Widget /Rect [50 340 250 360] /F 4";
        let objects = [format!("<< {widget} /FT /Tx /T (a) {more} >>")];
        let page = ("/MediaBox [0 0 300 400]", &[0][..]);
        let entries = format!("{} /Fields [@0]", form::FONTS);
        form_of(&form::file(&entries, &[page], &objects))
    }

    #[test]
    fn what_the_file_has_can_stay_and_come_back() {
        let form = with_text("/V <FEFF0416006F0064> /MaxLen 2");
        let after = |old, new: &str| {
            let typed = typed(&form, spot(0), old, new, new.len());
            (typed.text, typed.left)
        };
        // There are three letters, and no font has the first one.
        assert_eq!(after("Жod", "Жo"), ("Жo".into(), None));
        assert_eq!(after("od", "Жod"), ("Жod".into(), None));
        let full = Some(Left::TooLong(2));
        assert_eq!(after("Жod", "Жodx"), ("Жod".into(), full.clone()));
        assert_eq!(after("o", "oЖ"), ("oЖ".into(), None));
        assert_eq!(
            after("o", "oЯ"),
            ("o".into(), Some(Left::Characters(vec!['Я'])))
        );
        assert_eq!(after("do", "doЖ"), ("do".into(), full));
    }

    #[test]
    fn whatever_people_do_ends_in_something_that_can_be_written() {
        let texts = ["", "abcdefgh", "Жaж漢", "äöü", "a b\rc"];
        let mut state = 7_u32;
        let mut random = |count: usize| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as usize % count
        };
        for (text, more) in texts.iter().flat_map(|text| {
            [
                "",
                "/MaxLen 3",
                "/MaxLen 3 /Ff 16777216",
                "/Ff 8388608",
                "/Ff 4096",
            ]
            .map(|more| (text, more))
        }) {
            let units: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
            let form = with_text(&format!("/V <FEFF{units}> {more}"));
            let field = form.field(0).unwrap();
            let mut now = field.shown(&field.value).to_string();
            for _ in 0..200 {
                let mut chars: Vec<char> = now.chars().collect();
                let from = random(chars.len() + 1);
                let to = (from + random(3)).min(chars.len());
                let new: Vec<char> = (0..random(3))
                    .map(|_| ['x', 'Ж', 'я', '漢', '\n', ' ', 'ü', 'a'][random(8)])
                    .collect();
                let cursor: usize = chars[..from].iter().chain(&new).map(|c| c.len_utf8()).sum();
                chars.splice(from..to, new);
                let wanted: String = chars.into_iter().collect();
                now = typed(&form, spot(0), &now, &wanted, cursor).text;
                let value = FieldValue::text(now.as_str());
                assert!(
                    form.accepts(0, &value),
                    "{now:?} instead of {text:?} {more}"
                );
            }
        }
    }

    #[test]
    fn a_box_that_does_not_scroll_gets_full() {
        let widget = "/Type /Annot /Subtype /Widget /Rect [50 340 90 360] /F 4";
        let objects = [format!("<< {widget} /FT /Tx /T (a) /Ff 8388608 >>")];
        let page = ("/MediaBox [0 0 300 400]", &[0][..]);
        let form = form_of(&form::file(
            &format!("{} /Fields [@0]", form::FONTS),
            &[page],
            &objects,
        ));
        let found = typed(&form, spot(0), "", &"m".repeat(20), 20);
        // 36 points are there for letters that are 10 wide.
        assert_eq!((found.text.as_str(), found.left), ("mmm", Some(Left::Full)));
        assert_eq!(typed(&form, spot(0), "mmm", "mmmi", 4).text, "mmmi");
        assert_eq!(
            typed(&form, spot(0), "mmm", "mmmm", 4).left,
            Some(Left::Full)
        );
    }

    #[test]
    fn a_double_click_selects_a_word() {
        let text = "für zwei, drei";
        for (at, word) in [
            (0, "für"),
            (4, "für"),
            (5, "zwei"),
            (9, "zwei"),
            (10, ", "),
            (15, "drei"),
        ] {
            let (from, to) = word_at(text, at);
            assert_eq!(&text[from..to], word, "{at}");
        }
        assert_eq!(word_at("", 0), (0, 0));
    }

    #[test]
    fn buttons_of_which_one_is_on_are_one_stop() {
        let form = form_of(&sample());
        let fields = |stops: Vec<Spot>| -> Vec<(u32, u32)> {
            stops.iter().map(|stop| (stop.field, stop.widget)).collect()
        };
        let none = fields(stops(&form, 0, |_| None));
        assert_eq!(
            none,
            [
                (0, 0),
                (1, 0),
                (2, 0),
                (3, 0),
                (4, 0),
                (5, 0),
                (6, 0),
                (7, 0)
            ]
        );
        let third = |id| (id == place::COLOR).then_some(FieldValue::Button(Some(2)));
        assert_eq!(fields(stops(&form, 0, third))[3], (3, 2));
        assert_eq!(fields(stops(&form, 1, |_| None)), [(place::CITY, 0)]);
        assert!(stops(&form, 7, |_| None).is_empty());
    }

    #[test]
    fn letters_go_from_one_option_to_the_next() {
        let labels = ["France", "Germany", "finland", "Österreich"];
        assert_eq!(option_with(&labels, None, 'f'), Some(0));
        assert_eq!(option_with(&labels, Some(0), 'F'), Some(2));
        assert_eq!(option_with(&labels, Some(2), 'f'), Some(0));
        assert_eq!(option_with(&labels, Some(1), 'ö'), Some(3));
        assert_eq!(option_with(&labels, None, 'x'), None);
        assert_eq!(option_with(&[], None, 'x'), None);
    }

    #[test]
    fn people_hear_why_something_is_missing() {
        let text = Left::Characters(vec!['ж', '漢']).to_string();
        assert_eq!(text, "The font of this form cannot show “ж”, “漢”");
        assert_eq!(
            Left::TooLong(8).to_string(),
            "There is room for 8 characters"
        );
    }
}
