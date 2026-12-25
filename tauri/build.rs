fn main() {
    // Only these commands exist, and a page needs a capability for each of them.
    let commands = tauri_build::AppManifest::new().commands(&[
        "page",
        "page_keys",
        "page_picture",
        "clear_profile",
        "pages_ready",
        "thread_window",
    ]);
    let attributes = tauri_build::Attributes::new().app_manifest(commands);
    tauri_build::try_build(attributes).expect("tauri.conf.json or the icon is not right");
}
