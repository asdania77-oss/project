pub fn embed_with_icon(description: &str, icon: Option<&std::path::Path>) {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = tauri_winres::WindowsResource::new();
    resource
        .set("ProductName", "TikTok Rust Lite")
        .set("FileDescription", description);
    if let Some(icon) = icon {
        resource.set_icon(icon.to_str().expect("UTF-8 icon path"));
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        // Relative arguments prevent windres from splitting a spaced OUT_DIR.
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        resource
            .write_resource_file(out.join("version.rc"))
            .unwrap();
        let status = std::process::Command::new(
            std::env::var_os("WINDRES").unwrap_or_else(|| "windres".into()),
        )
        .current_dir(&out)
        .args(["-i", "version.rc", "-O", "coff", "-o", "version.o"])
        .status()
        .expect("run windres");
        assert!(status.success(), "compile Windows version metadata");
        println!("cargo:rustc-link-arg={}", out.join("version.o").display());
    } else {
        resource
            .compile()
            .expect("compile Windows version metadata");
    }
}
