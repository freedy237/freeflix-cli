//! Media controls of Windows and macOS. Nothing happens on other systems.

use crate::frb_generated::StreamSink;
use crate::media_controls::{self, Playing};

/// A button pressed outside of the application.
pub struct MediaCommand {
    /// `play`, `pause`, `toggle`, `next`, `previous`, `seek` or `move`.
    pub name: String,
    /// Where to go for `seek`, by how much for `move`.
    pub seconds: f64,
}

pub fn media_commands(sink: StreamSink<MediaCommand>) {
    media_controls::listen(Box::new(move |name, seconds| {
        let _ = sink.add(MediaCommand { name: name.to_string(), seconds });
    }));
}

/// Times in seconds; no duration for a live stream.
#[flutter_rust_bridge::frb(sync)]
pub fn show_media(
    playing: bool,
    title: String,
    subtitle: String,
    image: String,
    position: f64,
    duration: f64,
) {
    media_controls::update(Playing { playing, title, subtitle, image, position, duration });
}

#[flutter_rust_bridge::frb(sync)]
pub fn hide_media() {
    media_controls::close();
}

/// Open one piece of an encrypted stream, for a television that cannot do it.
/// Empty when it is damaged.
#[flutter_rust_bridge::frb(sync)]
pub fn open_piece(data: Vec<u8>, key: Vec<u8>, iv: Vec<u8>) -> Vec<u8> {
    let Ok(iv) = <[u8; 16]>::try_from(iv) else {
        return Vec::new();
    };
    crate::native_download::decrypt(data, &key, iv).unwrap_or_default()
}
