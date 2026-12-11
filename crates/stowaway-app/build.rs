fn main() {
    // The Cupertino style matches macOS controls, in light and dark mode.
    let config = slint_build::CompilerConfiguration::new().with_style("cupertino".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint UI should compile");
}
