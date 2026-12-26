fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Tests find buttons and knobs by the names in the .slint files, which only debug information keeps.
    let config = slint_build::CompilerConfiguration::new().with_debug_info(true);
    slint_build::compile_with_config("ui/window.slint", config)?;
    Ok(())
}
