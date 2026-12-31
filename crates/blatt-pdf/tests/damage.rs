//! Writes files that are damaged at random. Whatever comes in, nothing may crash or hang.

use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use blatt_pdf::{Annotation, Changes, EditError, Highlight, Original, PdfFile, Rect};
use blatt_testkit::damage::Damage;
use blatt_testkit::{locked, pdf};

/// Damaged versions of each file. The corpus tool tries many more, on real files.
const ROUNDS: u64 = 4000;
/// More than any of these small files can take, even on a slow computer.
const LIMIT: Duration = Duration::from_secs(60);

fn open(file: impl Into<Arc<[u8]>>) -> Result<Original, EditError> {
    Original::open(&PdfFile::new(file))
}

/// Files of each form: with a table, with packed objects, with both ways of appending, and encrypted.
fn files() -> Vec<Arc<[u8]>> {
    let pages = |count: usize| {
        let page = |i| {
            format!(
                "/MediaBox [0 0 100 {}] /Annots [<< /Contents (x) >>]",
                100 + i
            )
        };
        pdf::document((0..count).map(|i| (page(i), "BT /F 12 Tf (Text) Tj ET")))
    };
    let table = pages(4);
    let original = open(Arc::clone(&table)).unwrap();
    let packed = original.rewrite(&Changes::none(4)).unwrap();
    let on_table = original.append(&changes(4)).unwrap();
    let original = open(Arc::clone(&packed)).unwrap();
    let on_packed = original.append(&changes(4)).unwrap();
    let image = pdf::a4_with_image("", pdf::FULL_PAGE, (8, 8), "/I Do");
    // Rewritten, all of it would be in a single stream, of which any damage leaves nothing.
    let locked = locked::OPEN[0].1.into();
    vec![table, packed, on_table, on_packed, image, locked]
}

/// Changes that need everything there is: a new tree, a turn and new objects.
fn changes(page_count: usize) -> Changes {
    let mut changes = Changes::none(page_count);
    changes.pages.reverse();
    changes.pages[0].quarter_turns = 1;
    changes.pages[0].annotations = vec![Annotation::Highlight(Highlight {
        areas: vec![Rect {
            x0: 10.0,
            y0: 10.0,
            x1: 50.0,
            y1: 20.0,
        }],
        color: [255, 230, 51],
    })];
    changes
}

/// Writes a file in both ways and returns how many of them have worked.
fn write(data: Vec<u8>) -> usize {
    let Ok(original) = open(data) else {
        return 0;
    };
    // hayro opens some files in which it finds no pages.
    if original.page_count() == 0 {
        let nothing = original.rewrite(&Changes::none(0));
        assert!(matches!(nothing, Err(EditError::InvalidChanges(_))));
        return 0;
    }
    let changes = changes(original.page_count());
    let appended = original.append(&changes);
    let is_good = appended.is_ok_and(|file| original.check(&changes, &file).is_ok());
    let rewritten = original.rewrite(&changes);
    if let Ok(file) = &rewritten {
        let again = open(Arc::clone(file)).expect("it is whole again");
        assert_eq!(again.page_count(), changes.pages.len());
        again
            .append(&changes)
            .expect("its cross-references are, too");
    }
    usize::from(is_good) + usize::from(rewritten.is_ok())
}

#[test]
fn damaged_files_neither_crash_nor_hang() {
    let tests: Vec<_> = files()
        .into_iter()
        .enumerate()
        .map(|(i, file)| {
            thread::spawn(move || {
                let (next, seeds) = mpsc::channel();
                let (done, results) = mpsc::channel();
                let writer = thread::spawn(move || {
                    for seed in seeds {
                        done.send(write(Damage::new(seed).apply(&file))).unwrap();
                    }
                });
                let mut written = 0;
                for seed in 0..ROUNDS {
                    next.send(seed).unwrap();
                    match results.recv_timeout(LIMIT) {
                        Ok(count) => written += count,
                        Err(e) => panic!("file {i} with seed {seed}: {e}"),
                    }
                }
                drop(next);
                writer.join().unwrap();
                written
            })
        })
        .collect();
    for test in tests {
        let written = test.join().unwrap();
        // Otherwise the damage is so bad that this tests nothing.
        assert!(written > ROUNDS as usize / 4, "only {written} were written");
    }
}
