//! Startup on iOS and Android, and the boundary with native code.
#![expect(unsafe_code, reason = "has functions called from Swift and Java")]

use std::time::SystemTime;

use engine::cli::{Failure, Session};
use engine::{Assets, Game};
use winit::event_loop::EventLoop;

use crate::audio::Audio;
use crate::host::Host;
use crate::window;

fn run<G: Game>(assets: Assets, event_loop: EventLoop<()>) -> Result<(), Failure> {
    #[expect(
        clippy::disallowed_methods,
        reason = "only picks the random seed and never enters the state"
    )]
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let session = Session {
        assets,
        scene: G::START_SCENE.into(),
        seed: now.map_or(0, |now| now.as_nanos() as u64),
        inputs: Vec::new(),
    };
    window::run(Host::<G>::new(session, false, Audio::new())?, event_loop).map(|_| ())
}

#[cfg(target_os = "ios")]
pub use ios::start;

#[cfg(target_os = "ios")]
mod ios {
    use std::ffi::{CStr, CString, c_char};

    use engine::serde_json;
    use engine::{Assets, Game, NativeMessage};
    use winit::event_loop::EventLoop;

    use crate::native;

    /// Starts the game with the `assets` folder bundled in the app. Never returns.
    pub fn start<G: Game>() {
        let opened =
            std::env::current_exe().and_then(|exe| Assets::open(exe.with_file_name("assets")));
        let result = match (opened, EventLoop::new()) {
            (Ok(assets), Ok(event_loop)) => super::run::<G>(assets, event_loop),
            (Err(error), _) => return eprintln!("cannot open the assets: {error}"),
            (_, Err(error)) => return eprintln!("cannot start: {error}"),
        };
        if let Err(error) = result {
            eprintln!("{error:?}");
        }
    }

    /// Registers the function that receives requests. The strings passed to it are valid until it
    /// returns.
    #[unsafe(no_mangle)]
    pub extern "C" fn engine_set_handler(handler: extern "C" fn(*const c_char, *const c_char)) {
        native::set_handler(move |message| {
            let text = |text: String| CString::new(text).unwrap_or_default();
            let plugin = text(message.plugin.clone());
            let payload = text(message.payload.to_string());
            handler(plugin.as_ptr(), payload.as_ptr());
        });
    }

    /// Delivers a reply to the game. `payload` is written as JSON.
    ///
    /// # Safety
    ///
    /// Both must point to NUL-terminated strings.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn engine_deliver(plugin: *const c_char, payload: *const c_char) {
        // SAFETY: The caller passes NUL-terminated strings.
        let [plugin, payload] =
            [plugin, payload].map(|text| unsafe { CStr::from_ptr(text) }.to_string_lossy());
        match serde_json::from_str(&payload) {
            Ok(payload) => native::deliver(NativeMessage { plugin: plugin.into_owned(), payload }),
            Err(error) => eprintln!("{plugin}: the reply is not JSON: {error}"),
        }
    }
}

#[cfg(target_os = "android")]
pub use android::{AndroidApp, start};

#[cfg(target_os = "android")]
mod android {
    use std::ffi::CString;
    use std::io::{self, Read};

    use engine::serde_json;
    use engine::{Assets, Game, NativeMessage};
    use jni::errors::LogErrorAndDefault;
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::{EnvUnowned, JavaVM, jni_sig, jni_str};
    use winit::event_loop::EventLoop;
    use winit::platform::android::EventLoopBuilderExtAndroid;
    pub use winit::platform::android::activity::AndroidApp;

    use crate::native;

    /// List of the files in the APK. Folders inside an APK cannot be listed, so it is generated at
    /// build time.
    const FILES: &str = "files.json";

    pub fn start<G: Game>(app: AndroidApp) {
        let target = app.clone();
        native::set_handler(move |message| {
            if let Err(error) = send(&target, message) {
                eprintln!("{}: cannot pass on the request: {error}", message.plugin);
            }
        });
        let assets = match open(&app) {
            Ok(assets) => assets,
            Err(error) => return eprintln!("cannot open the assets: {error}"),
        };
        match EventLoop::builder().with_android_app(app).build() {
            Ok(event_loop) => {
                if let Err(error) = super::run::<G>(assets, event_loop) {
                    eprintln!("{error:?}");
                }
            }
            Err(error) => eprintln!("cannot start: {error}"),
        }
        // winit cannot be started twice in one process, so exit the process once the screen closes.
        std::process::exit(0);
    }

    fn open(app: &AndroidApp) -> io::Result<Assets> {
        let manager = app.asset_manager();
        let read = move |path: &str| {
            let name = CString::new(path)?;
            let mut asset = manager.open(&name).ok_or(io::ErrorKind::NotFound)?;
            let mut bytes = Vec::with_capacity(asset.length());
            asset.read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        let files: Vec<String> = serde_json::from_slice(&read(FILES)?)?;
        Ok(Assets::custom(files, move |path| read(&format!("game/{path}"))))
    }

    /// Calls `MainActivity.call(plugin, payload)`.
    fn send(app: &AndroidApp, message: &NativeMessage) -> jni::errors::Result<()> {
        // SAFETY: The VM and activity pointers are valid while the app is running, and we do not
        // take ownership of the references.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
        vm.attach_current_thread(|env| {
            let activity = app.activity_as_ptr().cast();
            // SAFETY: Same as above.
            let activity = unsafe { env.as_cast_raw::<JObject>(&activity)? };
            let plugin = env.new_string(&message.plugin)?;
            let payload = env.new_string(message.payload.to_string())?;
            env.call_method(
                &*activity,
                jni_str!("call"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
                &[JValue::Object(&plugin), JValue::Object(&payload)],
            )?;
            Ok(())
        })
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_engine_MainActivity_deliver<'local>(
        mut env: EnvUnowned<'local>,
        _: JClass<'local>,
        plugin: JString<'local>,
        payload: JString<'local>,
    ) {
        let read = env.with_env(|env| -> jni::errors::Result<_> {
            Ok((plugin.try_to_string(env)?, payload.try_to_string(env)?))
        });
        let (plugin, payload) = read.resolve::<LogErrorAndDefault>();
        match serde_json::from_str(&payload) {
            Ok(payload) => native::deliver(NativeMessage { plugin, payload }),
            Err(error) => eprintln!("{plugin}: the reply is not JSON: {error}"),
        }
    }
}
