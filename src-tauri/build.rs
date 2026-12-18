fn main() {
    // `client_only` marks the phone apps: everything that only a PC that runs the AI needs (hardware checks,
    // Basalt install and updates, the server, downloads to disk, tray, autostart, updater) is compiled out.
    // Setting ONYX_CLIENT_ONLY=1 builds the same slimmed-down app on a desktop, so `cargo check` can prove the
    // phone code compiles without a phone toolchain.
    println!("cargo:rustc-check-cfg=cfg(client_only)");
    println!("cargo:rerun-if-env-changed=ONYX_CLIENT_ONLY");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_OS");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os == "android" || os == "ios" || std::env::var("ONYX_CLIENT_ONLY").is_ok_and(|v| v == "1") {
        println!("cargo:rustc-cfg=client_only");
    }
    tauri_build::build()
}
