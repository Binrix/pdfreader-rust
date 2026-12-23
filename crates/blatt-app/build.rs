//! Compiles the Slint user interface.

use std::env;

fn main() -> Result<(), slint_build::CompileError> {
    if env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        embed_manifest();
    }
    // The same look on every platform, and independent of what `SLINT_STYLE` says.
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/main.slint", config)
}

/// Embeds the manifest, which selects the newer of the two heaps of Windows.
///
/// The older one returns freed memory to the system while it holds its lock.
/// Whenever another thread frees a large cache, the UI thread then waits for up
/// to 10 ms. Windows before version 2004 ignores the entry.
fn embed_manifest() {
    const MANIFEST: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/blatt.manifest");
    println!("cargo:rerun-if-changed={MANIFEST}");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{MANIFEST}");
}
