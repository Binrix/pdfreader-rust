//! Lists the licenses of everything that is part of Blatt, one file per system.
//!
//! ```text
//! cargo run -p licenses   write the lists again, after every change of a dependency
//! ```
//!
//! Only what ends up in the program counts: no build scripts, no procedural macros, nothing
//! that only tests or tools need. `blatt-app` shows the list of its system in the window.
//!
//! What cargo cannot know is in the tables below: files with a license of their own inside a
//! package, and texts that a package leaves out.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// A list, the name of its system, and the targets it is for.
const SYSTEMS: [(&str, &str, &[&str]); 3] = [
    ("windows", "Windows", &["x86_64-pc-windows-msvc"]),
    ("linux", "Linux", &["x86_64-unknown-linux-gnu"]),
    (
        "macos",
        "macOS",
        &["aarch64-apple-darwin", "x86_64-apple-darwin"],
    ),
];

/// The licenses to choose from if a package offers several, best first, and words that the text
/// of each has.
///
/// Apache 2.0 comes first because its text is the same for all packages. A license that is not
/// here stops the program, so that somebody looks at it first.
const ACCEPTED: [(&str, &str); 9] = [
    ("Apache-2.0", "Apache License Version 2.0"),
    (
        "BSD-3-Clause",
        "Redistribution and use in source and binary forms",
    ),
    (
        "BSD-2-Clause",
        "Redistribution and use in source and binary forms",
    ),
    (
        "MIT",
        "Permission is hereby granted, free of charge, to any person",
    ),
    (
        "ISC",
        "Permission to use, copy, modify, and/or distribute this software",
    ),
    ("Zlib", "This software is provided 'as-is'"),
    ("BSL-1.0", "Boost Software License - Version 1.0"),
    ("Unicode-3.0", "UNICODE LICENSE V3"),
    // Asks for `AboutSlint` in the window, see docs/lizenz-slint.md.
    ("LicenseRef-Slint-Royalty-free-2.0", "Slint Royalty-free"),
];

/// Packages that come without the text of their license, and where it is: in a package of the
/// same authors, or in `texts`, taken from the repository of the package.
const LEFT_OUT: [(&str, Source); 10] = [
    (
        "alloc-stdlib",
        Source::Package("alloc-no-stdlib", "LICENSE"),
    ),
    ("block2", Source::Text("objc2.txt")),
    ("clipboard-win", Source::Package("error-code", "LICENSE")),
    // Its repository has no text either, only the name of the license and of the author.
    ("dispatch", Source::Text("dispatch.txt")),
    ("objc-sys", Source::Text("objc2.txt")),
    ("objc2", Source::Text("objc2.txt")),
    ("objc2-app-kit", Source::Text("objc2.txt")),
    ("objc2-encode", Source::Text("objc2.txt")),
    ("objc2-foundation", Source::Text("objc2.txt")),
    ("taffy", Source::Text("taffy.txt")),
];

/// Parts of packages with a license of their own. Those with a file for it in their package are
/// found without this table, but only named here.
const PARTS: [Part; 9] = [
    Part {
        package: "accesskit",
        name: "Parts of AccessKit derived from Chromium",
        license: "BSD-3-Clause",
        source: Source::Text("accesskit-chromium.txt"),
    },
    Part {
        package: "hayro-cmap",
        name: "Adobe CMap resources",
        license: "BSD-3-Clause",
        source: Source::Package("hayro-cmap", "assets/LICENSE.txt"),
    },
    Part {
        package: "hayro-font",
        name: "Foxit fonts from PDFium, for the standard fonts of PDF",
        license: "BSD-3-Clause",
        source: Source::Package("hayro-font", "assets/LICENSE_FOXIT"),
    },
    Part {
        package: "hayro-interpret",
        name: "Color profile CGATS001Compat-v2-micro",
        license: "CC0-1.0",
        source: Source::Package("hayro-interpret", "assets/CGATS_LICENSE.txt"),
    },
    Part {
        package: "read-fonts",
        name: "Adobe Glyph List",
        license: "BSD-3-Clause",
        source: Source::Comment("read-fonts", "data/glyphlist.txt"),
    },
    Part {
        package: "sctk-adwaita",
        name: "Font Cantarell",
        license: "OFL-1.1",
        source: Source::Text("cantarell.txt"),
    },
    Part {
        package: "slint",
        name: "Logo “Made with Slint”",
        license: "CC-BY-ND-4.0",
        source: Source::Package("i-slint-compiler", "LICENSES/CC-BY-ND-4.0.txt"),
    },
    Part {
        package: "wayland-protocols",
        name: "Wayland protocols",
        license: "MIT",
        source: Source::Package("wayland-protocols", "protocols/COPYING"),
    },
    Part {
        package: "wayland-protocols-plasma",
        name: "Plasma Wayland protocols",
        license: "LGPL-2.1-or-later",
        source: Source::Package(
            "wayland-protocols-plasma",
            "plasma-wayland-protocols/COPYING.LIB",
        ),
    },
];

struct Part {
    /// The list has the part if it has this package.
    package: &'static str,
    name: &'static str,
    license: &'static str,
    source: Source,
}

/// Where a text is.
#[derive(Clone, Copy)]
enum Source {
    /// A file in a package, of the version that comes with Blatt.
    Package(&'static str, &'static str),
    /// The comment at the beginning of such a file.
    Comment(&'static str, &'static str),
    /// A file in `texts`.
    Text(&'static str),
}

/// A package that is part of the program.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Package {
    name: String,
    version: String,
    license: String,
    repository: String,
    folder: PathBuf,
}

fn main() -> Result<()> {
    let folder = root().join("crates/blatt-app/licenses");
    fs::create_dir_all(&folder)?;
    for (file, system, targets) in SYSTEMS {
        let path = folder.join(file).with_extension("txt");
        let list = list(system, targets)?;
        fs::write(&path, &list)?;
        println!("{}: {} KB", path.display(), list.len() / 1024);
    }
    Ok(())
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Writes the list for a system.
fn list(system: &str, targets: &[&str]) -> Result<String> {
    let packages = packages(targets)?;
    let mut texts = Texts::default();
    let mut names = String::new();
    for package in &packages {
        let used = choose(&package.license)
            .ok_or_else(|| format!("look at the license of {package:?} first"))?;
        for id in &used {
            texts.add_license(package, id)?;
        }
        let title = package.title();
        for file in nested_licenses(&package.folder)? {
            texts.add(&title, &read(&file)?);
        }
        let Package { repository, .. } = package;
        writeln!(names, "{title} – {} – {repository}", used.join(" and "))?;
    }
    let mut parts = String::new();
    for part in &PARTS {
        if packages.iter().any(|package| package.name == part.package) {
            writeln!(parts, "{} – {}", part.name, part.license)?;
            texts.add(part.name, &part.source.read()?);
        }
    }
    let library = "Rust standard library";
    texts.add(library, &read(&root().join("LICENSE-APACHE"))?);
    texts.add(library, &Source::Text("rust-unicode.txt").read()?);

    let mut out = format!(
        "Software by others in Blatt for {system}\n\
         \n\
         Blatt itself is free software under the MIT or Apache 2.0 license. It contains the \
         packages and files below. Where one of them offers several licenses, the list names the \
         one that Blatt uses it under. The texts of all licenses follow.\n\
         \n\
         PACKAGES\n\
         \n\
         {names}{library} – Apache-2.0 and Unicode-3.0 – https://github.com/rust-lang/rust\n\
         \n\
         FONTS, TABLES AND OTHER PARTS OF THEM\n\
         \n\
         {parts}"
    );
    for (text, users) in texts.0.into_values() {
        write!(
            out,
            "\n{}\n\nFor {}:\n\n{text}\n",
            "─".repeat(40),
            users.join(", ")
        )?;
    }
    Ok(out)
}

/// Returns the packages that end up in the program on any of `targets`, sorted by name.
fn packages(targets: &[&str]) -> Result<Vec<Package>> {
    let registries = home()?.join("registry/src");
    let registries: Vec<PathBuf> = fs::read_dir(&registries)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<_>>()?;
    let mut packages = Vec::new();
    for target in targets {
        let output = Command::new(env::var_os("CARGO").unwrap_or("cargo".into()))
            .args(["tree", "--locked", "--package", "blatt-app"])
            .args(["--edges", "normal,no-proc-macro", "--target", target])
            .args(["--prefix", "none", "--format", "{p}\t{l}\t{r}\t"])
            .current_dir(root())
            .output()?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into());
        }
        for line in String::from_utf8(output.stdout)?.lines() {
            // Lines are repeated, with a star at their end.
            let mut fields = line.split('\t');
            let (Some(package), Some(license), Some(repository)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let mut words = package.splitn(3, ' ');
            let (Some(name), Some(version)) = (words.next(), words.next()) else {
                return Err(format!("cannot read {line:?}").into());
            };
            if name.starts_with("blatt-") {
                continue;
            }
            let version = version.trim_start_matches('v');
            let folder = match words.next() {
                Some(path) => PathBuf::from(path.trim_matches(['(', ')'])),
                None => registries
                    .iter()
                    .map(|registry| registry.join(format!("{name}-{version}")))
                    .find(|folder| folder.is_dir())
                    .ok_or_else(|| format!("cargo has no source of {name} {version}"))?,
            };
            packages.push(Package {
                name: name.into(),
                version: version.into(),
                license: license.into(),
                repository: repository.into(),
                folder,
            });
        }
    }
    packages.sort();
    packages.dedup();
    Ok(packages)
}

/// Returns the folder where cargo keeps what it has downloaded.
fn home() -> Result<PathBuf> {
    if let Some(home) = env::var_os("CARGO_HOME") {
        return Ok(home.into());
    }
    let home = env::home_dir().ok_or("there is no home folder")?;
    Ok(home.join(".cargo"))
}

impl Package {
    fn title(&self) -> String {
        format!("{} {}", self.name, self.version)
    }

    /// Reads the text of one of its licenses.
    fn license_texts(&self, id: &str) -> Result<Vec<String>> {
        if id == "Apache-2.0" {
            return Ok(vec![read(&root().join("LICENSE-APACHE"))?]);
        }
        if id.starts_with("LicenseRef-") {
            let file = format!("LICENSES/{id}.md");
            // Some packages of Slint leave it out.
            let file = match self.folder.join(&file) {
                path if path.is_file() => path,
                _ => self
                    .folder
                    .join(format!("../slint-{}/{file}", self.version)),
            };
            return Ok(vec![read(&file)?]);
        }
        let mut files = Vec::new();
        for entry in fs::read_dir(&self.folder)? {
            let path = entry?.path();
            let name = file_name(&path);
            if path.is_file() && is_license(&name) {
                files.push((name, path));
            }
        }
        files.sort();
        // `LICENSE-MIT` if there is one, or else a file that is not about another license.
        let word = id.split('-').next().unwrap_or(id).to_lowercase();
        let others = ["apache", "mit", "unlicense", "cc0", "zlib", "third"];
        let named = |(name, _): &&(String, PathBuf)| name.contains(&word);
        let plain = |(name, _): &&(String, PathBuf)| !others.iter().any(|o| name.contains(o));
        let mut found: Vec<_> = files.iter().filter(named).collect();
        if found.is_empty() {
            found = files.iter().filter(plain).collect();
        }
        if !found.is_empty() {
            return found.iter().map(|(_, path)| read(path)).collect();
        }
        let left_out = LEFT_OUT.iter().find(|(name, _)| *name == self.name);
        let (_, source) = left_out.ok_or_else(|| format!("{self:?} has no text for {id}"))?;
        Ok(vec![source.read()?])
    }
}

impl Source {
    fn read(self) -> Result<String> {
        let in_package = |name: &str, file: &str| -> Result<String> {
            let lock = fs::read_to_string(root().join("Cargo.lock"))?;
            let version = locked_version(&lock, name).ok_or("not in Cargo.lock")?;
            for registry in fs::read_dir(home()?.join("registry/src"))? {
                let path = registry?.path().join(format!("{name}-{version}/{file}"));
                if path.is_file() {
                    return read(&path);
                }
            }
            Err(format!("{name} {version} has no {file}").into())
        };
        match self {
            Self::Package(name, file) => in_package(name, file),
            Self::Comment(name, file) => {
                let text = in_package(name, file)?;
                let comment = text.lines().skip(1).map_while(|line| {
                    let line = line.strip_prefix('#')?;
                    (!line.contains("-----")).then(|| line.trim())
                });
                Ok(comment.collect::<Vec<_>>().join("\n"))
            }
            Self::Text(file) => {
                let texts = Path::new(env!("CARGO_MANIFEST_DIR")).join("texts");
                read(&texts.join(file))
            }
        }
    }
}

/// Returns the last version of a package in `Cargo.lock`, which sorts them.
fn locked_version<'a>(lock: &'a str, name: &str) -> Option<&'a str> {
    let after = lock.rsplit_once(&format!("name = \"{name}\""))?.1;
    after.split('"').nth(1)
}

/// Texts of licenses, each with everything that it is for.
///
/// The key ignores how a text is broken into lines.
#[derive(Default)]
struct Texts(BTreeMap<String, (String, Vec<String>)>);

impl Texts {
    fn add_license(&mut self, package: &Package, id: &str) -> Result<()> {
        let words = ACCEPTED.iter().find(|(other, _)| *other == id);
        let (_, words) = words.ok_or_else(|| format!("{id} is not accepted"))?;
        let texts = package.license_texts(id)?;
        if !texts.iter().any(|text| one_line(text).contains(words)) {
            return Err(format!("the text of {package:?} is not {id}").into());
        }
        for text in &texts {
            self.add(&package.title(), text);
        }
        Ok(())
    }

    fn add(&mut self, user: &str, text: &str) {
        let (_, users) = self
            .0
            .entry(one_line(text))
            .or_insert_with(|| (text.trim_matches('\n').into(), Vec::new()));
        if !users.iter().any(|other| other == user) {
            users.push(user.into());
        }
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Returns the licenses that a package is used under, or `None` if one is not in [`ACCEPTED`].
fn choose(license: &str) -> Option<Vec<&'static str>> {
    let all = license.split(" AND ").map(|offer| {
        let offer = offer.trim_matches(['(', ')']).replace('/', " OR ");
        let offered: Vec<&str> = offer.split(" OR ").map(str::trim).collect();
        let mut accepted = ACCEPTED.into_iter().map(|(id, _)| id);
        accepted.find(|id| offered.contains(id))
    });
    all.collect()
}

/// Returns the files about the licenses of parts of a package, sorted by name.
fn nested_licenses(package: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut folders = vec![package.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder)? {
            let path = entry?.path();
            let name = file_name(&path);
            if path.is_dir() {
                // The licenses that Slint offers; and what is not part of the program.
                if !["licenses", "tests", "benches", "examples"].contains(&name.as_str()) {
                    folders.push(path);
                }
            } else if is_license(&name) && (folder != package || name.contains("third-party")) {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().to_lowercase()
}

/// Returns whether a file with this name, in lower case, has the text of a license.
fn is_license(name: &str) -> bool {
    let is_code = [".rs", ".slint", ".spdx"]
        .iter()
        .any(|end| name.ends_with(end));
    let begins = ["license", "licence", "copying", "unlicense"];
    !is_code && begins.iter().any(|begin| name.starts_with(begin))
}

/// Reads a text with the line endings of Unix and without spaces at the ends of lines.
fn read(path: &Path) -> Result<String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_are_up_to_date() {
        for (file, system, targets) in SYSTEMS {
            let path = root().join(format!("crates/blatt-app/licenses/{file}.txt"));
            assert!(
                read(&path).unwrap().trim_end() == list(system, targets).unwrap().trim_end(),
                "the dependencies for {system} have changed: cargo run -p licenses"
            );
        }
    }

    #[test]
    fn one_license_of_each_offer_is_chosen() {
        for (license, chosen) in [
            ("MIT OR Apache-2.0", &["Apache-2.0"][..]),
            ("BSD-3-Clause/MIT", &["BSD-3-Clause"]),
            ("Unlicense OR MIT", &["MIT"]),
            ("BSD-3-Clause AND MIT", &["BSD-3-Clause", "MIT"]),
            (
                "(MIT OR Apache-2.0) AND Unicode-3.0",
                &["Apache-2.0", "Unicode-3.0"],
            ),
            (
                "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
                &["Apache-2.0"],
            ),
        ] {
            assert_eq!(choose(license).as_deref(), Some(chosen), "{license}");
        }
        for license in ["GPL-3.0-only", "MIT AND GPL-3.0-only", ""] {
            assert_eq!(choose(license), None, "{license}");
        }
    }

    #[test]
    fn equal_texts_appear_once() {
        let mut texts = Texts::default();
        texts.add("a 1", "Do what\nyou like.\n");
        texts.add("b 1", "Do what you\nlike.");
        texts.add("b 1", "Do what you like.");
        texts.add("c 1", "Do nothing.");
        let users: Vec<_> = texts
            .0
            .values()
            .map(|(_, users)| users.join(", "))
            .collect();
        assert_eq!(users, ["c 1", "a 1, b 1"]);
    }
}
