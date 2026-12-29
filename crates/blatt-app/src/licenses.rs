//! The licenses of everything that is part of Blatt.
//!
//! `cargo run -p licenses` writes the lists.

use slint::{ModelRc, SharedString, VecModel};

#[cfg(target_os = "windows")]
const LIST: &str = include_str!("../licenses/windows.txt");
#[cfg(target_os = "macos")]
const LIST: &str = include_str!("../licenses/macos.txt");
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const LIST: &str = include_str!("../licenses/linux.txt");

/// Returns the lines of the list, for a view that creates only those it shows.
pub fn lines() -> ModelRc<SharedString> {
    let lines: Vec<SharedString> = LIST.lines().map(Into::into).collect();
    ModelRc::new(VecModel::from(lines))
}

#[cfg(test)]
mod tests {
    use slint::Model;

    use super::*;

    #[test]
    fn the_list_names_slint_and_hayro() {
        let lines: Vec<_> = lines().iter().collect();
        for package in ["slint 1", "hayro 0", "Rust standard library –"] {
            assert!(
                lines.iter().any(|line| line.starts_with(package)),
                "{package}"
            );
        }
    }
}
