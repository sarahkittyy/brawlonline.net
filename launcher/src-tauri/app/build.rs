fn main() {
    // The two commands the page's bridge calls (src/host.rs), named so that the capability in
    // capabilities/default.json can allow them to the page at app://launcher/, and to nothing else.
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["ipc_invoke", "ipc_send"])),
    )
    .expect("the Tauri build script");
}
