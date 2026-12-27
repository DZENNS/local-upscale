fn main() {
    println!("cargo:rerun-if-env-changed=LOCALSR_STUDIO_BUILD");
    // A standalone Studio release must never rely on the Vite dev server.
    if std::env::var("LOCALSR_STUDIO_BUILD").as_deref() == Ok("1")
        && std::env::var("PROFILE").as_deref() == Ok("release")
        && std::env::var_os("CARGO_FEATURE_CUSTOM_PROTOCOL").is_none()
    {
        panic!("Studio release requires --features custom-protocol to embed the frontend");
    }
    // Tauri embeds the frontend in the Rust host. A freshly built dist must
    // invalidate Cargo even when no Rust source has changed.
    println!("cargo:rerun-if-changed=../dist");
    let mut attributes = tauri_build::Attributes::new();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        // Tauri's resource manifest is linked only to application binaries.
        // The native test harness also imports Common Controls v6 functions;
        // without this manifest Windows exits with STATUS_ENTRYPOINT_NOT_FOUND
        // before any test can run. Embed the same manifest in all link targets.
        // https://github.com/tauri-apps/tauri/issues/13419
        attributes = attributes
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
        let manifest = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
            .join("windows-app-manifest.xml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }
    tauri_build::try_build(attributes).expect("failed to build desktop resources");
}
