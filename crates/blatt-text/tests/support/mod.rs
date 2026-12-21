//! Writes small PDFs for the integration tests.

use std::fmt::Write as _;
use std::sync::Arc;

/// Collects numbered objects and writes them with a valid cross-reference table.
#[derive(Default)]
pub struct PdfBuilder {
    objects: Vec<String>,
}

impl PdfBuilder {
    /// Reserves an object number, to be filled with [`set`](Self::set).
    pub fn reserve(&mut self) -> u32 {
        self.objects.push(String::new());
        self.objects.len() as u32
    }

    pub fn set(&mut self, num: u32, body: impl Into<String>) {
        self.objects[num as usize - 1] = body.into();
    }

    pub fn add(&mut self, body: impl Into<String>) -> u32 {
        let num = self.reserve();
        self.set(num, body);
        num
    }

    pub fn add_stream(&mut self, content: &str) -> u32 {
        self.add(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ))
    }

    /// Adds a catalog with a page tree holding `pages` (page object numbers) plus `extra` entries.
    pub fn finish(mut self, pages_obj: u32, pages: &[u32], extra: &str) -> Arc<[u8]> {
        let kids: Vec<String> = pages.iter().map(|p| format!("{p} 0 R")).collect();
        self.set(
            pages_obj,
            format!(
                "<< /Type /Pages /Kids [{}] /Count {} >>",
                kids.join(" "),
                pages.len()
            ),
        );
        let root = self.add(format!(
            "<< /Type /Catalog /Pages {pages_obj} 0 R {extra} >>"
        ));

        let mut pdf = String::from("%PDF-1.7\n");
        let mut offsets = Vec::new();
        for (i, body) in self.objects.iter().enumerate() {
            offsets.push(pdf.len());
            let _ = write!(pdf, "{} 0 obj\n{body}\nendobj\n", i + 1);
        }
        let xref = pdf.len();
        let _ = write!(
            pdf,
            "xref\n0 {}\n0000000000 65535 f \n",
            self.objects.len() + 1
        );
        for o in offsets {
            let _ = writeln!(pdf, "{o:010} 00000 n ");
        }
        let _ = write!(
            pdf,
            "trailer\n<< /Size {} /Root {root} 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            self.objects.len() + 1
        );
        Arc::from(pdf.into_bytes())
    }
}

/// A Letter-sized page (612 × 792 pt) using Helvetica as `/F1`.
pub fn page(pages_obj: u32, font: u32, contents: u32, extra: &str) -> String {
    format!(
        "<< /Type /Page /Parent {pages_obj} 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F1 {font} 0 R >> >> /Contents {contents} 0 R {extra} >>"
    )
}

pub fn helvetica(b: &mut PdfBuilder) -> u32 {
    b.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")
}
