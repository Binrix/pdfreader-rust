//! Small PDF files for tests.

use std::sync::Arc;

/// Places an image so that it fills an A4 page.
pub const FULL_PAGE: &str = "q 595 0 0 842 0 0 cm /I Do Q";

/// One A4 page with `extra` entries, showing `content`; `/F` is Helvetica.
pub fn a4(extra: &str, content: &str) -> Arc<[u8]> {
    one_page(&format!("/MediaBox [0 0 595 842] {extra}"), content)
}

/// The same with `entries` that also tell the size of the page.
pub fn one_page(entries: &str, content: &str) -> Arc<[u8]> {
    page_with("", &[], entries, content)
}

/// One A4 page with `extra` entries that can also show an image `/I` of
/// `width` by `height` pixels, a form `/X` with the content `form`, and draw
/// through a soft mask with the graphics state `/G`.
pub fn a4_with_image(
    extra: &str,
    content: &str,
    (width, height): (u32, u32),
    form: &str,
) -> Arc<[u8]> {
    // A different gray for each pixel nearby, so that no shift goes unnoticed.
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x * 7 + y * 3) as u8));
    let image = format!(
        "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
         /BitsPerComponent 8 /ColorSpace /DeviceGray"
    );
    let form_entries = "/Type /XObject /Subtype /Form /BBox [0 0 595 842] \
                        /Matrix [0.5 0 0 0.5 0 0] /Resources << /XObject << /I 6 0 R >> >>";
    let mask = "/Type /XObject /Subtype /Form /BBox [0 0 595 842] \
                /Group << /S /Transparency /CS /DeviceGray >>";
    let objects = [
        stream(&image, &pixels.collect::<Vec<_>>()),
        stream(form_entries, form.as_bytes()),
        b"<< /SMask << /S /Luminosity /G 9 0 R >> >>".to_vec(),
        stream(mask, b"1 g 0 0 595 842 re f"),
    ];
    page_with(
        "/XObject << /I 6 0 R /X 7 0 R >> /ExtGState << /G 8 0 R >>",
        &objects,
        &format!("/MediaBox [0 0 595 842] {extra}"),
        content,
    )
}

fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let head = format!("<< {entries} /Length {} >>\nstream\n", data.len());
    [head.as_bytes(), data, b"\nendstream"].concat()
}

/// A file with a single page; `more` are the objects from number 6 on.
fn page_with(resources: &str, more: &[Vec<u8>], entries: &str, content: &str) -> Arc<[u8]> {
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R \
         /Resources << /Font << /F 5 0 R >> {resources} >> {entries} >>"
    );
    let first = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        page.into_bytes(),
        stream("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in first.iter().chain(more).enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n", i + 1).bytes());
        pdf.extend(body);
        pdf.extend(b"\nendobj\n");
    }
    let xref = pdf.len();
    let size = offsets.len() + 1;
    pdf.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
    for offset in offsets {
        pdf.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    let trailer = format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n");
    pdf.extend(trailer.bytes());
    Arc::from(pdf)
}
