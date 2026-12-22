//! Runs the program the way a user does.

use std::path::Path;
use std::process::Command;

#[test]
fn a_missing_backend_is_not_a_crash_of_every_file() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("missing-backend");
    std::fs::create_dir_all(&folder).unwrap();
    let pdf = folder.join("any.pdf");
    std::fs::write(&pdf, "%PDF-1.7\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_render-spike"))
        .args(["run", "--isolate", "--backend", "pdfium", "--pdfium"])
        .arg(folder.join("no-such-folder"))
        .arg("--out")
        .arg(&folder)
        .arg(&pdf)
        .output()
        .unwrap();
    let (stdout, stderr) = (
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(!output.status.success(), "{stdout}{stderr}");
    assert!(stderr.contains("cannot load the backend"), "{stderr}");
    assert!(!stdout.contains("crash"), "{stdout}");
}
