//! Transparency groups, which other programs put around their highlights.
//!
//! hayro 0.10.0 draws every group apart from the page, and a highlight that should let the text
//! shine through hides it. The copy in `vendor` does so only for groups that need it.

use blatt_render::{PdfFile, Renderer, Tile};
use blatt_render_hayro::HayroRenderer;
use blatt_testkit::backend::{pixel, render, whole_page};
use blatt_testkit::pdf::PdfBuilder;

const GROUP: &str = "/Group << /S /Transparency >>";
const SPELLED_OUT: &str = "/Group << /S /Transparency /I false /K false /CS /DeviceRGB >>";
const ISOLATED: &str = "/Group << /S /Transparency /I true >>";
const KNOCKOUT: &str = "/Group << /S /Transparency /I true /K true >>";

/// Letters, and a black bar that is easier to find.
const TEXT: &str = "0 g BT /F 40 Tf 20 40 Td (Text) Tj ET 120 20 20 60 re f ";
/// A marker over both, to be multiplied with what is below.
const YELLOW: &str = "1 1 0 rg 10 30 180 40 re f ";

const ON_BAR: (u32, u32) = (130, 50);
const BESIDE_BAR: (u32, u32) = (160, 50);

/// A form: the entry for its group, if it is one, and its content.
///
/// The content can draw the next form as `/X`. `/M gs` multiplies with what is below, and
/// `/H gs` makes everything half transparent.
type Form<'a> = (&'a str, &'a str);

/// Draws a page of 200 by 100 points with [`TEXT`] below an annotation that looks like the
/// first of `forms`.
fn draw(forms: &[Form<'_>]) -> Tile {
    let mut b = PdfBuilder::default();
    let tree = b.reserve();
    let font = b.add_helvetica();
    let mut next = None;
    for (group, content) in forms.iter().rev() {
        let inner = next.map_or(String::new(), |form| format!("/X {form} 0 R"));
        let entries = format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 200 100] {group} /Resources << \
             /ExtGState << /M << /BM /Multiply >> /H << /ca 0.5 >> >> /XObject << {inner} >> >>"
        );
        next = Some(b.add_stream_with(&entries, content));
    }
    let look = next.expect("an annotation needs at least one form");
    let content = b.add_stream(TEXT);
    let page = b.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 200 100] /Contents {content} 0 R \
         /Resources << /Font << /F {font} 0 R >> >> \
         /Annots [<< /Type /Annot /Subtype /Highlight /F 4 /Rect [0 0 200 100] \
         /AP << /N {look} 0 R >> >>] >>"
    ));
    let renderer = HayroRenderer::new();
    let file = PdfFile::new(b.finish(tree, &[page], ""));
    render(&renderer, &renderer.open(&file).unwrap(), &whole_page(2.0))
}

/// Returns the red, green and blue of a place in points from the bottom-left corner.
fn color(page: &Tile, (x, y): (u32, u32)) -> [u8; 3] {
    let [red, green, blue, _] = pixel(page, 2 * x, 2 * (100 - y));
    [red, green, blue]
}

/// How much hayro may round colors differently, out of 255.
const ROUNDING: u8 = 1;

/// Checks that two pages look the same.
fn assert_same(page: &Tile, expected: &Tile, what: &str) {
    assert_eq!((page.width, page.height), (expected.width, expected.height));
    let pairs = page.rgba.iter().zip(&expected.rgba);
    let most = pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(most <= ROUNDING, "{what}: differs by up to {most}");
}

#[test]
fn text_shines_through_highlights_of_every_build() {
    let fill = format!("/M gs {YELLOW}");
    let plain = draw(&[("", &fill)]);
    assert_eq!(color(&plain, ON_BAR), [0, 0, 0]);
    assert_eq!(color(&plain, BESIDE_BAR), [255, 255, 0]);

    let builds: [(&str, &[Form<'_>]); 9] = [
        ("group around the fill", &[(GROUP, &fill)]),
        ("group that says what it is not", &[(SPELLED_OUT, &fill)]),
        (
            "group around a form",
            &[(GROUP, "/M gs /X Do"), ("", YELLOW)],
        ),
        (
            "group around a group",
            &[(GROUP, "/M gs /X Do"), (GROUP, YELLOW)],
        ),
        (
            "group around an isolated group",
            &[(GROUP, "/M gs /X Do"), (ISOLATED, YELLOW)],
        ),
        (
            "form around a group",
            &[("", "/M gs /X Do"), (GROUP, YELLOW)],
        ),
        (
            "form around an isolated group",
            &[("", "/M gs /X Do"), (ISOLATED, YELLOW)],
        ),
        (
            "form around a group that multiplies itself",
            &[("", "/X Do"), (GROUP, &fill)],
        ),
        (
            "three groups",
            &[(GROUP, "/X Do"), (GROUP, "/M gs /X Do"), (GROUP, YELLOW)],
        ),
    ];
    for (what, forms) in builds {
        assert_same(&draw(forms), &plain, what);
    }
}

#[test]
fn groups_look_like_what_is_in_them() {
    // Two shapes that overlap each other and the text, and one that covers both.
    let shapes = "q /H gs 1 0 0 rg 10 20 100 50 re f 0 0 1 rg 60 30 120 50 re f Q \
                  q /M gs 0 1 1 rg 90 10 40 80 re f Q 0 1 0 rg 150 10 20 80 re f";
    let plain = draw(&[("", shapes)]);
    assert_same(&draw(&[(GROUP, shapes)]), &plain, "one group");
    let nested = [(GROUP, "/X Do"), (GROUP, shapes)];
    assert_same(&draw(&nested), &plain, "a group in a group");
}

#[test]
fn isolated_groups_blend_with_nothing_outside() {
    let fill = format!("/M gs {YELLOW}");
    let builds: [&[Form<'_>]; 3] = [
        &[(ISOLATED, &fill)],
        &[(ISOLATED, "/X Do"), (GROUP, &fill)],
        &[(GROUP, "/X Do"), (ISOLATED, &fill)],
    ];
    for forms in builds {
        let page = draw(forms);
        assert_eq!(color(&page, ON_BAR), [255, 255, 0], "{forms:?}");
        assert_eq!(color(&page, BESIDE_BAR), [255, 255, 0], "{forms:?}");
    }
}

#[test]
fn groups_blend_with_what_is_before_them_except_in_a_knockout_group() {
    let gray = "0.6 g 0 0 200 100 re f /X Do";
    let fill = format!("/M gs {YELLOW}");
    // Six tenths of yellow, or all of it.
    for (outer, expected) in [(ISOLATED, 153), (KNOCKOUT, 255)] {
        let [red, green, blue] = color(&draw(&[(outer, gray), (GROUP, &fill)]), ON_BAR);
        assert!(red.abs_diff(expected) <= ROUNDING, "{outer}: {red}");
        assert_eq!((green, blue), (red, 0), "{outer}");
    }
}
