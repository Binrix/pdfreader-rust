//! Writes small PDF files.

use std::sync::Arc;

/// Places an image so that it fills an A4 page.
pub const FULL_PAGE: &str = "q 595 0 0 842 0 0 cm /I Do Q";

/// Collects numbered objects and writes them with a valid cross-reference table.
#[derive(Debug, Default)]
pub struct PdfBuilder {
    objects: Vec<Vec<u8>>,
    /// More entries of the trailer.
    trailer: String,
}

impl PdfBuilder {
    /// Reserves an object number, to be filled with [`set`](Self::set).
    pub fn reserve(&mut self) -> u32 {
        self.objects.push(Vec::new());
        self.objects.len() as u32
    }

    /// Fills the object `num`.
    ///
    /// # Panics
    ///
    /// Panics if the number has not been handed out.
    pub fn set(&mut self, num: u32, body: impl Into<Vec<u8>>) {
        self.objects[num as usize - 1] = body.into();
    }

    /// Adds an object and returns its number.
    pub fn add(&mut self, body: impl Into<Vec<u8>>) -> u32 {
        self.objects.push(body.into());
        self.objects.len() as u32
    }

    /// Adds a stream with nothing but `data`, such as the content of a page.
    pub fn add_stream(&mut self, data: impl AsRef<[u8]>) -> u32 {
        self.add_stream_with("", data)
    }

    /// Adds a stream with `entries` in its dictionary besides the length.
    pub fn add_stream_with(&mut self, entries: &str, data: impl AsRef<[u8]>) -> u32 {
        let data = data.as_ref();
        let head = format!("<< {entries} /Length {} >>\nstream\n", data.len());
        self.add([head.as_bytes(), data, b"\nendstream"].concat())
    }

    /// Adds the font Helvetica with the encoding of Windows.
    pub fn add_helvetica(&mut self) -> u32 {
        self.add(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        )
    }

    /// Encrypts the file with this dictionary or a reference to it, see [`encryption`].
    pub fn encrypt(&mut self, encryption: &str) {
        self.trailer = format!("/Encrypt {encryption}");
    }

    /// Writes the file. The object `tree` becomes the page tree and holds the objects
    /// `pages`; the catalog gets `extra` entries.
    pub fn finish(mut self, tree: u32, pages: &[u32], extra: &str) -> Arc<[u8]> {
        let kids: Vec<String> = pages.iter().map(|p| format!("{p} 0 R")).collect();
        let (kids, count) = (kids.join(" "), pages.len());
        self.set(
            tree,
            format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>"),
        );
        let root = self.add(format!("<< /Type /Catalog /Pages {tree} 0 R {extra} >>"));
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::with_capacity(self.objects.len());
        for (i, body) in self.objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n", i + 1).bytes());
            pdf.extend(body);
            pdf.extend(b"\nendobj\n");
        }
        let (xref, size) = (pdf.len(), offsets.len() + 1);
        pdf.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        let more = self.trailer;
        let trailer = format!(
            "trailer\n<< /Size {size} /Root {root} 0 R {more} >>\nstartxref\n{xref}\n%%EOF\n"
        );
        pdf.extend(trailer.bytes());
        pdf.into()
    }
}

/// Describes a Letter-sized page (612 × 792 pt) with the object `font` as `/F1`.
pub fn letter_page(tree: u32, font: u32, contents: u32, extra: &str) -> String {
    format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F1 {font} 0 R >> >> /Contents {contents} 0 R {extra} >>"
    )
}

/// Describes an encryption for [`PdfBuilder::encrypt`] with `permissions` as its `/P`.
///
/// The file opens without a password. Its strings and streams stay as they are, which the
/// standard allows, so that tests need no cipher.
pub fn encryption(permissions: i64) -> String {
    // The SHA-256 of an empty password with a salt of zeros, and then the salts.
    let user = "af5570f5a1810b7af78caf4bc70a660f0df51e42baf91d4de5b2328de0e83dfc";
    let zeros = |bytes: usize| "00".repeat(bytes);
    format!(
        "<< /Filter /Standard /V 5 /R 5 /Length 256 /P {permissions} \
         /O <{}> /U <{user}{}> /OE <{key}> /UE <{key}> /EncryptMetadata false >>",
        zeros(48),
        zeros(16),
        key = zeros(32)
    )
}

/// Writes a file of pages, each with its own entries and content; `/F` is Helvetica.
pub fn document<E: AsRef<str>, C: AsRef<[u8]>>(
    pages: impl IntoIterator<Item = (E, C)>,
) -> Arc<[u8]> {
    write_pages(PdfBuilder::default(), pages)
}

/// Writes a file like [`document`] does, but encrypted and with `permissions` as its `/P`.
pub fn protected<E: AsRef<str>, C: AsRef<[u8]>>(
    permissions: i64,
    pages: impl IntoIterator<Item = (E, C)>,
) -> Arc<[u8]> {
    let mut b = PdfBuilder::default();
    let encryption = b.add(encryption(permissions));
    b.encrypt(&format!("{encryption} 0 R"));
    write_pages(b, pages)
}

fn write_pages<E: AsRef<str>, C: AsRef<[u8]>>(
    mut b: PdfBuilder,
    pages: impl IntoIterator<Item = (E, C)>,
) -> Arc<[u8]> {
    let tree = b.reserve();
    let font = b.add_helvetica();
    let pages: Vec<u32> = pages
        .into_iter()
        .map(|(entries, content)| {
            let content = b.add_stream(content);
            b.add(format!(
                "<< /Type /Page /Parent {tree} 0 R /Contents {content} 0 R \
                 /Resources << /Font << /F {font} 0 R >> >> {} >>",
                entries.as_ref()
            ))
        })
        .collect();
    b.finish(tree, &pages, "")
}

/// Writes one page with `entries`, which tell its size, and `content`; `/F` is Helvetica.
pub fn one_page(entries: &str, content: &str) -> Arc<[u8]> {
    document([(entries, content)])
}

/// Writes one A4 page with `extra` entries, showing `content`; `/F` is Helvetica.
pub fn a4(extra: &str, content: &str) -> Arc<[u8]> {
    one_page(&format!("/MediaBox [0 0 595 842] {extra}"), content)
}

/// Writes one A4 page with `extra` entries that can show an image `/I` of
/// `width` by `height` pixels, a form `/X` with the content `form`, and draw
/// through a soft mask with the graphics state `/G`.
pub fn a4_with_image(
    extra: &str,
    content: &str,
    (width, height): (u32, u32),
    form: &str,
) -> Arc<[u8]> {
    let mut b = PdfBuilder::default();
    let tree = b.reserve();
    let font = b.add_helvetica();
    // A different gray for each pixel nearby, so that no shift goes unnoticed.
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x * 7 + y * 3) as u8));
    let image = b.add_stream_with(
        &format!(
            "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
             /BitsPerComponent 8 /ColorSpace /DeviceGray"
        ),
        pixels.collect::<Vec<u8>>(),
    );
    let form = b.add_stream_with(
        &format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 595 842] \
             /Matrix [0.5 0 0 0.5 0 0] /Resources << /XObject << /I {image} 0 R >> >>"
        ),
        form,
    );
    let mask = b.add_stream_with(
        "/Type /XObject /Subtype /Form /BBox [0 0 595 842] \
         /Group << /S /Transparency /CS /DeviceGray >>",
        "1 g 0 0 595 842 re f",
    );
    let state = b.add(format!("<< /SMask << /S /Luminosity /G {mask} 0 R >> >>"));
    let content = b.add_stream(content);
    let page = b.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /Contents {content} 0 R /MediaBox [0 0 595 842] \
         /Resources << /Font << /F {font} 0 R >> /XObject << /I {image} 0 R /X {form} 0 R >> \
         /ExtGState << /G {state} 0 R >> >> {extra} >>"
    ));
    b.finish(tree, &[page], "")
}
