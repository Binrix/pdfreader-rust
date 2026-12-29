//! Prints the text of one page plus the document's outline, labels and links.
//!
//! ```text
//! cargo run --release -p blatt-text --example text-dump -- FILE.pdf [PAGE]
//! ```

use std::error::Error;
use std::sync::Arc;

use blatt_text::{OutlineItem, PdfFile, TextDocument};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("usage: text-dump FILE.pdf [PAGE]")?;
    let page: usize = args.next().map_or(Ok(0), |p| p.parse())?;
    let data: Arc<[u8]> = std::fs::read(path)?.into();
    let doc = TextDocument::open(&PdfFile::new(data))?;

    let text = doc.page_text(page)?;
    println!("--- page {page}: {} lines ---", text.lines.len());
    println!("{}", text.text());

    println!("--- outline ---");
    print_outline(&doc.outline(), 0);
    if let Some(labels) = doc.page_labels() {
        let shown = labels.iter().take(12).cloned().collect::<Vec<_>>();
        println!("--- labels: {} … ---", shown.join(", "));
    }
    println!("--- links on page {page} ---");
    for link in doc.links(page)? {
        println!("{:?} -> {:?}", link.areas, link.target);
    }
    Ok(())
}

fn print_outline(items: &[OutlineItem], depth: usize) {
    for item in items.iter().take(30) {
        println!("{}{} -> {:?}", "  ".repeat(depth), item.title, item.target);
        if depth < 2 {
            print_outline(&item.children, depth + 1);
        }
    }
}
