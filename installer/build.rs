fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=app.manifest");
        println!("cargo:rerun-if-changed=payload/LucidDisk.exe");
        println!("cargo:rustc-check-cfg=cfg(has_payload)");
        if std::path::Path::new("payload/LucidDisk.exe").exists() {
            println!("cargo:rustc-cfg=has_payload");
        }
        let mut windows = tauri_build::WindowsAttributes::new();
        windows = windows.app_manifest(include_str!("app.manifest"));
        let attrs = tauri_build::Attributes::new().windows_attributes(windows);
        tauri_build::try_build(attrs).expect("failed to run tauri-build");
    }
    #[cfg(not(windows))]
    {
        tauri_build::build();
    }
}
