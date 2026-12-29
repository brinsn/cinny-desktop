fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&[
                "on_external_power",
                "hold_dragged_files",
                "release_dragged_files",
                "take_dragged_file",
                "download_media",
            ])),
    )
    .expect("failed to run tauri-build")
}
