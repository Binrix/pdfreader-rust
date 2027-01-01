//! Writes files with forms.

use std::sync::Arc;

use crate::pdf::{PdfBuilder, encryption};

/// What every form here knows about fonts: Helvetica as `/Helv`.
pub const FONTS: &str = "/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv @F >> >>";

/// A page with its entries, and the numbers of the objects that are its annotations.
pub type Page<'a> = (&'a str, &'a [usize]);

/// Writes a stream as one of the objects for [`file`].
pub fn stream(entries: &str, data: &str) -> String {
    format!(
        "<< {entries} /Length {} >>\nstream\n{data}\nendstream",
        data.len()
    )
}

/// Writes the picture of a field that is as wide and high as this. It can use `/Helv`.
pub fn picture(width: u32, height: u32, data: &str) -> String {
    let entries = format!(
        "/Type /XObject /Subtype /Form /BBox [0 0 {width} {height}] \
         /Resources << /Font << /Helv @F >> >>"
    );
    stream(&entries, data)
}

/// Writes a file with `form` as the entries of its form, or none if that is empty.
///
/// The `objects` are counted from 0. They refer to each other as `@0`, `@1` and so on, to the pages
/// as `@P0`, and to the font Helvetica as `@F`. Lengths of streams do not count such references, so
/// there can be none in their data.
pub fn file<O: AsRef<str>>(form: &str, pages: &[Page<'_>], objects: &[O]) -> Arc<[u8]> {
    write(PdfBuilder::default(), form, pages, objects, "")
}

/// Does the same with more entries for the catalog.
pub fn file_with<O: AsRef<str>>(
    form: &str,
    pages: &[Page<'_>],
    objects: &[O],
    catalog: &str,
) -> Arc<[u8]> {
    write(PdfBuilder::default(), form, pages, objects, catalog)
}

/// Does the same as [`file`] with `permissions` as the `/P` of the encryption. The file opens without
/// a password.
pub fn protected<O: AsRef<str>>(
    permissions: i64,
    form: &str,
    pages: &[Page<'_>],
    objects: &[O],
) -> Arc<[u8]> {
    let mut b = PdfBuilder::default();
    let encryption = b.add(encryption(permissions));
    b.encrypt(&format!("{encryption} 0 R"));
    write(b, form, pages, objects, "")
}

fn write<O: AsRef<str>>(
    mut b: PdfBuilder,
    form: &str,
    pages: &[Page<'_>],
    objects: &[O],
    catalog: &str,
) -> Arc<[u8]> {
    let tree = b.reserve();
    let font = b.add_helvetica();
    let numbers: Vec<u32> = objects.iter().map(|_| b.reserve()).collect();
    let content = b.add_stream("");
    let page_numbers: Vec<u32> = pages.iter().map(|_| b.reserve()).collect();
    let resolved = |text: &str| {
        let mut parts = text.split('@');
        let mut out = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let (list, rest) = match part.as_bytes().first() {
                Some(b'F') => {
                    out += &format!("{font} 0 R{}", &part[1..]);
                    continue;
                }
                Some(b'P') => (&page_numbers, &part[1..]),
                _ => (&numbers, part),
            };
            let end = rest.find(|c: char| !c.is_ascii_digit());
            let (number, rest) = rest.split_at(end.unwrap_or(rest.len()));
            let number: usize = number.parse().expect("a number follows the sign");
            out += &format!("{} 0 R{rest}", list[number]);
        }
        out
    };
    for (number, object) in numbers.iter().zip(objects) {
        b.set(*number, resolved(object.as_ref()));
    }
    for (number, (entries, annotations)) in page_numbers.iter().zip(pages) {
        let list: Vec<String> = annotations
            .iter()
            .map(|nth| format!("{} 0 R", numbers[*nth]))
            .collect();
        let entries = resolved(entries);
        // Some tests bring a list of their own.
        let list = match entries.contains("/Annots") {
            true => String::new(),
            false => format!("/Annots [{}]", list.join(" ")),
        };
        b.set(
            *number,
            format!(
                "<< /Type /Page /Parent {tree} 0 R /Contents {content} 0 R /Resources << >> \
                 {list} {entries} >>"
            ),
        );
    }
    let form = match form {
        "" => String::new(),
        form => format!("/AcroForm << {} >>", resolved(form)),
    };
    b.finish(tree, &page_numbers, &format!("{form} {catalog}"))
}

/// Places of the fields in [`sample`], in the order of its form.
pub mod place {
    pub const NAME: u32 = 0;
    pub const NOTES: u32 = 1;
    pub const AGREE: u32 = 2;
    pub const COLOR: u32 = 3;
    pub const COUNTRY: u32 = 4;
    pub const TOPICS: u32 = 5;
    pub const SECRET: u32 = 6;
    pub const CODE: u32 = 7;
    pub const LOCKED: u32 = 8;
    /// On the second page.
    pub const CITY: u32 = 9;
}

/// Writes a form with a field of each kind on two pages of 300 by 400 points. Only the name has been
/// filled in, with “Old Name”.
///
/// The fields are below each other, 30 points apart, and begin 50 points from the left.
pub fn sample() -> Arc<[u8]> {
    let (pages, objects) = sample_parts();
    let pages: Vec<Page<'_>> = pages.iter().map(|(e, a)| (*e, &a[..])).collect();
    file(&sample_form(), &pages, &objects)
}

/// Writes the same form into a file that is encrypted with `permissions` as its `/P`.
pub fn protected_sample(permissions: i64) -> Arc<[u8]> {
    let (pages, objects) = sample_parts();
    let pages: Vec<Page<'_>> = pages.iter().map(|(e, a)| (*e, &a[..])).collect();
    protected(permissions, &sample_form(), &pages, &objects)
}

fn sample_form() -> String {
    format!("{FONTS} /Fields [@0 @1 @2 @3 @7 @8 @9 @10 @11 @12]")
}

type SampleParts = (Vec<(&'static str, Vec<usize>)>, Vec<String>);

fn sample_parts() -> SampleParts {
    let widget = |x: i32, top: i32, width: i32, height: i32, more: &str| {
        let (y0, y1) = (400 - top - height, 400 - top);
        format!(
            "<< /Type /Annot /Subtype /Widget /F 4 /Rect [{x} {y0} {} {y1}] \
             /MK << /BC [0 0 0] >> {more} >>",
            x + width
        )
    };
    let old = "/Tx BMC q BT /Helv 12 Tf 0 g 2 6 Td (Old Name) Tj ET Q EMC";
    let on = "q BT /Helv 12 Tf 3 3 Td (X) Tj ET Q";
    let button = |nth: usize, name: &str| {
        let more = format!("/Parent @3 /AS /Off /AP << /N << /{name} @15 >> >>");
        widget(50 + 30 * nth as i32, 130, 16, 16, &more)
    };
    let options = "/Opt [[(de) (Germany)] [(fr) (France)] (Italy) (Spain)]";
    let objects = vec![
        widget(
            50,
            20,
            200,
            20,
            "/FT /Tx /T (name) /TU (Full name) /V (Old Name) /AP << /N @14 >>",
        ),
        widget(50, 50, 200, 40, "/FT /Tx /T (notes) /Ff 4096"),
        widget(
            50,
            100,
            16,
            16,
            "/FT /Btn /T (agree) /AS /Off /AP << /N << /Yes @15 >> >>",
        ),
        "<< /FT /Btn /T (color) /Ff 49152 /Kids [@4 @5 @6] >>".into(),
        button(0, "red"),
        button(1, "green"),
        button(2, "blue"),
        widget(
            50,
            160,
            200,
            20,
            &format!("/FT /Ch /T (country) /Ff 131072 {options}"),
        ),
        widget(
            50,
            190,
            200,
            44,
            "/FT /Ch /T (topics) /Ff 2097152 /Opt [(One) (Two) (Three) (Four) (Five) (Six)]",
        ),
        widget(50, 250, 200, 20, "/FT /Tx /T (secret) /Ff 8192"),
        widget(50, 280, 200, 20, "/FT /Tx /T (code) /Ff 16777216 /MaxLen 8"),
        widget(50, 310, 200, 20, "/FT /Tx /T (locked) /Ff 1 /V (fixed)"),
        widget(50, 20, 200, 20, "/FT /Tx /T (city)"),
        // Nothing, so that the numbers stay the same if there is another field one day.
        "null".into(),
        picture(200, 20, old),
        picture(16, 16, on),
    ];
    let size = "/MediaBox [0 0 300 400]";
    let pages = vec![
        (size, vec![0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11]),
        (size, vec![12]),
    ];
    (pages, objects)
}
