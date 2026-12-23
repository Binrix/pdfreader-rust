//! Pixels in the form Slint draws them.
//!
//! Render threads write into Slint's own buffers. The UI thread never touches
//! a pixel, it only hands over references.

use blatt_view::PixelBuffer;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

pub type GpuTile = blatt_view::GpuTile<Pixels>;
pub type Outcome = blatt_view::Outcome<Pixels>;
pub type Drawable = blatt_view::Drawable<Pixels>;
pub type Frame = blatt_view::Frame<Pixels>;
pub type Viewer = blatt_view::Viewer<Pixels>;

/// The pixels of one tile, shared with the image that shows them.
#[derive(Debug, Clone)]
pub struct Pixels(SharedPixelBuffer<Rgba8Pixel>);

impl Pixels {
    /// Returns an image of these pixels, without copying them.
    pub fn image(&self) -> Image {
        Image::from_rgba8_premultiplied(self.0.clone())
    }

    /// Returns the bytes of all pixels, row by row without gaps.
    #[cfg(any(test, feature = "pixel-check"))]
    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl PixelBuffer for Pixels {
    fn with_size(width: u32, height: u32) -> Self {
        // About twice as fast as `new` for tiles and strips; the compiler does not vectorize its loop.
        let zeros = vec![0u8; width as usize * height as usize * 4];
        Self(SharedPixelBuffer::clone_from_slice(&zeros, width, height))
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        self.0.make_mut_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_share_the_pixels() {
        let mut pixels = Pixels::with_size(3, 2);
        pixels.bytes_mut().copy_from_slice(&[7; 24]);
        let image = pixels.image();
        assert_eq!((image.size().width, image.size().height), (3, 2));
        let shown = image.to_rgba8_premultiplied().unwrap();
        assert_eq!(shown.as_bytes().as_ptr(), pixels.as_bytes().as_ptr());
        assert_eq!(shown.as_bytes(), [7; 24]);
    }
}
