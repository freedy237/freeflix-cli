//! What only the Android system can do: keep the app alive while it
//! downloads, and put a picture and its sound in one MP4 file.

use std::path::Path;

use anyhow::Result;

#[cfg(target_os = "android")]
mod bridge {
    use std::sync::OnceLock;

    use jni::objects::{GlobalRef, JClass, JValue};
    use jni::{JNIEnv, JavaVM};

    use super::*;

    static BRIDGE: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

    /// Called by `NativeBridge.start` before anything else: a Rust thread
    /// cannot find a class of the app by itself.
    #[no_mangle]
    pub extern "system" fn Java_app_freeflix_freeflix_1app_NativeBridge_attach(
        env: JNIEnv,
        class: JClass,
    ) {
        if let (Ok(vm), Ok(class)) = (env.get_java_vm(), env.new_global_ref(class)) {
            let _ = BRIDGE.set((vm, class));
        }
    }

    fn call<T>(work: impl FnOnce(&mut JNIEnv, &JClass) -> jni::errors::Result<T>) -> Result<T> {
        let (vm, class) = BRIDGE
            .get()
            .ok_or_else(|| anyhow::anyhow!("Android n'est pas prêt"))?;
        let mut env = vm.attach_current_thread()?;
        let class: &JClass = class.as_obj().into();
        let result = work(&mut env, class);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        Ok(result?)
    }

    pub(crate) fn show_downloads(waiting: usize, title: &str, percent: f64) {
        let _ = call(|env, class| {
            let title = env.new_string(title)?;
            env.call_static_method(
                class,
                "downloads",
                "(ILjava/lang/String;I)V",
                &[
                    JValue::Int(waiting as i32),
                    JValue::Object(&title),
                    JValue::Int(percent as i32),
                ],
            )?;
            Ok(())
        });
    }

    pub(crate) fn join(video: &Path, sound: Option<&Path>, output: &Path) -> Result<Option<f64>> {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let micros = call(|env, class| {
            let video = env.new_string(text(video))?;
            let sound = env.new_string(sound.map(text).unwrap_or_default())?;
            let output = env.new_string(text(output))?;
            env.call_static_method(
                class,
                "join",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)J",
                &[
                    JValue::Object(&video),
                    JValue::Object(&sound),
                    JValue::Object(&output),
                ],
            )?
            .j()
        })?;
        if micros <= 0 {
            anyhow::bail!("assemblage de la vidéo impossible");
        }
        Ok(Some(micros as f64 / 1e6))
    }
}

#[cfg(not(target_os = "android"))]
mod bridge {
    use super::*;

    pub(crate) fn show_downloads(_waiting: usize, _title: &str, _percent: f64) {}

    /// With ffmpeg, on the systems where yt-dlp is missing.
    pub(crate) fn join(video: &Path, sound: Option<&Path>, output: &Path) -> Result<Option<f64>> {
        let mut command =
            std::process::Command::new(crate::api::downloads::find_tool("ffmpeg"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: no console flashing over the app.
            command.creation_flags(0x0800_0000);
        }
        command.args(["-nostdin", "-loglevel", "error", "-y", "-i"]).arg(video);
        if let Some(sound) = sound {
            command.arg("-i").arg(sound).args(["-map", "0:v:0", "-map", "1:a:0"]);
        }
        command.args(["-c", "copy", "-f", "mp4"]).arg(output);
        if !command.status()?.success() {
            anyhow::bail!("assemblage de la vidéo impossible");
        }
        Ok(None)
    }
}

/// Tell the system what is going on. Nothing waiting: it may rest.
pub(crate) use bridge::show_downloads;

/// Copy both into one MP4, without converting anything. Returns the duration
/// written, in seconds, when it is known.
pub(crate) use bridge::join;
