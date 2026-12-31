//! Changes random bytes of the files, and then everything as usual.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use blatt_pdf::{Annotation, Changes, Highlight, Original, Rect};
use blatt_testkit::damage::Damage;

use crate::{Result, in_parallel, name};

/// Files to name that have taken the longest.
const SLOWEST: usize = 5;

pub fn run(files: &[PathBuf], rounds: u64) -> Result<()> {
    let results = in_parallel(files, |path| -> std::io::Result<_> {
        let data = fs::read(path)?;
        let mut counts: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        let mut slowest = (Duration::ZERO, 0);
        for seed in 0..rounds {
            let damaged = Damage::new(seed).apply(&data);
            let start = Instant::now();
            for outcome in write_all(damaged.into()) {
                counts.entry(outcome).or_insert((0, seed)).0 += 1;
            }
            slowest = slowest.max((start.elapsed(), seed));
        }
        Ok((name(path), counts, slowest))
    });
    let mut sums: BTreeMap<String, (u64, String)> = BTreeMap::new();
    let mut times = Vec::new();
    for result in results {
        let (name, counts, (time, seed)) = result?;
        for (outcome, (count, seed)) in counts {
            let example = || (0, format!("{name} with seed {seed}"));
            sums.entry(outcome).or_insert_with(example).0 += count;
        }
        times.push((time, name, seed));
    }
    println!(
        "{} files, {rounds} rounds each, nothing has crashed",
        files.len()
    );
    for (outcome, (count, example)) in sums {
        println!("- {outcome}: {count}, such as {example}");
    }
    times.sort_unstable();
    println!("The slowest files:");
    for (time, name, seed) in times.iter().rev().take(SLOWEST) {
        println!(
            "- {name} with seed {seed}: {:.0} ms",
            time.as_secs_f64() * 1e3
        );
    }
    Ok(())
}

/// Writes a file in all ways and tells what has come out of each.
fn write_all(data: Arc<[u8]>) -> Vec<String> {
    let original = match Original::open(data) {
        Ok(original) => original,
        Err(e) => return vec![format!("open: {e:?}")],
    };
    let mut changes = Changes::none(original.page_count());
    if changes.pages.is_empty() {
        return vec!["open: no pages".into()];
    }
    changes.pages.reverse();
    changes.pages[0].quarter_turns = 1;
    changes.pages[0].annotations = vec![Annotation::Highlight(Highlight {
        areas: vec![Rect {
            x0: 100.0,
            y0: 100.0,
            x1: 300.0,
            y1: 112.0,
        }],
        color: [255, 230, 51],
    })];
    let appended = original.append(&changes);
    let checked = appended.and_then(|file| original.check(&changes, &file));
    let rewritten = original.rewrite(&changes).map(|_| ());
    // Without a page, everything that could tell about it is looked at.
    let deleted = changes.pages.pop().filter(|_| !changes.pages.is_empty());
    let deleted = deleted.map(|_| original.rewrite(&changes).map(|_| ()));
    let show = |what: &str, result: std::result::Result<(), blatt_pdf::EditError>| match result {
        Ok(()) => format!("{what}: ok"),
        Err(blatt_pdf::EditError::WrongPageCount { .. }) => format!("{what}: WrongPageCount"),
        Err(e) => format!("{what}: {e:?}"),
    };
    let mut shown = vec![show("append", checked), show("rewrite", rewritten)];
    shown.extend(deleted.map(|result| show("delete", result)));
    shown
}
