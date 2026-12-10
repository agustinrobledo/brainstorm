//! Gives the Windows exe its icon: Explorer and the taskbar show resource 1,
//! and GPUI loads it for the window too.

fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon/AppIcon.ico");
        println!("cargo:rerun-if-changed={}", icon.display());
        let rc = std::path::Path::new(&std::env::var_os("OUT_DIR").unwrap()).join("icon.rc");
        let icon = icon.display().to_string().replace('\\', "\\\\");
        std::fs::write(&rc, format!("1 ICON \"{icon}\"\n")).unwrap();
        embed_resource::compile(&rc, embed_resource::NONE).manifest_optional().unwrap();
    }
}
