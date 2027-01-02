//! How a field looks apart from what is in it: its box, border, colors, and how text is set in it.

use hayro_syntax::content::UntypedIter;
use hayro_syntax::object::dict::keys::{BORDER, RECT};
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, Rect, String as PdfString};
use hayro_syntax::page::Page;

use crate::annotation::from_page;
use crate::changes::Quad;
use crate::write;

/// Largest and smallest font that a field can ask for.
const MOST: f32 = 300.0;

/// On which side of its field a text begins.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BorderKind {
    #[default]
    Solid,
    Dashed,
    Beveled,
    Inset,
    Underline,
}

/// The box of a widget and how text is set in it, in the coordinates of its picture: x points to
/// the right and y up, from the lower left corner that somebody sees who reads the text.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub width: f32,
    pub height: f32,
    /// Counterclockwise turns by 90° of the field on its page.
    pub(super) turns: u8,
    /// Where the page shows the corners of the box: top left, top right, bottom left, bottom right.
    pub(super) corners: Quad,
    /// The entries of a color, or nothing if there is none.
    pub(super) background: Vec<f32>,
    pub(super) border: Vec<f32>,
    pub(super) border_width: f32,
    pub(super) border_kind: BorderKind,
    pub(super) dashes: Vec<f32>,
    /// What buttons show, in the font with the signs, or what is written on them.
    pub(super) caption: String,
    /// The operator for the color of text, with its operands.
    pub(super) ink: String,
    /// Size of the text in points; 0 if it depends on the room.
    pub size: f32,
    pub align: Align,
    /// Places of its fonts in the form: the one that the file asks for, and the one for characters
    /// that this does not have.
    pub(super) font: usize,
    pub(super) fallback: usize,
}

/// What a field says about its text.
#[derive(Debug, Clone, PartialEq)]
pub struct Instructions {
    /// Name of the font in the resources of the form.
    pub font: Vec<u8>,
    pub size: f32,
    pub ink: String,
}

impl Instructions {
    /// Reads the operators of `/DA`. What comes last counts, as some programs write it twice.
    pub fn read(text: &[u8]) -> Self {
        let (mut font, mut size, mut ink) = (Vec::new(), 0.0, None);
        // They are written like the content of a page.
        let mut all = UntypedIter::new(text);
        while let Some(instruction) = all.next() {
            let operands: Vec<&Object<'_>> = instruction.operands().collect();
            let count = match &**instruction.operator {
                b"Tf" => {
                    if let [.., Object::Name(name), Object::Number(number)] = &operands[..] {
                        font = name.as_ref().to_vec();
                        size = number.as_f32();
                    }
                    continue;
                }
                b"g" => 1,
                b"rg" => 3,
                b"k" => 4,
                _ => continue,
            };
            let own = &operands[operands.len().saturating_sub(count)..];
            let numbers = own.iter().filter_map(|operand| match operand {
                Object::Number(number) => Some(number.as_f64().clamp(0.0, 1.0)),
                _ => None,
            });
            let numbers: Vec<f64> = numbers.collect();
            if numbers.len() == count {
                let mut written = Vec::new();
                for number in numbers {
                    write::decimal(&mut written, number);
                }
                let numbers = String::from_utf8_lossy(&written);
                let operator = String::from_utf8_lossy(instruction.operator);
                ink = Some(format!("{} {operator}", numbers.trim_start()));
            }
        }
        Self {
            font,
            size: f32::clamp(size, 0.0, MOST),
            ink: ink.unwrap_or_else(|| "0 g".into()),
        }
    }
}

impl Style {
    /// Reads how `widget` looks on `page`. Returns `None` if it has no area.
    pub fn read(
        widget: &Dict<'_>,
        page: &Page<'_>,
        instructions: &Instructions,
        align: Align,
    ) -> Option<Self> {
        let Rect { x0, y0, x1, y1 } = widget.get::<Rect>(RECT)?;
        let looks = widget.get::<Dict<'_>>(b"MK").unwrap_or_default();
        let turns = looks.get::<Object<'_>>(b"R").and_then(Object::into_i32);
        let turns = (turns.unwrap_or(0) / 90).rem_euclid(4) as u8;
        let (across, up) = ((x1 - x0) as f32, (y1 - y0) as f32);
        let (width, height) = match turns % 2 {
            0 => (across, up),
            _ => (up, across),
        };
        // The corners as the text sees them, in the coordinates of the page.
        let (bl, br, tr, tl) = ((x0, y0), (x1, y0), (x1, y1), (x0, y1));
        let corners = match turns {
            0 => [tl, tr, bl, br],
            1 => [bl, tl, br, tr],
            2 => [br, bl, tr, tl],
            _ => [tr, br, tl, bl],
        };
        let corners = from_page(page, corners);
        if !corners.is_area() {
            return None;
        }
        let border = color(&looks, b"BC");
        let (border_width, border_kind, dashes) = lines(widget);
        let caption = looks.get::<PdfString<'_>>(b"CA");
        let caption = caption.map(|caption| blatt_crypt::decode_text(caption.as_bytes()));
        Some(Self {
            width,
            height,
            turns,
            corners,
            background: color(&looks, b"BG"),
            border,
            border_width: border_width.min(width.min(height) / 2.0),
            border_kind,
            dashes,
            caption: caption.unwrap_or_default(),
            ink: instructions.ink.clone(),
            size: instructions.size,
            align,
            font: 0,
            fallback: 0,
        })
    }

    /// Returns how wide the border around the inside is, which two of the kinds have twice.
    pub(super) fn frame(&self) -> f32 {
        let twice = matches!(self.border_kind, BorderKind::Beveled | BorderKind::Inset);
        match (self.border.is_empty(), twice) {
            (true, _) => 0.0,
            (false, false) => self.border_width,
            (false, true) => 2.0 * self.border_width,
        }
    }

    /// Returns how far text stays away from the sides, as Acrobat does it.
    pub(super) fn padding(&self) -> f32 {
        let one = self.border_width.max(1.0);
        let twice = matches!(self.border_kind, BorderKind::Beveled | BorderKind::Inset);
        if twice && !self.border.is_empty() {
            3.0 * one
        } else {
            2.0 * one
        }
    }

    /// Returns where a point of the box is on the page of the opened file as it shows that, from its
    /// top-left corner.
    pub fn on_page(&self, x: f32, y: f32) -> [f32; 2] {
        let [top_left, top_right, bottom_left, _] = self.corners.0;
        let (across, down) = (x / self.width, 1.0 - y / self.height);
        [0, 1].map(|i| {
            top_left[i]
                + (top_right[i] - top_left[i]) * across
                + (bottom_left[i] - top_left[i]) * down
        })
    }

    /// Returns which point of the box is at a point of the page.
    pub fn in_box(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [top_left, top_right, bottom_left, _] = self.corners.0;
        let along = |to: [f32; 2]| {
            let side = [to[0] - top_left[0], to[1] - top_left[1]];
            let length = side[0] * side[0] + side[1] * side[1];
            ((x - top_left[0]) * side[0] + (y - top_left[1]) * side[1]) / length
        };
        [
            along(top_right) * self.width,
            (1.0 - along(bottom_left)) * self.height,
        ]
    }

    /// Returns the matrix that turns the picture, in which its text runs to the right, onto the page.
    pub(super) fn matrix(&self) -> Option<[f32; 6]> {
        let (width, height) = (self.width, self.height);
        match self.turns {
            0 => None,
            1 => Some([0.0, 1.0, -1.0, 0.0, height, 0.0]),
            2 => Some([-1.0, 0.0, 0.0, -1.0, width, height]),
            _ => Some([0.0, -1.0, 1.0, 0.0, 0.0, width]),
        }
    }
}

/// Reads width and kind of the border, and the lengths of its dashes.
fn lines(widget: &Dict<'_>) -> (f32, BorderKind, Vec<f32>) {
    let is_usable = |width: &f32| width.is_finite() && *width >= 0.0;
    let style = widget.get::<Dict<'_>>(b"BS");
    let Some(style) = style else {
        // The older way, whose third number is the width.
        let border = widget.get::<Array<'_>>(BORDER);
        let width = border.and_then(|border| border.iter::<f32>().nth(2));
        return (
            width.filter(is_usable).unwrap_or(1.0),
            BorderKind::Solid,
            Vec::new(),
        );
    };
    let kind = match style.get::<Name<'_>>(b"S").as_deref() {
        Some(b"D") => BorderKind::Dashed,
        Some(b"B") => BorderKind::Beveled,
        Some(b"I") => BorderKind::Inset,
        Some(b"U") => BorderKind::Underline,
        _ => BorderKind::Solid,
    };
    let dashes = style.get::<Array<'_>>(b"D");
    let dashes: Vec<f32> = dashes.iter().flat_map(Array::iter::<f32>).take(8).collect();
    let is_line = dashes.iter().all(is_usable) && dashes.iter().sum::<f32>() > 0.0;
    let dashes = if is_line { dashes } else { vec![3.0] };
    let width = style.get::<f32>(b"W").filter(is_usable).unwrap_or(1.0);
    (width, kind, dashes)
}

/// Reads a color of `/MK`; one without any entries is none.
fn color(looks: &Dict<'_>, key: &[u8]) -> Vec<f32> {
    let color = looks.get::<Array<'_>>(key);
    let color: Vec<f32> = color.iter().flat_map(Array::iter::<f32>).take(4).collect();
    match color.len() {
        1 | 3 | 4 => color
            .into_iter()
            .map(|share| share.clamp(0.0, 1.0))
            .collect(),
        _ => Vec::new(),
    }
}

/// Returns an entry of `dict` if that is an object of its own or a dictionary.
pub fn raw<'a>(dict: &Dict<'a>, key: &[u8]) -> Option<MaybeRef<Object<'a>>> {
    dict.get_raw::<Object<'_>>(key)
}

#[cfg(test)]
impl Style {
    /// Describes a plain box of this size with black text.
    pub fn plain(width: f32, height: f32, size: f32) -> Self {
        Self {
            width,
            height,
            turns: 0,
            corners: Quad::upright(0.0, 0.0, width, height),
            background: Vec::new(),
            border: Vec::new(),
            border_width: 1.0,
            border_kind: BorderKind::Solid,
            dashes: Vec::new(),
            caption: String::new(),
            ink: "0 g".into(),
            size,
            align: Align::Left,
            font: 0,
            fallback: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_instructions_count() {
        let read = |text: &str| Instructions::read(text.as_bytes());
        let helvetica = read("/Helv 12 Tf 0 g");
        assert_eq!((&helvetica.font[..], helvetica.size), (&b"Helv"[..], 12.0));
        assert_eq!(helvetica.ink, "0 g");
        // As in the forms of the IRS.
        let twice = read("/ZaDb 5.6 Tf 0 g /ZaDb 6 Tf 0.000 0.000 0.502 rg ");
        assert_eq!((&twice.font[..], twice.size), (&b"ZaDb"[..], 6.0));
        assert_eq!(twice.ink, "0 0 0.502 rg");
        assert_eq!(read("/A#20B 0 Tf").font, b"A B");
    }

    #[test]
    fn instructions_need_no_spaces_where_something_else_ends_them() {
        for text in [
            "0 0 1 rg/Helv 9 Tf",
            "/Helv 9 Tf%blue\n0 0 1 rg",
            "[1 2]0 d(x)Tj/Helv 9 Tf<41>Tj 0 0 1 rg",
            "\0/Helv\x0C9 Tf\x000 0 1 rg\r",
            "/Tx BMC 0 0 1 rg/Helv 9 Tf 2 Tr EMC",
        ] {
            let read = Instructions::read(text.as_bytes());
            let found = (&read.font[..], read.size, &read.ink[..]);
            assert_eq!(found, (&b"Helv"[..], 9.0, "0 0 1 rg"), "{text:?}");
        }
    }

    #[test]
    fn broken_instructions_give_black_text() {
        for text in [
            "",
            "Tf",
            "rg",
            "12 Tf 1 2 rg",
            "/F x Tf a g",
            "/F inf Tf nan g",
        ] {
            let read = Instructions::read(text.as_bytes());
            assert_eq!((read.size, &*read.ink), (0.0, "0 g"), "{text}");
        }
        assert_eq!(Instructions::read(b"/F 99999 Tf").size, MOST);
        assert_eq!(Instructions::read(b"/F -5 Tf").size, 0.0);
    }
}
