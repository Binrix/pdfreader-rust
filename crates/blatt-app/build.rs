//! Compiles the Slint user interface.

fn main() -> Result<(), slint_build::CompileError> {
    // The same look on every platform, and independent of what `SLINT_STYLE` says.
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/main.slint", config)
}
