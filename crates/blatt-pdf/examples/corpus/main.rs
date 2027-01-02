//! Changes every PDF file of a folder, such as the test corpus, and checks the results.
//!
//! ```text
//! cargo run --release -p blatt-pdf --example corpus -- check [--break] [--out FOLDER] CORPUS
//! cargo run --release -p blatt-pdf --example corpus -- delete [--break] [--out FOLDER] CORPUS
//! cargo run --release -p blatt-pdf --example corpus -- marks [--break] [--out FOLDER] CORPUS
//! cargo run --release -p blatt-pdf --example corpus -- notes [--break] [--out FOLDER] CORPUS
//! cargo run --release -p blatt-pdf --example corpus -- forms [--break] [--out FOLDER] CORPUS
//! cargo run --release -p blatt-pdf --example corpus -- time CORPUS
//! cargo run --release -p blatt-pdf --example corpus -- damage [--rounds N] CORPUS
//! ```
//!
//! - `check` compares the pages of the changed files with those of the originals, pixel by pixel.
//!   With `--break` the changes are wrong on purpose, and the comparison has to find that. With
//!   `--out` it keeps the files, for `tools/check-with-windows.ps1`.
//! - `delete` leaves out pages and looks for what is left of them anywhere in the new file. With
//!   `--break` it leaves out other ones than it looks for.
//! - `marks` marks text in all ways, saves the file, opens it again, and then gives the marking
//!   another color and deletes it, each time in the same way. Only the marked area may change, and
//!   nothing may be left at the end. With `--break` the markings are in the wrong place.
//! - `notes` does the same with a note, which is also moved and gets another text. Nothing may be left
//!   of the old one. It also tells which kinds of annotations have no picture of their own.
//! - `forms` fills in all fields, saves the file, opens it again, changes them and empties them. In
//!   the fields has to be what the window shows while somebody writes, and nothing else may be
//!   different. With `--break` one of them gets something else.
//! - `time` measures both ways of writing, one file after the other.
//! - `damage` changes random bytes before opening the files. Nothing may crash or hang.

mod check;
mod damage;
mod delete;
mod forms;
mod marks;
mod notes;
mod time;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, io, thread};

use blatt_pdf::{Original, PdfFile};
use blatt_testkit::locked;

/// The passwords of the files in the corpus, and of those for the tests in `blatt-testkit`, that do
/// not open without one.
const PASSWORDS: [&str; 2] = ["view", locked::USER];

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    // hayro panics on some files, which is caught and not worth a message each.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let is_our_own = |file: &str| !file.contains("hayro-") && !file.contains("vello");
        if info
            .location()
            .is_none_or(|location| is_our_own(location.file()))
        {
            hook(info);
        }
    }));
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let is_broken = take_flag(&mut args, "--break");
    let out = take_value(&mut args, "--out")?.map(PathBuf::from);
    let rounds = take_value(&mut args, "--rounds")?.map_or(Ok(20), |n| n.parse())?;
    let [mode, folder] = &args[..] else {
        return Err(
            "usage: corpus check|delete|marks|notes|forms|time|damage [options] FOLDER".into(),
        );
    };
    let files = files_in(Path::new(folder))?;
    match mode.as_str() {
        "check" => check::run(&files, is_broken, out.as_deref()),
        "delete" => delete::run(&files, is_broken, out.as_deref()),
        "marks" => marks::run(&files, is_broken, out.as_deref()),
        "notes" => notes::run(&files, is_broken, out.as_deref()),
        "forms" => forms::run(&files, is_broken, out.as_deref()),
        "time" => time::run(&files),
        "damage" => damage::run(&files, rounds),
        _ => Err(format!("unknown mode {mode}").into()),
    }
}

fn take_flag(args: &mut Vec<String>, name: &str) -> bool {
    let place = args.iter().position(|arg| arg == name);
    place.map(|i| args.remove(i)).is_some()
}

fn take_value(args: &mut Vec<String>, name: &str) -> Result<Option<String>> {
    let Some(i) = args.iter().position(|arg| arg == name) else {
        return Ok(None);
    };
    if i + 1 == args.len() {
        return Err(format!("{name} needs a value").into());
    }
    args.remove(i);
    Ok(Some(args.remove(i)))
}

fn files_in(folder: &Path) -> Result<Vec<PathBuf>> {
    let entries = fs::read_dir(folder)?.collect::<std::result::Result<Vec<_>, _>>()?;
    let paths = entries.into_iter().map(|entry| entry.path());
    let mut files: Vec<_> = paths
        .filter(|path| path.extension().is_some_and(|extension| extension == "pdf"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err("no PDF files there, see corpus/README.md".into());
    }
    Ok(files)
}

/// Reads a file, together with its password if that is one of [`PASSWORDS`].
fn read(path: &Path) -> io::Result<PdfFile> {
    let file = PdfFile::new(fs::read(path)?);
    // hayro does not always say that it is the password that is missing.
    if Original::open(&file).is_ok() {
        return Ok(file);
    }
    let files = PASSWORDS.map(|password| file.with_password(password));
    let mut files = files.into_iter();
    let unlocked = files.find(|file| Original::open(file).is_ok());
    Ok(unlocked.unwrap_or(file))
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Runs `work` for all `items` on several threads and returns the results in their order.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = thread::available_parallelism()
        .map_or(4, |n| n.get() / 2)
        .max(1);
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let i = next.fetch_add(1, Ordering::Relaxed)
                    && let Some(item) = items.get(i)
                {
                    let result = work(item);
                    results.lock().unwrap().push((i, result));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, result)| result).collect()
}
