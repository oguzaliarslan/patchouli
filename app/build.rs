fn main() {
    // The executable's icon (Explorer, taskbar, shortcuts).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=icons/icon.ico");
        embed_resource::compile("patchouli.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
