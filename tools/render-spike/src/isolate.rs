//! Robustness bookkeeping: every file can render in its own child process,
//! so a crash or a hang in one backend is counted instead of ending the run.

use std::fmt::{self, Write as _};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::{
    BackendUnavailable, DynRenderer, Options, Result, Row, file_name, finish, measure_guarded,
};

/// How rendering one file ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    /// The first page and all requested later pages rendered.
    Ok,
    /// The first page rendered, some later page failed.
    Partial,
    /// The backend returned an error for the document or its first page.
    Error,
    /// Rust code panicked, in the backend or its worker thread.
    Panic,
    /// The process died, for example from an access violation in PDFium.
    Crash,
    /// The file did not finish within the timeout.
    Hang,
}

impl Outcome {
    pub const ALL: [Self; 6] = [
        Self::Ok,
        Self::Partial,
        Self::Error,
        Self::Panic,
        Self::Crash,
        Self::Hang,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Partial => "partial",
            Self::Error => "error",
            Self::Panic => "panic",
            Self::Crash => "crash",
            Self::Hang => "hang",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|o| o.label() == s)
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Result of rendering one file.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub name: String,
    pub outcome: Outcome,
    pub pages: u32,
    pub message: String,
}

impl Status {
    pub fn new(name: &str, outcome: Outcome, pages: u32, message: String) -> Self {
        Self {
            name: name.to_owned(),
            outcome,
            pages,
            message: one_line(&message),
        }
    }

    pub fn from_row(row: &Row) -> Self {
        let message = row
            .page_errors
            .iter()
            .map(|(page, msg)| format!("page {page}: {msg}"))
            .collect::<Vec<_>>()
            .join("; ");
        let outcome = if row.page_errors.is_empty() {
            Outcome::Ok
        } else {
            Outcome::Partial
        };
        Self::new(&row.name, outcome, row.pages, message)
    }

    fn to_line(&self) -> String {
        format!(
            "{}\t{}\t{}\t{}",
            self.name, self.outcome, self.pages, self.message
        )
    }

    fn from_line(line: &str) -> Option<Self> {
        let mut f = line.splitn(4, '\t');
        Some(Self {
            name: f.next()?.to_owned(),
            outcome: Outcome::parse(f.next()?)?,
            pages: f.next()?.parse().ok()?,
            message: f.next().unwrap_or("").to_owned(),
        })
    }
}

/// Tabs and line breaks would break the line-based formats between processes and in status.tsv.
fn one_line(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

/// Writes one status per line, as `diff` reads them back.
///
/// # Errors
///
/// Returns an error if the file cannot be written.
pub fn write_statuses(path: &Path, statuses: &[Status]) -> Result<()> {
    let mut s = String::from("# name\toutcome\tpages\tmessage\n");
    for status in statuses {
        s.push_str(&status.to_line());
        s.push('\n');
    }
    fs::write(path, s)?;
    Ok(())
}

/// Reads a file written by [`write_statuses`]; a missing file yields no statuses.
///
/// # Errors
///
/// Returns an error if the file exists but cannot be read.
pub fn read_statuses(path: &Path) -> Result<Vec<Status>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    Ok(fs::read_to_string(path)?
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(Status::from_line)
        .collect())
}

/// Summarizes outcomes and lists every file that did not render cleanly.
pub fn render_statuses(statuses: &[Status]) -> String {
    let mut s = String::from("| Outcome | Files |\n|---|---:|\n");
    for outcome in Outcome::ALL {
        let n = statuses.iter().filter(|st| st.outcome == outcome).count();
        let _ = writeln!(s, "| {outcome} | {n} |");
    }
    let failed: Vec<_> = statuses
        .iter()
        .filter(|st| st.outcome != Outcome::Ok)
        .collect();
    if !failed.is_empty() {
        s.push_str("\n| File | Outcome | Message |\n|---|---|---|\n");
        for st in failed {
            let _ = writeln!(
                s,
                "| {} | {} | {} |",
                st.name,
                st.outcome,
                st.message.replace('|', "\\|")
            );
        }
    }
    s
}

const ROW_PREFIX: &str = "ROW\t";
const STATUS_PREFIX: &str = "STATUS\t";

/// Renders one file in the child process and reports to the parent on stdout.
pub fn child_main(r: &dyn DynRenderer, path: &Path, o: &Options) {
    let (row, status) = measure_guarded(r, path, o);
    if let Some(row) = row {
        println!("{ROW_PREFIX}{}", encode_row(&row));
    }
    println!("{STATUS_PREFIX}{}", status.to_line());
}

/// Renders each file in a child process with a timeout.
///
/// # Errors
///
/// Returns an error if a child cannot be started or cannot load the backend, or if the
/// results cannot be written.
pub fn run_isolated(files: &[PathBuf], o: &Options) -> Result<()> {
    let exe = std::env::current_exe()?;
    println!(
        "one process per file, timeout {} s, scale {}, tiles {}\n",
        o.timeout.as_secs_f64(),
        o.scale,
        o.tile
    );
    let mut rows = Vec::new();
    let mut statuses = Vec::new();
    for path in files {
        let started = Instant::now();
        let (row, status) = run_child(&exe, path, o)?;
        println!(
            "{:<45} {:<8} {:>7.0} ms  {}",
            status.name,
            status.outcome,
            started.elapsed().as_secs_f64() * 1000.0,
            status.message.chars().take(100).collect::<String>()
        );
        rows.extend(row);
        statuses.push(status);
    }
    println!();
    finish(&rows, &statuses, o)
}

fn run_child(exe: &Path, path: &Path, o: &Options) -> Result<(Option<Row>, Status)> {
    let name = file_name(path);
    let mut child = Command::new(exe)
        .args(o.child_args())
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Both pipes are drained on their own threads; a child that fills one
    // pipe while we wait would otherwise block forever and look like a hang.
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());

    // Too far away to be a time means never.
    let deadline = Instant::now().checked_add(o.timeout);
    let exit = loop {
        if let Some(exit) = child.try_wait()? {
            break Some(exit);
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();

    let Some(exit) = exit else {
        let status = Status::new(
            &name,
            Outcome::Hang,
            0,
            format!("no result after {} s", o.timeout.as_secs_f64()),
        );
        return Ok((None, status));
    };
    if exit.code() == Some(BackendUnavailable::EXIT_CODE.into()) {
        return Err(stderr.trim().into());
    }

    let row = stdout
        .lines()
        .find_map(|l| l.strip_prefix(ROW_PREFIX))
        .and_then(decode_row);
    let reported = stdout
        .lines()
        .find_map(|l| l.strip_prefix(STATUS_PREFIX))
        .and_then(Status::from_line);
    let status = match reported {
        Some(status) => status,
        None => died(&name, exit, &stderr),
    };
    Ok((row, status))
}

fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    })
}

/// Classifies a child that exited without reporting a status.
fn died(name: &str, exit: ExitStatus, stderr: &str) -> Status {
    let last_line = stderr.lines().rev().find(|l| !l.trim().is_empty());
    if stderr.contains("panicked at") {
        let msg = last_line.unwrap_or("panic").to_owned();
        return Status::new(name, Outcome::Panic, 0, msg);
    }
    // On Windows an access violation ends the process with 0xC0000005; the
    // hex form makes such NTSTATUS codes recognizable in the report.
    let code = exit.code().map_or_else(
        || "killed by signal".into(),
        |c| format!("exit code {:#x}", c as u32),
    );
    let msg = match last_line {
        Some(line) => format!("{code}: {line}"),
        None => code,
    };
    Status::new(name, Outcome::Crash, 0, msg)
}

fn encode_row(r: &Row) -> String {
    let opt = |v: Option<f64>| v.map_or_else(|| "-".into(), |v| v.to_string());
    let errors = r
        .page_errors
        .iter()
        .map(|(page, msg)| format!("{page}={}", one_line(msg).replace(';', ",")))
        .collect::<Vec<_>>()
        .join(";");
    [
        one_line(&r.name),
        r.kb.to_string(),
        r.pages.to_string(),
        opt(r.blatt_open),
        r.open.to_string(),
        r.first_page.to_string(),
        r.tiles.to_string(),
        r.tile_avg.to_string(),
        r.tile_max.to_string(),
        opt(r.next_pages_avg),
        r.slowest_page
            .map_or_else(|| "-".into(), |(p, t)| format!("{p}={t}")),
        opt(r.deep_tile),
        errors,
    ]
    .join("\t")
}

fn decode_row(line: &str) -> Option<Row> {
    let f: Vec<&str> = line.split('\t').collect();
    if f.len() != 13 {
        return None;
    }
    let opt = |s: &str| -> Option<Option<f64>> {
        if s == "-" {
            Some(None)
        } else {
            s.parse().ok().map(Some)
        }
    };
    let pair = |s: &str| -> Option<(u32, String)> {
        let (p, rest) = s.split_once('=')?;
        Some((p.parse().ok()?, rest.to_owned()))
    };
    Some(Row {
        name: f[0].to_owned(),
        kb: f[1].parse().ok()?,
        pages: f[2].parse().ok()?,
        blatt_open: opt(f[3])?,
        open: f[4].parse().ok()?,
        first_page: f[5].parse().ok()?,
        tiles: f[6].parse().ok()?,
        tile_avg: f[7].parse().ok()?,
        tile_max: f[8].parse().ok()?,
        next_pages_avg: opt(f[9])?,
        slowest_page: if f[10] == "-" {
            None
        } else {
            let (p, t) = pair(f[10])?;
            Some((p, t.parse().ok()?))
        },
        deep_tile: opt(f[11])?,
        page_errors: if f[12].is_empty() {
            Vec::new()
        } else {
            f[12].split(';').map(pair).collect::<Option<_>>()?
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> Row {
        Row {
            name: "broken file".into(),
            kb: 12,
            pages: 7,
            blatt_open: None,
            open: 1.25,
            first_page: 20.5,
            tiles: 4,
            tile_avg: 4.75,
            tile_max: 9.0,
            next_pages_avg: Some(3.5),
            slowest_page: Some((3, 4.0)),
            deep_tile: None,
            page_errors: vec![(2, "bad xref; stream".into()), (4, "gone".into())],
        }
    }

    #[test]
    fn rows_survive_the_process_boundary() {
        let mut expected = row();
        // The separator between page errors cannot appear inside a message.
        expected.page_errors[0].1 = "bad xref, stream".into();
        assert_eq!(decode_row(&encode_row(&row())), Some(expected));
    }

    #[test]
    fn statuses_survive_the_process_boundary() {
        let status = Status::from_row(&row());
        assert_eq!(status.outcome, Outcome::Partial);
        assert_eq!(Status::from_line(&status.to_line()), Some(status));
    }

    #[test]
    fn messages_stay_on_one_line() {
        let status = Status::new("a", Outcome::Error, 0, "line\none\ttab".into());
        assert_eq!(status.message, "line one tab");
    }
}
