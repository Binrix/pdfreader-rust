//! What the tests of annotations share: changing a file in both ways, and looking at what comes of
//! it.

#![allow(dead_code, reason = "no test needs all of it")]

use std::sync::Arc;

use blatt_pdf::{Changes, Original, Page, PdfFile};
use blatt_render::{Renderer, Tile};
use blatt_render_hayro::HayroRenderer;
use blatt_testkit::backend::{pixel, render, whole_page};
use hayro_syntax::Pdf;
use hayro_syntax::object::Object;

pub const WHITE: [u8; 4] = [255; 4];
pub const YELLOW: [u8; 3] = [255, 230, 51];
pub const GREEN: [u8; 3] = [140, 235, 140];

/// Pixels per point, so that lines are wider than a few of them.
pub const SCALE: u16 = 3;

pub fn open(file: &Arc<[u8]>) -> Original {
    Original::open(&PdfFile::new(Arc::clone(file))).unwrap()
}

/// Changes the first page of a file in both ways, and checks the results.
pub fn both(file: &Arc<[u8]>, change: impl FnOnce(&mut Page)) -> [Arc<[u8]>; 2] {
    let original = open(file);
    let mut changes = Changes::none(original.page_count());
    change(&mut changes.pages[0]);
    let appended = original.append(&changes).unwrap();
    original.check(&changes, &appended).unwrap();
    [appended, original.rewrite(&changes).unwrap()]
}

/// Draws the first page.
pub fn draw(file: &Arc<[u8]>) -> Tile {
    let renderer = HayroRenderer::new();
    let doc = renderer.open(&PdfFile::new(Arc::clone(file))).unwrap();
    render(&renderer, &doc, &whole_page(f32::from(SCALE)))
}

/// Returns the pixel at a point of the page.
pub fn at(tile: &Tile, x: u32, y: u32) -> [u8; 4] {
    pixel(tile, x * u32::from(SCALE), y * u32::from(SCALE))
}

pub fn parse(file: &Arc<[u8]>) -> Pdf {
    Pdf::new(Arc::new(Arc::clone(file))).unwrap()
}

/// Returns everything that is in a file, with streams unpacked.
fn everything(file: &Arc<[u8]>) -> String {
    let pdf = parse(file);
    let text = |object: Object<'_>| match object {
        Object::Stream(stream) => {
            let data = stream.decoded().unwrap_or_default();
            format!("{:?}{}", stream.dict(), String::from_utf8_lossy(&data))
        }
        other => format!("{other:?}"),
    };
    let objects: Vec<_> = pdf.objects().into_iter().map(text).collect();
    format!("{}{}", String::from_utf8_lossy(file), objects.join("\n"))
}

/// Returns which of the words are in a file. Those in Unicode count as well.
pub fn found<'a>(file: &Arc<[u8]>, words: &[&'a str]) -> Vec<&'a str> {
    let text = everything(file);
    let units =
        |word: &str| -> Vec<u8> { word.encode_utf16().flat_map(u16::to_be_bytes).collect() };
    let is_in = |word: &&&str| {
        let units = units(word);
        let hexadecimal: String = units.iter().map(|byte| format!("{byte:02X}")).collect();
        let spread = String::from_utf8_lossy(&units).into_owned();
        text.contains(**word)
            || text.contains(&hexadecimal)
            || text.contains(&spread)
            || text.contains(&format!("{spread:?}").replace('"', ""))
    };
    words.iter().filter(is_in).copied().collect()
}
