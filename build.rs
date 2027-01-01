fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Compiling a native Windows binary requires the Windows SDK resource compiler.
    #[cfg(windows)]
    if cfg!(feature = "desktop") {
        let icon = if cfg!(feature = "production") {
            "icon"
        } else {
            "icon-dev"
        };
        println!("cargo:rerun-if-changed=assets/{icon}.ico");
        let rc = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("icon.rc");
        let source =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("assets/{icon}.ico"));
        std::fs::write(
            &rc,
            format!(
                "1 ICON \"{}\"\n",
                source.display().to_string().replace('\\', "/")
            ),
        )
        .unwrap();
        embed_resource::compile(rc, embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
