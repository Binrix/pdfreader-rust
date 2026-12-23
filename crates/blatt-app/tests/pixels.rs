//! Runs Blatt in a real window and compares every frame it draws.
//!
//! Needs a desktop with OpenGL and takes about 40 seconds, so it only runs on request:
//!
//! ```text
//! cargo test --release -p blatt-app --features pixel-check --test pixels -- --ignored
//! ```

use std::path::Path;
use std::process::Command;

/// Pages of changing size full of bars, so that every misplaced tile shows, with
/// some text to search for. A few lines overlap, and some reach past the page.
fn striped_pdf(pages: usize) -> String {
    let kids: String = (0..pages).map(|i| format!("{} 0 R ", 3 + 2 * i)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{kids}] /Count {pages} /Resources << /Font << /F {} 0 R >> >> >>",
            3 + 2 * pages
        ),
    ];
    for page in 0..pages {
        let (width, height) = [(595, 842), (842, 595), (420, 595)][page % 3];
        let rotate = if page % 4 == 3 { 90 } else { 0 };
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Rotate {rotate} \
             /Contents {} 0 R >>",
            4 + 2 * page
        ));
        let bars: String = (0..height / 9)
            .map(|i| {
                let shade = (i * 7 + page) % 10;
                let start = 20 + (i * 13) % 60;
                format!(
                    "0.{shade} 0.2 0.{} rg {start} {} 300 5 re f\n",
                    9 - shade,
                    i * 9
                )
            })
            .collect();
        let lines: String = (1..12)
            .map(|i| {
                format!(
                    "1 0 0 1 90 {} Tm (Here the {i}th line meets the bars) Tj\n",
                    i * 45
                )
            })
            .collect();
        let odd_lines: String = [(90, 408), (90, 401), (width - 60, 300), (-30, 200)]
            .map(|(x, y)| format!("1 0 0 1 {x} {y} Tm (These letters are elsewhere) Tj\n"))
            .concat();
        let content = format!("{bars}BT 0 g /F 14 Tf\n{lines}{odd_lines}ET");
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    let mut out = String::from("%PDF-1.7\n");
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
    }
    let (xref, size) = (out.len(), objects.len() + 1);
    out.push_str(&format!("xref\n0 {size}\n0000000000 65535 f \n"));
    for o in offsets {
        out.push_str(&format!("{o:010} 00000 n \n"));
    }
    out + &format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n")
}

/// Runs the check with settings that start at a zoom of `percent`.
fn check(folder: &Path, pdf: &Path, percent: u32) {
    // Where the settings are on Windows, macOS and Linux.
    for place in ["Blatt", "Library/Application Support/Blatt", "blatt"] {
        let place = folder.join(place);
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(place.join("settings.txt"), format!("zoom = {percent}\n")).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_blatt"))
        .arg("--check-pixels")
        .arg(pdf)
        // The settings of the user stay as they are.
        .env("APPDATA", folder)
        .env("HOME", folder)
        .env("XDG_CONFIG_HOME", folder)
        .output()
        .expect("Blatt should start");
    let report = String::from_utf8_lossy(&output.stdout);
    println!("start at {percent} %: {report}");
    assert!(output.status.success(), "start at {percent} %: {report}");
    // Both ways to draw them have to be seen, or half of the test is missing.
    let highlights = report.lines().find(|l| l.starts_with("HIGHLIGHTS"));
    let numbers = highlights.unwrap_or_default().split(' ');
    let counts: Vec<u32> = numbers.filter_map(|word| word.parse().ok()).collect();
    assert!(
        matches!(counts[..], [strips, elements] if strips > 50 && elements > 50),
        "start at {percent} %: {report}"
    );
}

#[test]
#[ignore = "opens a window and needs OpenGL"]
fn every_frame_shows_what_the_viewer_core_asked_for() {
    let folder = std::env::temp_dir().join(format!("blatt-pixel-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let pdf = folder.join("stripes.pdf");
    std::fs::write(&pdf, striped_pdf(60)).unwrap();
    // Starting large, some stand-ins end within the last row of pixels of a page.
    for percent in [100, 220] {
        check(&folder, &pdf, percent);
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
