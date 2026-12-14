//! Compiles the interface, and embeds the icon in the executable.

const ICON: &str = "assets/enitimer.ico";

fn main() {
    // The same look everywhere, whatever the system draws its own controls with.
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("src/ui/slint/main.slint", config)
        .expect("the interface does not compile");

    println!("cargo:rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .compile()
            .expect("the icon could not be embedded");
    }
}
