fn main() {
    // The Common-Controls v6 manifest is embedded by us for EVERY artifact, not by tauri-build for the app binary
    // only: test binaries without it die at load with STATUS_ENTRYPOINT_NOT_FOUND (0xc0000139, TaskDialogIndirect),
    // so `cargo test -p betterspice` never ran on Windows.
    #[cfg(windows)]
    {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("windows-app-manifest.xml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
            println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
        }
    }
    // the microphone text macOS asks with: a bundle gets Info.plist from the bundler and `tauri dev` embeds it, the plain
    // binary of a local build needs it here
    println!("cargo:rerun-if-changed=Info.plist");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") && std::env::var_os("CARGO_FEATURE_CUSTOM_PROTOCOL").is_some() {
        let plist = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Info.plist");
        println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", plist.display());
    }
    let windows = tauri_build::WindowsAttributes::new_without_app_manifest();
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows)).expect("tauri-build failed");
}
