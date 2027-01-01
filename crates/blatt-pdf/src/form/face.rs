//! What it takes to write with a font: which characters it has, how it encodes them, and how wide
//! they are.
//!
//! hayro tells all of that, the same way as it draws the font later. So a text is as wide as it has
//! been worked out, and no character is written that nobody would see.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use hayro_font::hayro_cmap::{self, BfString};
use hayro_font::{
    CMapResolverFn, CharCode, Font, FontCache, FontGlyph, FontQuery, FontResolverFn, GlyphId,
};
use hayro_syntax::object::dict::keys::{
    ASCENT, BASE_FONT, DESCENDANT_FONTS, DESCENT, FONT_BBOX, FONT_DESC, SUBTYPE, TYPE0,
};
use hayro_syntax::object::{Array, Dict, FromBytes, Name, ObjectIdentifier, Rect};

use crate::value::Value;

/// How high a line is that no font says anything sensible about: that of Helvetica.
const USUAL: [f32; 2] = [0.931, -0.225];

/// The fonts that every PDF reader has, with the names by which forms call them, how far they reach
/// above and below the line, and what hayro takes for them.
const STANDARD: [(&str, &str, [f32; 2]); 14] = [
    ("Helv", "Helvetica", [0.931, -0.225]),
    ("HeBo", "Helvetica-Bold", [0.962, -0.228]),
    ("HeOb", "Helvetica-Oblique", [0.931, -0.225]),
    ("HeBO", "Helvetica-BoldOblique", [0.962, -0.228]),
    ("TiRo", "Times-Roman", [0.898, -0.218]),
    ("TiBo", "Times-Bold", [0.935, -0.218]),
    ("TiIt", "Times-Italic", [0.883, -0.217]),
    ("TiBI", "Times-BoldItalic", [0.921, -0.218]),
    ("Cour", "Courier", [0.805, -0.250]),
    ("CoBo", "Courier-Bold", [0.801, -0.250]),
    ("CoOb", "Courier-Oblique", [0.805, -0.250]),
    ("CoBO", "Courier-BoldOblique", [0.801, -0.250]),
    ("ZaDb", "ZapfDingbats", [0.820, -0.143]),
    ("Symb", "Symbol", [1.010, -0.293]),
];

/// Where the opened file has a font, or which one of the [`STANDARD`] ones it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// An object of the file.
    Object(ObjectIdentifier),
    /// Entry in the fonts of the form that is no object of its own.
    Named(Vec<u8>),
    /// The same in the fonts of a picture, which is this object.
    InPicture(ObjectIdentifier, Vec<u8>),
    Standard(usize),
}

/// A character in a font.
#[derive(Debug, Clone, PartialEq)]
struct Letter {
    /// What a PDF writes for it.
    code: Arc<[u8]>,
    /// In shares of the size of the font.
    width: f32,
}

/// A font to write with.
#[derive(Debug, Clone)]
pub struct Face {
    pub(super) source: Source,
    letters: HashMap<char, Letter>,
    /// How far lines reach above and below where the letters stand, in shares of the size.
    pub ascent: f32,
    pub descent: f32,
    /// Left, bottom, right and top side of the signs that buttons are switched on with, by their
    /// characters. Only the font with these has any.
    signs: HashMap<char, [f32; 4]>,
}

impl Face {
    /// Creates a font without any characters.
    pub fn empty(source: Source) -> Self {
        Self {
            source,
            letters: HashMap::new(),
            ascent: USUAL[0],
            descent: USUAL[1],
            signs: HashMap::new(),
        }
    }

    /// Returns whether the font has a character.
    pub fn has(&self, c: char) -> bool {
        self.letters.contains_key(&c)
    }

    /// Returns how wide a character is, in shares of the size of the font.
    pub fn width(&self, c: char) -> f32 {
        let letter = self.letters.get(&c).or_else(|| self.letters.get(&' '));
        letter.map_or(0.25, |letter| letter.width)
    }

    /// Returns what a PDF writes for a character. Of those that the font does not have, nothing.
    pub(super) fn code(&self, c: char) -> &[u8] {
        self.letters.get(&c).map_or(&[], |letter| &letter.code)
    }

    /// Returns the sides of the sign that the font shows for a character.
    pub(super) fn sign(&self, c: char) -> Option<[f32; 4]> {
        self.signs.get(&c).copied()
    }

    /// Returns how high a line is, in shares of the size of the font.
    pub fn line(&self) -> f32 {
        self.ascent - self.descent
    }

    /// Returns what stands for the font in a file that does not have it yet.
    pub(super) fn dictionary(&self) -> Option<Value<'static>> {
        let Source::Standard(nth) = self.source else {
            return None;
        };
        Some(standard(nth))
    }
}

/// Describes one of the [`STANDARD`] fonts. All but the two with signs get the letters of Windows.
fn standard(nth: usize) -> Value<'static> {
    let name = |name: &str| Value::Name(name.as_bytes().to_vec());
    let mut entries = vec![
        (b"Type".to_vec(), name("Font")),
        (b"Subtype".to_vec(), name("Type1")),
        (b"BaseFont".to_vec(), name(STANDARD[nth].1)),
    ];
    if nth < SIGNS {
        entries.push((b"Encoding".to_vec(), name("WinAnsiEncoding")));
    }
    Value::Dict(entries)
}

/// Returns whether the standard fonts have a character, as far as Blatt writes with them.
pub fn is_usual(c: char) -> bool {
    const MORE: &str = "€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ";
    c.is_ascii() || ('\u{A0}'..='\u{FF}').contains(&c) || MORE.contains(c)
}

/// Where the fonts with signs instead of letters begin in [`STANDARD`].
const SIGNS: usize = 12;

/// Returns which one of the standard fonts is meant by the name that a form has for it.
pub fn standard_by_name(name: &[u8]) -> Option<usize> {
    let name = std::str::from_utf8(name).ok()?;
    let place = |(short, long, _): &(&str, &str, _)| name == *short || name == *long;
    STANDARD.iter().position(place)
}

/// Returns the standard font that looks most like one of the name `name`.
pub fn standard_like(name: &[u8]) -> usize {
    let name = String::from_utf8_lossy(name).to_lowercase();
    let has = |parts: &[&str]| parts.iter().any(|part| name.contains(part));
    let family = if has(&["cour", "mono", "consol", "typewriter", "fixed"]) {
        8
    } else if has(&[
        "times", "tiro", "serif", "roman", "georgia", "garamond", "minion", "book",
    ]) && !has(&["sans"])
    {
        4
    } else {
        0
    };
    let bold = usize::from(has(&["bold", "black", "heavy", "hebo", "tibo", "cobo"]));
    let italic = usize::from(has(&["italic", "oblique"]));
    family + bold + 2 * italic
}

/// Returns the sign for boxes that are ticked.
pub const fn signs() -> usize {
    SIGNS
}

/// Reads fonts, each of them once.
pub struct Reader<'a> {
    cache: FontCache<'a>,
    fonts: FontResolverFn,
    maps: CMapResolverFn,
}

impl<'a> Reader<'a> {
    pub fn new() -> Self {
        Self {
            cache: FontCache::new(),
            fonts: Arc::new(|query| {
                Some(match query {
                    FontQuery::Standard(font) => font.get_font_data(),
                    FontQuery::Fallback(query) => query.pick_standard_font().get_font_data(),
                })
            }),
            maps: Arc::new(hayro_cmap::load_embedded),
        }
    }

    /// Reads the font that `dict` describes, or returns `None` if it has fewer characters than
    /// `least`.
    pub fn read(&self, dict: &Dict<'a>, source: Source, least: usize) -> Option<Face> {
        let read = AssertUnwindSafe(|| {
            let font = self.cache.font(dict, &self.fonts, &self.maps)?;
            let is_wide = dict.get::<Name<'_>>(SUBTYPE).as_deref() == Some(TYPE0);
            let letters = match is_wide {
                true => wide_letters(&font),
                false => letters(&font),
            };
            let [ascent, descent] = heights(dict);
            (letters.len() >= least).then_some(Face {
                letters,
                ascent,
                descent,
                ..Face::empty(source)
            })
        });
        catch_unwind(read).ok().flatten()
    }

    /// Reads one of the [`STANDARD`] fonts.
    pub fn standard(&self, nth: usize) -> Face {
        let [ascent, descent] = STANDARD[nth].2;
        let mut face = Face {
            source: Source::Standard(nth),
            letters: HashMap::new(),
            ascent,
            descent,
            signs: HashMap::new(),
        };
        let mut body = Vec::new();
        standard(nth).write(&mut body, &mut crate::write::Unchanged::default());
        let read = AssertUnwindSafe(|| {
            let dict = Dict::from_bytes(&body)?;
            // Not the cache of the others, because these bytes are gone afterwards.
            let font = FontCache::new().font(&dict, &self.fonts, &self.maps)?;
            Some((letters(&font), signs_of(&font, nth)))
        });
        if let Ok(Some((letters, signs))) = catch_unwind(read) {
            (face.letters, face.signs) = (letters, signs);
        }
        face
    }
}

/// Returns the characters of a font whose codes are single bytes.
fn letters(font: &Font<'_>) -> HashMap<char, Letter> {
    let mut letters = HashMap::new();
    // The standard gives these a dot, for lack of anything else, and not all programs draw it.
    let (usual, spare): (Vec<u8>, Vec<u8>) =
        (0..=u8::MAX).partition(|byte| !matches!(byte, 0x7F | 0x81 | 0x8D | 0x8F | 0x90 | 0x9D));
    for byte in usual.into_iter().chain(spare) {
        let code = font.read_code(&[byte], 0);
        add(&mut letters, font, code, &[byte]);
    }
    letters
}

/// Returns the characters of a font whose codes are two bytes, as far as it tells what they stand
/// for.
fn wide_letters(font: &Font<'_>) -> HashMap<char, Letter> {
    let mut letters = HashMap::new();
    if !font.is_horizontal() {
        return letters;
    }
    for bytes in (0..=u16::MAX).map(u16::to_be_bytes) {
        let code = font.read_code(&bytes, 0);
        if code.len == 2 {
            add(&mut letters, font, code, &bytes);
        }
    }
    letters
}

fn add(letters: &mut HashMap<char, Letter>, font: &Font<'_>, code: CharCode, bytes: &[u8]) {
    let glyph = font.map_code(code);
    let found = font.glyph(glyph, code);
    let c = match &found {
        FontGlyph::Outline(glyph) => glyph.as_unicode(),
        FontGlyph::Type3(glyph) => glyph.as_unicode(),
    };
    let Some(BfString::Char(c)) = c else { return };
    // Some subsets have no glyph for the space, since there is nothing to see of it.
    if glyph == GlyphId::NOTDEF && c != ' ' || c.is_control() {
        return;
    }
    let c = if c == '\u{A0}' && !letters.contains_key(&' ') {
        ' '
    } else {
        c
    };
    let width = (font.code_advance(code).x / 1000.0) as f32;
    let width = if width.is_finite() {
        width.clamp(0.0, 10.0)
    } else {
        0.0
    };
    letters.entry(c).or_insert_with(|| Letter {
        code: bytes.into(),
        width,
    });
}

/// Returns where the signs are that buttons are switched on with, in shares of the size of the font.
fn signs_of(font: &Font<'_>, nth: usize) -> HashMap<char, [f32; 4]> {
    if nth != SIGNS {
        return HashMap::new();
    }
    let side = |c: char| {
        let code = font.read_code(&[c as u8], 0);
        let FontGlyph::Outline(glyph) = font.glyph(font.map_code(code), code) else {
            return None;
        };
        let sides = glyph.outline().control_box();
        let sides = [sides.x0, sides.y0, sides.x1, sides.y1];
        Some((c, sides.map(|side| (side / 1000.0) as f32)))
    };
    ('!'..='~').filter_map(side).collect()
}

/// Returns how far the lines of a font reach above and below where its letters stand.
fn heights(dict: &Dict<'_>) -> [f32; 2] {
    let is_sane = |[up, down]: &[f32; 2]| (0.8..1.8).contains(&(up - down)) && *down <= 0.0;
    let below = dict.get::<Array<'_>>(DESCENDANT_FONTS);
    let below = below.and_then(|fonts| fonts.iter::<Dict<'_>>().next());
    let described = dict.get::<Dict<'_>>(FONT_DESC);
    let described = described.or_else(|| below?.get::<Dict<'_>>(FONT_DESC));
    let Some(described) = described else {
        let name = dict.get::<Name<'_>>(BASE_FONT);
        let nth = name.and_then(|name| standard_by_name(name.as_ref()));
        return nth.map_or(USUAL, |nth| STANDARD[nth].2);
    };
    // Acrobat goes by the box around all letters, and so do fields that it has filled in.
    let sides = described.get::<Rect>(FONT_BBOX);
    let sides = sides.map(|sides| [sides.y1, sides.y0].map(|side| (side / 1000.0) as f32));
    let named = || {
        let [up, down] = [ASCENT, DESCENT].map(|key| described.get::<f32>(key));
        Some([up? / 1000.0, down? / 1000.0])
    };
    sides
        .filter(is_sane)
        .or_else(|| named().filter(is_sane))
        .unwrap_or(USUAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_fonts_have_the_letters_of_western_europe() {
        let reader = Reader::new();
        for (nth, (_, name, _)) in STANDARD.iter().enumerate().take(SIGNS) {
            let face = reader.standard(nth);
            let text = "Azß öÄé €–„“’ 10 % (½) ñçø Œš";
            let missing: String = text.chars().filter(|c| !face.has(*c)).collect();
            assert_eq!(missing, "", "{name}");
            let usual = (' '..'\u{FFFF}').filter(|c| is_usual(*c) && !c.is_control());
            let missing: String = usual.filter(|c| !face.has(*c)).collect();
            assert_eq!(missing, "", "{name}");
            assert!(!face.has('ж') && !face.has('漢') && !face.has('\n'));
        }
        let face = reader.standard(0);
        assert_eq!(face.code('ü'), [0xFC]);
        assert_eq!((face.width('i'), face.width('W')), (0.222, 0.944));
        assert_eq!(reader.standard(8).width('i'), 0.6);
    }

    #[test]
    fn the_signs_of_buttons_are_known() {
        let face = Reader::new().standard(SIGNS);
        for c in "4l8unH".chars() {
            let [left, bottom, right, top] = face.sign(c).unwrap();
            assert!(right - left > 0.5 && top - bottom > 0.5, "{c}");
        }
    }

    #[test]
    fn fonts_are_replaced_by_similar_ones() {
        for (name, like) in [
            ("MyriadPro-Regular", "Helvetica"),
            ("HelveticaLTStd-Bold", "Helvetica-Bold"),
            ("TimesNewRomanPS-BoldItalicMT", "Times-BoldItalic"),
            ("CourierStd", "Courier"),
            ("Arial,Italic", "Helvetica-Oblique"),
            ("OpenSans-Bold", "Helvetica-Bold"),
        ] {
            assert_eq!(STANDARD[standard_like(name.as_bytes())].1, like, "{name}");
        }
        assert_eq!(standard_by_name(b"HeBo"), Some(1));
        assert_eq!(standard_by_name(b"ZapfDingbats"), Some(SIGNS));
    }
}
