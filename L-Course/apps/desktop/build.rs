fn main() {
    // Bundle Apple native lore-voice-helper into Contents/MacOS (same pattern as L-Council).
    if let Some(src) = std::env::var_os("DEP_LORE_VOICE_HELPER") {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("bin");
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = std::fs::copy(&src, dir.join("lore-voice-helper")) {
            println!("cargo:warning=lore-voice-helper not copied: {e}");
        }
    }
    tauri_build::build()
}
