//! Pixel comparison of the page images two backend runs produced.
//!
//! Neither backend is ground truth, so the numbers only show where the two
//! disagree; the images themselves decide which one is right.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;

use crate::Result;

// Below this per-channel difference, two pixels count as equal: anti-aliasing
// and gamma choices alone produce small deviations along every edge.
const VISIBLE: u8 = 32;

struct Rgba {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

/// Compares every PNG that exists in both `a` and `b` and prints a table.
pub fn compare_dirs(a: &Path, b: &Path) -> Result<()> {
    let mut names: Vec<_> = fs::read_dir(a)?
        .filter_map(|e| e.ok().map(|e| e.file_name()))
        .filter(|n| n.to_string_lossy().ends_with(".png") && b.join(n).exists())
        .collect();
    names.sort();
    if names.is_empty() {
        return Err("no PNG present in both directories".into());
    }

    let mut s = String::from(
        "| Image | Size | Mean abs diff | Pixels differing visibly |\n|---|---|---:|---:|\n",
    );
    for name in names {
        let (x, y) = (read(&a.join(&name))?, read(&b.join(&name))?);
        let label = name.to_string_lossy();
        if (x.width, x.height) != (y.width, y.height) {
            let _ = writeln!(
                s,
                "| {label} | {}×{} vs {}×{} | – | – |",
                x.width, x.height, y.width, y.height
            );
            continue;
        }
        let (mean, visible) = difference(&x.data, &y.data);
        let _ = writeln!(
            s,
            "| {label} | {}×{} | {mean:.2} | {visible:.2} % |",
            x.width, x.height
        );
    }
    let _ = writeln!(
        s,
        "\nMean abs diff is per channel on a 0–255 scale. Visible means any channel differs by more than {VISIBLE}."
    );
    println!("{s}");
    Ok(())
}

fn difference(a: &[u8], b: &[u8]) -> (f64, f64) {
    let mut sum = 0u64;
    let mut visible = 0usize;
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        let mut max = 0u8;
        for (ca, cb) in pa.iter().zip(pb) {
            let d = ca.abs_diff(*cb);
            sum += u64::from(d);
            max = max.max(d);
        }
        if max > VISIBLE {
            visible += 1;
        }
    }
    let pixels = (a.len() / 4).max(1);
    (
        sum as f64 / a.len().max(1) as f64,
        visible as f64 * 100.0 / pixels as f64,
    )
}

fn read(path: &Path) -> Result<Rgba> {
    let mut reader = png::Decoder::new(BufReader::new(File::open(path)?)).read_info()?;
    let mut data = vec![0; reader.output_buffer_size().ok_or("PNG too large")?];
    let info = reader.next_frame(&mut data)?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(format!("{}: expected 8-bit RGBA", path.display()).into());
    }
    data.truncate(info.buffer_size());
    Ok(Rgba {
        width: info.width,
        height: info.height,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_images_do_not_differ() {
        let px = [10, 20, 30, 255, 200, 100, 0, 255];
        assert_eq!(difference(&px, &px), (0.0, 0.0));
    }

    #[test]
    fn small_deviations_are_not_visible() {
        let a = [100, 100, 100, 255];
        let b = [120, 100, 100, 255];
        let (mean, visible) = difference(&a, &b);
        assert_eq!(mean, 5.0);
        assert_eq!(visible, 0.0);
    }

    #[test]
    fn large_deviations_are_visible() {
        let a = [0, 0, 0, 255, 0, 0, 0, 255];
        let b = [255, 255, 255, 255, 0, 0, 0, 255];
        assert_eq!(difference(&a, &b).1, 50.0);
    }
}
