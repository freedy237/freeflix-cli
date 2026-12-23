#[flutter_rust_bridge::frb(sync)] // Synchronous mode for simplicity of the demo
pub fn greet(name: String) -> String {
    format!("Hello, {name}!")
}

/// Folders given by the platform: Android has no home directory. Must be
/// called before anything else reads the state or the downloads.
#[flutter_rust_bridge::frb(sync)]
pub fn set_platform_folders(state: String, downloads: String) {
    std::env::set_var("FREEFLIX_STATE_DIR", state);
    std::env::set_var("FREEFLIX_DOWNLOAD_DIR", downloads);
}

#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    // Default utilities - feel free to customize
    flutter_rust_bridge::setup_default_user_utils();
}
