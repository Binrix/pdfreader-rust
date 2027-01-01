//! Draws a small part of a page right away, for something that only shows for a moment.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use blatt_render::{PdfFile, TileGrid};
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::{TRANSPARENT, WHITE};

use crate::area::Area;
use crate::recordings::Recordings;
use crate::{Error, HayroRenderer, Painter, size};

/// Draws a part of a page on the calling thread: x, y, width and height in pixels of the whole page at
/// `scale`. It looks the same as the tiles there.
///
/// Returns RGBA pixels with premultiplied alpha. With `is_paper`, the page is white, and otherwise
/// what is below it shines through.
///
/// # Errors
///
/// Returns an error if hayro cannot read the file or panics on the page, and if the part is not on
/// it.
pub fn draw_part(
    file: &PdfFile,
    page: u32,
    scale: f32,
    [x, y, width, height]: [u32; 4],
    is_paper: bool,
) -> Result<Vec<u8>, Error> {
    let draw = || {
        let data = Arc::new(Arc::clone(file.data()));
        let pdf = Pdf::new_with_password(data, file.password())?;
        let recordings = Recordings::default();
        let mut painter = Painter::new(&pdf, HayroRenderer::new(), &recordings);
        let page = painter.page(page)?;
        let grid = TileGrid::whole_page(size(page), scale);
        let is_on_page = |from: u32, length: u32, most: u32| {
            length > 0 && from.checked_add(length).is_some_and(|end| end <= most)
        };
        if !is_on_page(x, width, grid.width_px) || !is_on_page(y, height, grid.height_px) {
            return Err(Error::TileOutOfRange);
        }
        let side = |length: u32| u16::try_from(length).map_err(|_| Error::TileTooLarge);
        let area = Area {
            x,
            y,
            width: side(width)?,
            height: side(height)?,
        };
        let scene = painter.draw(page, &grid, &area, 0);
        let paper = if is_paper { WHITE } else { TRANSPARENT };
        Ok(painter.rasterize(&scene, &area, &area, paper))
    };
    catch_unwind(AssertUnwindSafe(draw)).unwrap_or(Err(Error::WorkerGone))
}

#[cfg(test)]
mod tests {
    use blatt_render::Renderer;
    use blatt_testkit::backend::{render, whole_page};
    use blatt_testkit::pdf;

    use super::*;

    #[test]
    fn a_part_looks_like_the_same_place_on_the_page() {
        let content = "BT /F 12 Tf 20 100 Td (Some text) Tj ET 1 0 0 rg 40.3 90.7 50 3 re f";
        let file = PdfFile::new(pdf::one_page("/MediaBox [0 0 200.5 150.3]", content));
        let renderer = HayroRenderer::new();
        for scale in [1.0, 1.37, 2.5] {
            let whole = render(
                &renderer,
                &renderer.open(&file).unwrap(),
                &whole_page(scale),
            );
            let part = [9, 11, 80, 60];
            let drawn = draw_part(&file, 0, scale, part, true).unwrap();
            let (pixels, _) = drawn.as_chunks::<4>();
            for (i, pixel) in pixels.iter().enumerate() {
                let (x, y) = (part[0] + i as u32 % part[2], part[1] + i as u32 / part[2]);
                let expected = blatt_testkit::backend::pixel(&whole, x, y);
                assert_eq!(*pixel, expected, "({x}, {y}) at {scale}");
            }
            // Without paper, the same has to come out above something white.
            let drawn = draw_part(&file, 0, scale, part, false).unwrap();
            let mut is_clear = false;
            for (clear, white) in drawn.as_chunks::<4>().0.iter().zip(pixels) {
                let over = [0, 1, 2].map(|i| clear[i].saturating_add(255 - clear[3]));
                assert!(over.iter().zip(white).all(|(a, b)| a.abs_diff(*b) <= 1));
                is_clear |= clear[3] == 0;
            }
            assert!(is_clear);
        }
    }

    #[test]
    fn parts_beside_the_page_and_broken_files_are_errors() {
        let file = PdfFile::new(pdf::one_page("/MediaBox [0 0 100 100]", ""));
        let draw = |page, part| draw_part(&file, page, 1.0, part, true).err();
        assert_eq!(draw(0, [0, 0, 100, 100]), None);
        assert_eq!(draw(0, [1, 0, 100, 100]), Some(Error::TileOutOfRange));
        assert_eq!(draw(0, [0, 0, 0, 5]), Some(Error::TileOutOfRange));
        let missing = Error::PageOutOfRange { page: 1, count: 1 };
        assert_eq!(draw(1, [0, 0, 5, 5]), Some(missing));
        let broken = PdfFile::new(b"nothing".to_vec());
        assert!(draw_part(&broken, 0, 1.0, [0, 0, 1, 1], true).is_err());
    }
}
