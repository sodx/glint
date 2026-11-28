fn main() {
    // The app's own commands, so capabilities/ can allow them to glintd's page (a remote origin
    // to Tauri, which gives it no command unless a capability names it).
    let manifest = tauri_build::AppManifest::new().commands(&["check_for_updates", "install_update"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest)).expect("tauri-build");
}
