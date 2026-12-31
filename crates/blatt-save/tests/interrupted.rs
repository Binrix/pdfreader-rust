//! Kills a process again and again while it saves, and looks at what is left.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use std::{env, fs, thread};

/// Names the file for the process that is going to be killed.
const FILE: &str = "BLATT_SAVE_TEST_FILE";
const ROUNDS: u64 = 40;

/// Returns one of two contents. They differ in length and in every byte.
fn contents(number: usize) -> Vec<u8> {
    match number {
        0 => vec![b'a'; 3_000_000],
        _ => vec![b'b'; 5_000_000],
    }
}

/// Saves until the process is killed. This is no test but a part of the one below.
#[test]
#[ignore = "runs until it is killed"]
fn saves_until_killed() {
    let Some(path) = env::var_os(FILE).map(PathBuf::from) else {
        return;
    };
    for number in (0..2).cycle() {
        blatt_save::save(&path, &contents(number), None).unwrap();
        println!("saved");
    }
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned());
    names.collect()
}

#[test]
fn a_killed_process_leaves_a_whole_file() {
    let folder = env::temp_dir().join(format!("blatt-save-killed-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("a.pdf");
    let mut hits = 0;
    for round in 0..ROUNDS {
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", "saves_until_killed", "--ignored", "--nocapture"])
            .env(FILE, &path)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // Not before the first file is there.
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut lines = output.lines().map_while(Result::ok);
        assert!(lines.any(|line| line.contains("saved")), "nothing saved");
        // 7 and 23 have no common factor, so this is another moment each time.
        thread::sleep(Duration::from_millis(round * 7 % 23));
        child.kill().unwrap();
        child.wait().unwrap();

        let left = fs::read(&path).unwrap();
        assert!(left == contents(0) || left == contents(1), "round {round}");
        for name in names(&folder).iter().filter(|name| *name != "a.pdf") {
            hits += 1;
            fs::remove_file(folder.join(name)).unwrap();
        }
    }
    fs::remove_dir_all(&folder).unwrap();
    assert!(hits > 0, "no process was killed in the middle of a save");
    println!("{hits} of {ROUNDS} were killed in the middle of a save");
}
