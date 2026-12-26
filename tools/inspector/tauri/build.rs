fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&["snapshot", "announce"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("could not build Bay Inspector assets and permissions");
}
