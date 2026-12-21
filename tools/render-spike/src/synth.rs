//! Synthetic PDFs for repeatable measurements.
//!
//! They exercise page count and drawing load, not rendering fidelity; that
//! needs real files from the corpus.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::Result;

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Vector,
}

const FILES: [(&str, u32, Kind); 5] = [
    ("text-1", 1, Kind::Text),
    ("text-100", 100, Kind::Text),
    ("text-5000", 5000, Kind::Text),
    ("vector-heavy", 3, Kind::Vector),
    // Long enough to scroll for seconds while every page is expensive to render.
    ("vector-30", 30, Kind::Vector),
];

const WORDS: [&str; 16] = [
    "render", "tile", "page", "glyph", "stream", "object", "cache", "scroll", "zoom", "layer",
    "font", "vector", "image", "index", "budget", "frame",
];

/// Writes all synthetic PDFs into `dir`.
pub fn write_all(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    for (name, pages, kind) in FILES {
        let bytes = build(pages, kind);
        let path = dir.join(format!("{name}.pdf"));
        fs::write(&path, &bytes)?;
        println!("{} ({} KB)", path.display(), bytes.len() / 1024);
    }
    Ok(())
}

fn build(pages: u32, kind: Kind) -> Vec<u8> {
    // Fixed numbering: 1 catalog, 2 page tree, 3 font, then a page and its content stream per page.
    let page_obj = |i: u32| 4 + 2 * i;
    let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", page_obj(i))).collect();

    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {pages} >>",
            kids.join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    for i in 0..pages {
        let content = match kind {
            Kind::Text => text_page(i, pages),
            Kind::Vector => vector_page(i),
        };
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            page_obj(i) + 1
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    assemble(&objects)
}

fn assemble(objects: &[String]) -> Vec<u8> {
    let mut pdf = String::from("%PDF-1.7\n");
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        let _ = write!(pdf, "{} 0 obj\n{body}\nendobj\n", i + 1);
    }
    let xref = pdf.len();
    let _ = write!(pdf, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for o in offsets {
        let _ = writeln!(pdf, "{o:010} 00000 n ");
    }
    let _ = write!(
        pdf,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    );
    pdf.into_bytes()
}

fn text_page(index: u32, total: u32) -> String {
    let mut s = format!(
        "BT /F1 22 Tf 56 770 Td (Page {} of {total}) Tj ET\nBT /F1 10.5 Tf 56 740 Td 14 TL\n",
        index + 1
    );
    // Deterministic pseudo-random words, so every run measures identical files.
    let mut seed = index.wrapping_mul(2_654_435_761).wrapping_add(1);
    for _ in 0..48 {
        s.push('(');
        for w in 0..12 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            if w > 0 {
                s.push(' ');
            }
            s.push_str(WORDS[(seed >> 16) as usize % WORDS.len()]);
        }
        s.push_str(") Tj T*\n");
    }
    s.push_str("ET");
    s
}

fn vector_page(index: u32) -> String {
    let mut s = String::new();
    for y in 0..100u32 {
        for x in 0..80u32 {
            let gray = f64::from((x * 7 + y * 13 + index * 31) % 100) / 100.0;
            let _ = writeln!(s, "{gray:.2} g {} {} 6 6 re f", x * 7 + 20, y * 8 + 20);
        }
    }
    s.push_str("0.3 w 0.1 0.2 0.8 RG\n");
    for i in 0..2000u32 {
        let (x1, y1) = (20 + (i * 37) % 555, 20 + (i * 53) % 800);
        let (x2, y2) = (20 + (i * 91) % 555, 20 + (i * 17) % 800);
        let _ = writeln!(s, "{x1} {y1} m {x2} {y2} l S");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_files_open_with_blatt_pdf() {
        for (_, pages, kind) in [(0, 2, Kind::Text), (0, 1, Kind::Vector)] {
            let bytes = build(pages, kind);
            let doc = blatt_pdf::Document::open(bytes).unwrap();
            assert_eq!(doc.version().to_string(), "1.7");
            assert!(doc.bytes()[doc.startxref()..].starts_with(b"xref"));
        }
    }
}
