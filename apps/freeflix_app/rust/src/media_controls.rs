//! FreeFlix among the players of Windows and macOS: the volume panel, the
//! control centre, the lock screen and the media keys. The other systems are
//! served elsewhere.

/// What is being watched. Times in seconds; no length for a live stream.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Playing {
    pub playing: bool,
    pub title: String,
    pub subtitle: String,
    pub image: String,
    pub position: f64,
    pub duration: f64,
}

/// A button was pressed: its name, and a time in seconds for `seek`.
pub(crate) type Listener = Box<dyn Fn(&str, f64) + Send + 'static>;

#[cfg(any(target_os = "windows", target_os = "macos"))]
mod system {
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use souvlaki::{
        MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition,
        PlatformConfig, SeekDirection,
    };

    use super::{Listener, Playing};

    enum Order {
        Listen(Listener),
        Show(Playing),
        Close,
    }

    /// One thread owns the controls: the system wants them always from it.
    fn orders() -> Option<Sender<Order>> {
        static ORDERS: Mutex<Option<Sender<Order>>> = Mutex::new(None);
        let mut orders = ORDERS.lock().ok()?;
        if orders.is_none() {
            let (sender, receiver) = channel();
            std::thread::Builder::new()
                .name("media-controls".into())
                .spawn(move || {
                    let listener: Arc<Mutex<Option<Listener>>> = Arc::default();
                    let mut controls: Option<MediaControls> = None;
                    for order in receiver {
                        match order {
                            Order::Listen(new) => {
                                if let Ok(mut listener) = listener.lock() {
                                    *listener = Some(new);
                                }
                            }
                            Order::Show(playing) => {
                                if controls.is_none() {
                                    controls = open(&listener);
                                }
                                if let Some(controls) = &mut controls {
                                    show(controls, &playing);
                                }
                            }
                            Order::Close => {
                                if let Some(mut controls) = controls.take() {
                                    let _ = controls.set_playback(MediaPlayback::Stopped);
                                    let _ = controls.detach();
                                }
                            }
                        }
                    }
                })
                .ok()?;
            *orders = Some(sender);
        }
        orders.clone()
    }

    fn open(listener: &Arc<Mutex<Option<Listener>>>) -> Option<MediaControls> {
        let mut controls = MediaControls::new(PlatformConfig {
            display_name: "FreeFlix CLI App",
            dbus_name: "freeflix",
            hwnd: window(),
        })
        .ok()?;
        let listener = listener.clone();
        controls
            .attach(move |event| {
                let (name, time) = match event {
                    MediaControlEvent::Play => ("play", 0.0),
                    MediaControlEvent::Pause | MediaControlEvent::Stop => ("pause", 0.0),
                    MediaControlEvent::Toggle => ("toggle", 0.0),
                    MediaControlEvent::Next => ("next", 0.0),
                    MediaControlEvent::Previous => ("previous", 0.0),
                    MediaControlEvent::SetPosition(to) => ("seek", to.0.as_secs_f64()),
                    MediaControlEvent::Seek(SeekDirection::Forward) => ("move", 10.0),
                    MediaControlEvent::Seek(SeekDirection::Backward) => ("move", -10.0),
                    _ => return,
                };
                if let Ok(listener) = listener.lock() {
                    if let Some(listener) = listener.as_ref() {
                        listener(name, time);
                    }
                }
            })
            .ok()?;
        Some(controls)
    }

    fn show(controls: &mut MediaControls, playing: &Playing) {
        let some = |text: &'_ str| (!text.is_empty()).then(|| text.to_string());
        let (subtitle, image) = (some(&playing.subtitle), some(&playing.image));
        let _ = controls.set_metadata(MediaMetadata {
            title: Some(&playing.title),
            artist: subtitle.as_deref(),
            cover_url: image.as_deref().filter(|image| image.starts_with("http")),
            duration: seconds(playing.duration),
            ..Default::default()
        });
        let progress = seconds(playing.position).map(MediaPosition);
        let _ = controls.set_playback(if playing.playing {
            MediaPlayback::Playing { progress }
        } else {
            MediaPlayback::Paused { progress }
        });
    }

    fn seconds(value: f64) -> Option<Duration> {
        (value > 0.0).then(|| Duration::try_from_secs_f64(value).ok())?
    }

    #[cfg(target_os = "macos")]
    fn window() -> Option<*mut std::ffi::c_void> {
        None
    }

    /// The window of this very process: Windows ties the controls to it.
    #[cfg(target_os = "windows")]
    fn window() -> Option<*mut std::ffi::c_void> {
        use std::ffi::c_void;
        use std::ptr::{null, null_mut};

        #[link(name = "user32")]
        extern "system" {
            fn FindWindowExW(
                parent: *mut c_void,
                after: *mut c_void,
                class: *const u16,
                title: *const u16,
            ) -> *mut c_void;
            fn GetWindowThreadProcessId(window: *mut c_void, process: *mut u32) -> u32;
        }

        let class: Vec<u16> = "FLUTTER_RUNNER_WIN32_WINDOW\0".encode_utf16().collect();
        let mut found = null_mut();
        loop {
            // SAFETY: the class name ends with a zero and outlives the call.
            found = unsafe { FindWindowExW(null_mut(), found, class.as_ptr(), null()) };
            if found.is_null() {
                return None;
            }
            let mut process = 0;
            // SAFETY: `process` is a valid place for the answer.
            unsafe { GetWindowThreadProcessId(found, &mut process) };
            if process == std::process::id() {
                return Some(found);
            }
        }
    }

    fn send(order: Order) {
        if let Some(orders) = orders() {
            let _ = orders.send(order);
        }
    }

    pub(crate) fn listen(listener: Listener) {
        send(Order::Listen(listener));
    }

    pub(crate) fn update(playing: Playing) {
        send(Order::Show(playing));
    }

    pub(crate) fn close() {
        send(Order::Close);
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod system {
    use super::{Listener, Playing};

    pub(crate) fn listen(_listener: Listener) {}

    pub(crate) fn update(_playing: Playing) {}

    pub(crate) fn close() {}
}

pub(crate) use system::{close, listen, update};
