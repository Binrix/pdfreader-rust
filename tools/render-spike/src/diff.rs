//! Pixel comparison of the page images two backend runs produced.
//!
//! Neither backend is ground truth, so the numbers only show where the two
//! disagree; the images themselves decide which one is right. The ranking
//! uses a tolerant measure that forgives anti-aliasing and sub-pixel shifts,
//! so what rises to the top are missing, extra or differently coloured
//! shapes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use crate::isolate::{Outcome, Status, read_statuses};
use crate::{Result, unknown_option, write_png};

// Below this per-channel difference, two pixels count as equal: anti-aliasing
// and gamma choices alone produce small deviations along every edge.
const VISIBLE: u8 = 32;

/// Share of pixels, in percent, that may differ tolerantly before a page counts as minor.
const MINOR: f64 = 0.01;
/// Share of pixels, in percent, that may differ solidly before a page counts as major.
const MAJOR: f64 = 0.05;

pub struct Options {
    a: PathBuf,
    b: PathBuf,
    /// Where side-by-side images of differing pages go.
    out: Option<PathBuf>,
    report: Option<PathBuf>,
    /// `corpus/sources.tsv`, to group results by category.
    sources: Option<PathBuf>,
}

impl Options {
    /// Parses the arguments after `diff`.
    ///
    /// # Errors
    ///
    /// Returns an error if an option is unknown or lacks its value, or if not exactly two
    /// directories are given.
    pub fn parse(args: &[String]) -> Result<Self> {
        let mut dirs = Vec::new();
        let (mut out, mut report, mut sources) = (None, None, None);
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            let mut value = || {
                it.next()
                    .map(PathBuf::from)
                    .ok_or_else(|| format!("{arg} needs a value"))
            };
            match arg.as_str() {
                "--out" => out = Some(value()?),
                "--report" => report = Some(value()?),
                "--sources" => sources = Some(value()?),
                option if option.starts_with("--") => return Err(unknown_option(option)),
                _ => dirs.push(PathBuf::from(arg)),
            }
        }
        let [a, b] =
            <[PathBuf; 2]>::try_from(dirs).map_err(|_| "diff needs exactly two directories")?;
        Ok(Self {
            a,
            b,
            out,
            report,
            sources,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Class {
    Match,
    Minor,
    Major,
    /// The page has different pixel dimensions in the two runs.
    Size,
}

impl Class {
    const ALL: [Self; 4] = [Self::Match, Self::Minor, Self::Major, Self::Size];

    fn of(m: &Metrics) -> Self {
        if m.tolerant < MINOR {
            Self::Match
        } else if m.solid < MAJOR {
            Self::Minor
        } else {
            Self::Major
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Match => "match",
            Self::Minor => "minor",
            Self::Major => "major",
            Self::Size => "size",
        }
    }
}

struct Page {
    image: String,
    file: String,
    size: String,
    metrics: Option<Metrics>,
    class: Class,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Metrics {
    /// Mean absolute difference per channel on a 0–255 scale.
    mean: f64,
    /// Percentage of pixels where any channel differs by more than [`VISIBLE`].
    visible: f64,
    /// Percentage of pixels that no nearby pixel of the other image explains.
    tolerant: f64,
    /// Percentage of unexplained pixels whose whole 3×3 neighbourhood is unexplained too.
    ///
    /// Glyph edges rendered with different hinting or gamma leave thin
    /// seams in the tolerant mask; missing shapes, wrong colours and
    /// substituted fonts leave areas, which survive this erosion.
    solid: f64,
}

/// Compares every PNG that exists in both directories and prints a ranked report.
///
/// # Errors
///
/// Returns an error if a directory or image cannot be read or an output cannot be written.
pub fn run(o: &Options) -> Result<()> {
    let names_a = png_names(&o.a)?;
    let names_b = png_names(&o.b)?;
    let common: Vec<&String> = names_a.intersection(&names_b).collect();
    if common.is_empty() {
        return Err("no PNG present in both directories".into());
    }
    if let Some(out) = &o.out {
        fs::create_dir_all(out)?;
    }

    let mut pages = Vec::new();
    for name in common {
        let (x, y) = (read(&o.a.join(name))?, read(&o.b.join(name))?);
        let file = file_of(name).to_owned();
        if (x.width, x.height) != (y.width, y.height) {
            pages.push(Page {
                image: name.clone(),
                file,
                size: format!("{}×{} vs {}×{}", x.width, x.height, y.width, y.height),
                metrics: None,
                class: Class::Size,
            });
            if let Some(out) = &o.out {
                write_side_by_side(&out.join(name), &x, &y, None)?;
            }
            continue;
        }
        let mask = tolerant_mask(&x, &y);
        let metrics = metrics(&x, &y, &mask);
        let class = Class::of(&metrics);
        if let Some(out) = &o.out
            && class != Class::Match
        {
            write_side_by_side(&out.join(name), &x, &y, Some(&mask))?;
        }
        pages.push(Page {
            image: name.clone(),
            file,
            size: format!("{}×{}", x.width, x.height),
            metrics: Some(metrics),
            class,
        });
    }
    // Worst first, so the report reads as a to-do list for the visual check.
    pages.sort_by(|p, q| {
        q.class
            .cmp(&p.class)
            .then(score(q).0.total_cmp(&score(p).0))
            .then(score(q).1.total_cmp(&score(p).1))
            .then(p.image.cmp(&q.image))
    });

    let label_a = dir_label(&o.a);
    let label_b = dir_label(&o.b);
    let statuses_a = read_statuses(&o.a.join("status.tsv"))?;
    let statuses_b = read_statuses(&o.b.join("status.tsv"))?;
    let categories = match &o.sources {
        Some(path) => read_categories(path)?,
        None => BTreeMap::new(),
    };

    let mut s = String::new();
    if !statuses_a.is_empty() || !statuses_b.is_empty() {
        s.push_str(&robustness(
            (&label_a, &statuses_a),
            (&label_b, &statuses_b),
            &categories,
        ));
    }
    if !categories.is_empty() {
        s.push_str(&by_category(&pages, &categories, &statuses_a, &statuses_b));
    }
    s.push_str(&ranking(&pages));
    s.push_str(&one_sided(&names_a, &names_b, &label_a, &label_b));
    println!("{s}");
    if let Some(path) = &o.report {
        fs::write(path, &s)?;
    }
    Ok(())
}

fn score(p: &Page) -> (f64, f64) {
    p.metrics
        .map_or((f64::INFINITY, f64::INFINITY), |m| (m.solid, m.tolerant))
}

fn png_names(dir: &Path) -> Result<BTreeSet<String>> {
    Ok(fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .filter(|n| n.ends_with(".png"))
        .collect())
}

/// Maps `name-p12.png` to `name`, the file stem the run wrote it for.
fn file_of(image: &str) -> &str {
    let stem = image.strip_suffix(".png").unwrap_or(image);
    match stem.rsplit_once("-p") {
        Some((file, page)) if !page.is_empty() && page.bytes().all(|b| b.is_ascii_digit()) => file,
        _ => stem,
    }
}

fn dir_label(dir: &Path) -> String {
    dir.file_name().map_or_else(
        || dir.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn read_categories(path: &Path) -> Result<BTreeMap<String, String>> {
    Ok(fs::read_to_string(path)?
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut f = l.split('\t');
            Some((f.next()?.to_owned(), f.next()?.to_owned()))
        })
        .collect())
}

fn robustness(
    (label_a, a): (&str, &[Status]),
    (label_b, b): (&str, &[Status]),
    categories: &BTreeMap<String, String>,
) -> String {
    let mut s = format!("## Robustness\n\n| Outcome | {label_a} | {label_b} |\n|---|---:|---:|\n");
    for outcome in Outcome::ALL {
        let count = |v: &[Status]| v.iter().filter(|st| st.outcome == outcome).count();
        let _ = writeln!(s, "| {outcome} | {} | {} |", count(a), count(b));
    }
    let by_name: BTreeMap<&str, &Status> = b.iter().map(|st| (st.name.as_str(), st)).collect();
    let mut rows = String::new();
    for sa in a {
        let sb = by_name.get(sa.name.as_str());
        let outcome_b = sb.map(|st| st.outcome);
        if sa.outcome == Outcome::Ok && outcome_b == Some(Outcome::Ok) {
            continue;
        }
        let cell = |st: Option<&Status>| {
            st.map_or_else(
                || "–".into(),
                |st| {
                    if st.message.is_empty() {
                        st.outcome.to_string()
                    } else {
                        let msg: String = st.message.chars().take(90).collect();
                        format!("{}: {}", st.outcome, msg.replace('|', "\\|"))
                    }
                },
            )
        };
        let _ = writeln!(
            rows,
            "| {} | {} | {} | {} |",
            sa.name,
            categories.get(&sa.name).map_or("–", String::as_str),
            cell(Some(sa)),
            cell(sb.copied()),
        );
    }
    if !rows.is_empty() {
        let _ = write!(
            s,
            "\n| File | Category | {label_a} | {label_b} |\n|---|---|---|---|\n{rows}"
        );
    }
    s.push('\n');
    s
}

fn by_category(
    pages: &[Page],
    categories: &BTreeMap<String, String>,
    a: &[Status],
    b: &[Status],
) -> String {
    let mut groups: BTreeMap<&str, (BTreeSet<&str>, [usize; 4])> = BTreeMap::new();
    for p in pages {
        let category = categories
            .get(&p.file)
            .map_or("uncategorized", String::as_str);
        let entry = groups.entry(category).or_default();
        entry.0.insert(&p.file);
        let i = Class::ALL.iter().position(|c| *c == p.class).unwrap_or(0);
        entry.1[i] += 1;
    }
    let failed = |v: &[Status], category: &str| {
        v.iter()
            .filter(|st| st.outcome != Outcome::Ok)
            .filter(|st| categories.get(&st.name).is_some_and(|c| c == category))
            .count()
    };
    let mut s = String::from("## By category\n\n| Category | Files compared | Pages |");
    for c in Class::ALL {
        let _ = write!(s, " {} |", c.label());
    }
    s.push_str(" Not ok A | Not ok B |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    for (category, (files, counts)) in &groups {
        let _ = write!(
            s,
            "| {category} | {} | {} |",
            files.len(),
            counts.iter().sum::<usize>()
        );
        for n in counts {
            let _ = write!(s, " {n} |");
        }
        let _ = writeln!(s, " {} | {} |", failed(a, category), failed(b, category));
    }
    let _ = writeln!(
        s,
        "\nClasses: match = tolerant difference below {MINOR} %; minor = solid difference below {MAJOR} %; major = above; size = different page dimensions.\n"
    );
    s
}

fn ranking(pages: &[Page]) -> String {
    let mut s = String::from(
        "## Pages\n\n| Image | Class | Size | Mean abs diff | Visible | Tolerant | Solid |\n|---|---|---|---:|---:|---:|---:|\n",
    );
    for p in pages {
        let (mean, visible, tolerant, solid) = p.metrics.map_or_else(
            || ("–".into(), "–".into(), "–".into(), "–".into()),
            |m| {
                (
                    format!("{:.2}", m.mean),
                    format!("{:.2} %", m.visible),
                    format!("{:.3} %", m.tolerant),
                    format!("{:.3} %", m.solid),
                )
            },
        );
        let _ = writeln!(
            s,
            "| {} | {} | {} | {mean} | {visible} | {tolerant} | {solid} |",
            p.image,
            p.class.label(),
            p.size
        );
    }
    let _ = writeln!(
        s,
        "\nMean abs diff is per channel on a 0–255 scale. Visible: any channel differs by more than {VISIBLE}. \
         Tolerant: the pixel lies outside the colour range of the other image's 3×3 neighbourhood \
         by more than {VISIBLE}, in either direction. Solid: tolerant pixels whose 3×3 neighbourhood is \
         entirely tolerant pixels.\n"
    );
    s
}

fn one_sided(a: &BTreeSet<String>, b: &BTreeSet<String>, label_a: &str, label_b: &str) -> String {
    let only_a: Vec<_> = a.difference(b).collect();
    let only_b: Vec<_> = b.difference(a).collect();
    if only_a.is_empty() && only_b.is_empty() {
        return String::new();
    }
    let mut s = String::from("## Pages rendered by one backend only\n\n");
    for (label, names) in [(label_a, only_a), (label_b, only_b)] {
        if !names.is_empty() {
            let list: Vec<&str> = names.iter().map(|n| n.as_str()).collect();
            let _ = writeln!(s, "- only {label}: {}", list.join(", "));
        }
    }
    s.push('\n');
    s
}

struct Rgba {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Rgba {
    fn px(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }
}

fn metrics(a: &Rgba, b: &Rgba, mask: &[bool]) -> Metrics {
    let (mean, visible) = difference(&a.data, &b.data);
    let pixels = mask.len().max(1) as f64;
    let tolerant = mask.iter().filter(|m| **m).count() as f64 * 100.0 / pixels;
    let solid = solid_count(mask, a.width, a.height) as f64 * 100.0 / pixels;
    Metrics {
        mean,
        visible,
        tolerant,
        solid,
    }
}

/// Counts set pixels whose 3×3 neighbourhood lies inside the image and is entirely set.
fn solid_count(mask: &[bool], width: u32, height: u32) -> usize {
    let (w, h) = (width as usize, height as usize);
    let mut n = 0;
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            if (y - 1..=y + 1).all(|ny| mask[ny * w + x - 1..=ny * w + x + 1].iter().all(|m| *m)) {
                n += 1;
            }
        }
    }
    n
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

/// Marks pixels that differ beyond anti-aliasing, in either direction.
///
/// A pixel is explained when each of its colour channels lies within the
/// range spanned by the other image's 3×3 neighbourhood, widened by
/// [`VISIBLE`]. An edge shifted by a pixel or blended differently stays
/// inside that range; a missing glyph or a wrong fill colour does not.
fn tolerant_mask(a: &Rgba, b: &Rgba) -> Vec<bool> {
    let (w, h) = (a.width, a.height);
    let mut mask = vec![false; w as usize * h as usize];
    for y in 0..h {
        for x in 0..w {
            mask[y as usize * w as usize + x as usize] =
                !explained(a.px(x, y), b, x, y) || !explained(b.px(x, y), a, x, y);
        }
    }
    mask
}

fn explained(px: [u8; 4], other: &Rgba, x: u32, y: u32) -> bool {
    let mut lo = [255u8; 3];
    let mut hi = [0u8; 3];
    for ny in y.saturating_sub(1)..=(y + 1).min(other.height - 1) {
        for nx in x.saturating_sub(1)..=(x + 1).min(other.width - 1) {
            let q = other.px(nx, ny);
            for c in 0..3 {
                lo[c] = lo[c].min(q[c]);
                hi[c] = hi[c].max(q[c]);
            }
        }
    }
    (0..3).all(|c| px[c] >= lo[c].saturating_sub(VISIBLE) && px[c] <= hi[c].saturating_add(VISIBLE))
}

/// Writes `a | b | mask` next to each other; the mask shows `a` faded with unexplained pixels in red.
fn write_side_by_side(path: &Path, a: &Rgba, b: &Rgba, mask: Option<&[bool]>) -> Result<()> {
    const GAP: u32 = 8;
    let panels = if mask.is_some() { 3 } else { 2 };
    let width = a.width + b.width + if mask.is_some() { a.width } else { 0 } + GAP * (panels - 1);
    let height = a.height.max(b.height);
    let mut rgb = vec![128u8; width as usize * height as usize * 3];
    let mut put = |x: u32, y: u32, c: [u8; 3]| {
        let i = (y as usize * width as usize + x as usize) * 3;
        rgb[i..i + 3].copy_from_slice(&c);
    };
    for (offset, img) in [(0, a), (a.width + GAP, b)] {
        for y in 0..img.height {
            for x in 0..img.width {
                let p = img.px(x, y);
                put(offset + x, y, [p[0], p[1], p[2]]);
            }
        }
    }
    if let Some(mask) = mask {
        let offset = a.width + b.width + 2 * GAP;
        for y in 0..a.height {
            for x in 0..a.width {
                let c = if mask[y as usize * a.width as usize + x as usize] {
                    [255, 0, 0]
                } else {
                    let p = a.px(x, y);
                    let luma = (u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2])) / 10;
                    let faded = (255 - (255 - luma) / 4) as u8;
                    [faded; 3]
                };
                put(offset + x, y, c);
            }
        }
    }
    write_png(path, width, height, png::ColorType::Rgb, &rgb)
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

    fn image(width: u32, height: u32, gray: impl Fn(u32, u32) -> u8) -> Rgba {
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let g = gray(x, y);
                data.extend([g, g, g, 255]);
            }
        }
        Rgba {
            width,
            height,
            data,
        }
    }

    fn tolerant(a: &Rgba, b: &Rgba) -> usize {
        tolerant_mask(a, b).iter().filter(|m| **m).count()
    }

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

    #[test]
    fn edge_shifted_by_one_pixel_is_tolerated() {
        let a = image(8, 8, |x, _| if x < 4 { 0 } else { 255 });
        let b = image(8, 8, |x, _| if x < 5 { 0 } else { 255 });
        assert!(difference(&a.data, &b.data).1 > 0.0);
        assert_eq!(tolerant(&a, &b), 0);
    }

    #[test]
    fn anti_aliased_edge_is_tolerated() {
        let a = image(8, 8, |x, _| if x < 4 { 0 } else { 255 });
        let b = image(8, 8, |x, _| match x {
            0..4 => 0,
            4 => 128,
            _ => 255,
        });
        assert_eq!(tolerant(&a, &b), 0);
    }

    #[test]
    fn missing_shape_is_not_tolerated() {
        let a = image(8, 8, |x, y| {
            if (2..5).contains(&x) && (2..5).contains(&y) {
                0
            } else {
                255
            }
        });
        let b = image(8, 8, |_, _| 255);
        // The 3×3 block's centre pixel has no dark neighbour in `b` at all,
        // and neither do the eight around it.
        assert_eq!(tolerant(&a, &b), 9);
        assert_eq!(solid_count(&tolerant_mask(&a, &b), 8, 8), 1);
    }

    #[test]
    fn thin_seams_are_not_solid() {
        let a = image(8, 8, |x, _| if x == 3 { 0 } else { 255 });
        let b = image(8, 8, |_, _| 255);
        let mask = tolerant_mask(&a, &b);
        assert!(mask.iter().any(|m| *m));
        assert_eq!(solid_count(&mask, 8, 8), 0);
    }

    #[test]
    fn page_suffix_is_stripped() {
        assert_eq!(file_of("pdfjs-knockout-p1.png"), "pdfjs-knockout");
        assert_eq!(file_of("budget-app-p1234.png"), "budget-app");
        assert_eq!(file_of("no-page.png"), "no-page");
    }

    #[test]
    fn classes_follow_thresholds() {
        let m = |tolerant, solid| Metrics {
            mean: 0.0,
            visible: 0.0,
            tolerant,
            solid,
        };
        assert_eq!(Class::of(&m(0.0, 0.0)), Class::Match);
        assert_eq!(Class::of(&m(2.0, 0.01)), Class::Minor);
        assert_eq!(Class::of(&m(3.0, 1.0)), Class::Major);
    }
}
