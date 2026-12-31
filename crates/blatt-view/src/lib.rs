//! Viewer core of Blatt, independent of any GUI toolkit.
//!
//! A [`Viewer`] lays pages out in rows of one or two, see [`Arrangement`], decides which
//! tiles a viewport needs, keeps rendered tiles in a cache with a memory budget and
//! tells the GUI what to draw, including stand-ins from other zoom levels
//! while sharp tiles are still missing. It owns no threads and never blocks;
//! the GUI moves [`Job`]s to render threads, for example through a
//! [`JobQueue`].
//!
//! All coordinates are device pixels in document space: the stack of pages
//! starts at (0, 0) and the viewport is a window into it. Rendering happens
//! at zoom × device scale, so text stays sharp on scaled displays.
//!
//! Render calls cover [`Config::render_edge`] pixels (1024 by default). The
//! render thread cuts the result into GPU tiles of [`Config::gpu_edge`] pixels
//! (256), stored in whatever type the GUI draws from, see [`PixelBuffer`]. A visible
//! page that nothing in the cache covers first gets a coarse whole-page image
//! ([`Config::coarse_zoom`]), which stays valid at every zoom.
//!
//! Pages can change while they are open, and come, go and move. [`Viewer::revise`] keeps the tiles
//! of all others, and shows the old ones of the revised pages until the new ones are there.
//!
//! [`Viewer::set_view`] plans before the window exists, with the geometry
//! saved from the last run; the real values later keep whatever still fits.
//!
//! # Examples
//!
//! ```
//! use blatt_render::{Size, Tile, TileGrid};
//! use blatt_view::{Config, Rect, Viewer};
//!
//! let a4 = Size { width: 595.0, height: 842.0 };
//! let mut viewer = Viewer::<Vec<u8>>::new(vec![a4; 3], Config::default());
//! let plan = viewer.set_viewport(Rect::new(0.0, 0.0, 800.0, 600.0));
//!
//! // A real GUI sends the jobs to render threads; here they are "rendered" white.
//! for job in &plan.jobs {
//!     let r = &job.request;
//!     let grid = TileGrid::with_edge(a4, r.scale, r.edge);
//!     let (width, height) = grid.tile_size(r.col, r.row);
//!     let tile = Tile {
//!         page: r.page, scale: r.scale, edge: r.edge, col: r.col, row: r.row,
//!         width, height, rgba: vec![255; (width * height * 4) as usize],
//!     };
//!     viewer.finish(job, job.cut(&tile));
//! }
//!
//! let frame = viewer.frame();
//! assert!(frame.complete);
//! assert!(frame.tiles.iter().all(|d| d.sharp));
//! ```

mod cache;
mod cover;
mod geom;
mod gpu;
mod layout;
mod plan;
mod queue;
mod viewer;

pub use geom::{Point, Rect};
pub use gpu::{GpuTile, PixelBuffer, RenderKey};
pub use layout::{Arrangement, Layout, PagePoint, PageSlot, Row, Spacing};
pub use queue::JobQueue;
pub use viewer::{
    COARSE_MAX_EDGE, Config, Drawable, Frame, Job, MAX_DEVICE_SCALE, MAX_ZOOM, MIN_DEVICE_SCALE,
    MIN_ZOOM, Outcome, Plan, Revision, Revisions, Viewer,
};
