//! What only the Android system can do: keep the app alive while it
//! downloads, and put a picture and its sound in one MP4 file.

use std::path::Path;

use anyhow::Result;

#[cfg(target_os = "android")]
mod bridge {
    use std::sync::OnceLock;

    use jni::objects::{GlobalRef, JClass, JString, JValue};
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

    /// The followed series, looked at while the application is closed.
    #[no_mangle]
    pub extern "system" fn Java_app_freeflix_freeflix_1app_NativeBridge_releases<'a>(
        mut env: JNIEnv<'a>,
        _class: JClass<'a>,
        state: JString<'a>,
    ) -> JString<'a> {
        know_state(&mut env, &state);
        let news = std::panic::catch_unwind(crate::api::releases::news_in_background)
            .unwrap_or_default();
        env.new_string(news).unwrap_or_default()
    }

    /// A new version of the application, looked for while it is closed.
    #[no_mangle]
    pub extern "system" fn Java_app_freeflix_freeflix_1app_NativeBridge_update<'a>(
        mut env: JNIEnv<'a>,
        _class: JClass<'a>,
        state: JString<'a>,
    ) -> JString<'a> {
        know_state(&mut env, &state);
        let news = std::panic::catch_unwind(crate::api::remote::update_in_background)
            .unwrap_or_default();
        env.new_string(news).unwrap_or_default()
    }

    /// Nothing else runs yet when the interface has not set it.
    fn know_state(env: &mut JNIEnv, state: &JString) {
        let state: String = env.get_string(state).map(Into::into).unwrap_or_default();
        if std::env::var_os("FREEFLIX_STATE_DIR").is_none() && !state.is_empty() {
            std::env::set_var("FREEFLIX_STATE_DIR", state);
        }
    }

    /// A video can be watched.
    pub(crate) fn tell_finished(title: &str, text: &str) {
        tell("finished", title, text);
    }

    pub(crate) fn tell_failed(title: &str, text: &str) {
        tell("failed", title, text);
    }

    fn tell(method: &str, title: &str, text: &str) {
        let _ = call(|env, class| {
            let title = env.new_string(title)?;
            let text = env.new_string(text)?;
            env.call_static_method(
                class,
                method,
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(&title), JValue::Object(&text)],
            )?;
            Ok(())
        });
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

    pub(crate) fn tell_finished(_title: &str, _text: &str) {}

    pub(crate) fn tell_failed(_title: &str, _text: &str) {}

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
pub(crate) use bridge::{show_downloads, tell_failed, tell_finished};

/// Copy both into one MP4, without converting anything. Returns the duration
/// written, in seconds, when it is known.
pub(crate) use bridge::join;
