//! Draws what hayro leaves out: markings of text and notes that have no picture of their own.
//!
//! They look the same as those that Blatt writes into files. Nothing is changed in the file for
//! that, and the picture of a page has them from the beginning.

use blatt_render::TileGrid;
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, BezPath};
use hayro::vello_cpu::RenderContext;
use hayro::vello_cpu::color::AlphaColor;
use hayro::vello_cpu::peniko::{BlendMode, Compose, Fill, Mix};

use crate::area::Area;
use crate::onto;

/// Draws them above everything else that is in `area` of a page.
pub fn draw(page: &Page<'_>, grid: &TileGrid, area: &Area, ctx: &mut RenderContext) {
    let missing = blatt_pdf::undrawn(page);
    if missing.is_empty() {
        return;
    }
    // hayro leaves these as the last thing on the page has needed them.
    ctx.reset_mask();
    ctx.reset_paint_transform();
    ctx.set_fill_rule(Fill::NonZero);
    ctx.set_transform(Affine::IDENTITY);
    let transform = onto(area, grid);
    for annotation in missing {
        for layer in annotation.layers {
            let mut path = BezPath::new();
            for shape in layer.shapes {
                let corners = shape.0.map(|[x, y]| (f64::from(x), f64::from(y)));
                let [top_left, top_right, bottom_left, bottom_right] = corners;
                path.move_to(top_left);
                path.line_to(top_right);
                path.line_to(bottom_right);
                path.line_to(bottom_left);
                path.close_path();
            }
            let mix = if layer.is_tint {
                Mix::Multiply
            } else {
                Mix::Normal
            };
            let [red, green, blue] = layer.color;
            let color = AlphaColor::from_rgb8(red, green, blue);
            ctx.set_blend_mode(BlendMode::new(mix, Compose::SrcOver));
            ctx.set_paint(color.with_alpha(annotation.opacity));
            ctx.fill_path(&(transform * path));
        }
    }
}
