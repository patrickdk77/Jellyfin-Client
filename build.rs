fn main() {
    let system = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    // `cfg(mobile)` is a phone, a tablet or a TV box, everything else is a desktop.
    println!("cargo:rustc-check-cfg=cfg(mobile)");
    if ["android", "ios", "tvos"].contains(&system.as_str()) {
        println!("cargo:rustc-cfg=mobile");
    }
    if system == "macos" {
        println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Frameworks");
    }
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=assets/jellyfin.ico");
        println!("cargo:rerun-if-changed=assets/icon.rc");
        embed_resource::compile("assets/icon.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
