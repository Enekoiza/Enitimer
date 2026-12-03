//! Embeds the icon in the executable.

const ICON: &str = "assets/enitimer.ico";

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .compile()
            .expect("the icon could not be embedded");
    }
}
