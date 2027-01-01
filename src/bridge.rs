//! The core for the Kotlin interface: one function for each `external fun` of `RustCore.kt`, and the
//! events back to its listener.

use crate::{
    app_core::{Core, set_in_call, set_stay_connected, set_visible},
    events,
    media::SendAs,
    mobile::Sticker,
    sound::FRAME,
};
use jni::{
    Env, EnvUnowned,
    errors::{Error, ThrowRuntimeExAndDefault},
    jni_sig, jni_str,
    objects::{JObject, JShortArray, JString},
    sys::{jboolean, jint, jlong},
};
use std::{
    path::Path,
    sync::{Arc, OnceLock, mpsc},
};

/// One for the whole process, whatever Android does with the screen: Zalo allows one chat socket.
static CORE: OnceLock<Arc<Core>> = OnceLock::new();

/// Returns why the core could not start, or null. The listener is called on a thread of its own.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_zrust_unofficial_RustCore_startCore<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
    data_dir: JString<'local>,
    listener: JObject<'local>,
) -> JString<'local> {
    env.with_env(|env| -> Result<_, Error> {
        #[cfg(target_os = "android")]
        android_logger::init_once(
            android_logger::Config::default().with_max_level(log::LevelFilter::Info),
        );
        if CORE.get().is_some() {
            return Ok(JString::null());
        }
        let data_dir = data_dir.try_to_string(env)?;
        let vm = env.get_java_vm()?;
        let listener = env.new_global_ref(&listener)?;
        // The core emits with a lock held, so it only queues the event.
        let (queue, events) = mpsc::channel();
        std::thread::spawn(move || {
            let attached = vm.attach_current_thread(|env| -> Result<(), Error> {
                for event in events {
                    let (json, pixels) = events::encode(event);
                    let delivered = env.with_local_frame(4, |env| -> Result<(), Error> {
                        let json = env.new_string(json)?;
                        let pixels = env.byte_array_from_slice(&pixels)?;
                        env.call_method(
                            &listener,
                            jni_str!("onEvent"),
                            jni_sig!("(Ljava/lang/String;[B)V"),
                            &[(&json).into(), (&pixels).into()],
                        )?;
                        Ok(())
                    });
                    if delivered.is_err() {
                        env.exception_clear();
                        // Without the reason: it can quote a message.
                        log::error!("The interface did not take an event");
                    }
                }
                Ok(())
            });
            if attached.is_err() {
                log::error!("Events cannot reach the interface");
            }
        });
        let started = Core::start(Path::new(&data_dir), move |_, event| {
            let _ = queue.send(event);
        });
        match started {
            Ok(core) => {
                let _ = CORE.set(core);
                Ok(JString::null())
            }
            Err(error) => {
                log::error!("Could not prepare app storage: {error}");
                env.new_string(error)
            }
        }
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// The account's name if the saved session was restored, otherwise null.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_zrust_unofficial_RustCore_restoreSession<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
) -> JString<'local> {
    env.with_env(|env| -> Result<_, Error> {
        match CORE.get().and_then(Core::restore_session) {
            Some(account) => env.new_string(account),
            None => Ok(JString::null()),
        }
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_zrust_unofficial_RustCore_setVisible(
    _env: EnvUnowned,
    _this: JObject,
    visible: jboolean,
) {
    set_visible(visible);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_zrust_unofficial_RustCore_setStayConnected(
    _env: EnvUnowned,
    _this: JObject,
    on: jboolean,
) {
    set_stay_connected(on);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_zrust_unofficial_RustCore_setInCall(_env: EnvUnowned, _this: JObject, on: jboolean) {
    set_in_call(on);
}

/// `frame` has the length of `FRAME`. The microphone's thread calls this 50 times a second.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_zrust_unofficial_RustCore_speak<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
    frame: JShortArray<'local>,
) -> jboolean {
    env.with_env(|env| -> Result<_, Error> {
        let mut samples = [0; FRAME];
        frame.get_region(env, 0, &mut samples)?;
        Ok(CORE.get().is_some_and(|core| core.speak(&samples)))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// The same for the loudspeaker's thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_zrust_unofficial_RustCore_listen<'local>(
    mut env: EnvUnowned<'local>,
    _this: JObject<'local>,
    frame: JShortArray<'local>,
) -> jboolean {
    env.with_env(|env| -> Result<_, Error> {
        let mut samples = [0; FRAME];
        let is_active = CORE.get().is_some_and(|core| core.listen(&mut samples));
        frame.set_region(env, 0, &samples)?;
        Ok(is_active)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

fn string(env: &Env, value: &JString) -> Result<String, Error> {
    value.try_to_string(env)
}

/// Exports commands of the core. Before `start` they do nothing and return `false` or nothing.
macro_rules! commands {
    ($($name:ident($($arg:ident: $kind:ident),*) $(-> $result:ty)? { $core:ident => $call:expr })*) => {$(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name<'local>(
            mut env: EnvUnowned<'local>,
            _this: JObject<'local>,
            $($arg: $kind!(type),)*
        ) $(-> $result)? {
            env.with_env(|_env| -> Result<_, Error> {
                $(let $arg = $kind!(_env, $arg);)*
                Ok(match CORE.get() {
                    Some($core) => $call,
                    None => Default::default(),
                })
            })
            .resolve::<ThrowRuntimeExAndDefault>()
        }
    )*};
}
macro_rules! text {
    (type) => { JString<'local> };
    ($env:ident, $value:ident) => { string($env, &$value)? };
}
macro_rules! long {
    (type) => { jlong };
    ($env:ident, $value:ident) => { $value };
}
macro_rules! int {
    (type) => { jint };
    ($env:ident, $value:ident) => { $value };
}
macro_rules! flag {
    (type) => { jboolean };
    ($env:ident, $value:ident) => { $value };
}

commands! {
    Java_app_zrust_unofficial_RustCore_signIn(phone: text, password: text) {
        core => core.sign_in(&phone, &password)
    }
    Java_app_zrust_unofficial_RustCore_toggleChoice(index: int) {
        core => if let Ok(index) = usize::try_from(index) { core.toggle_choice(index) }
    }
    Java_app_zrust_unofficial_RustCore_answerQuestion(phone: text, password: text) {
        core => core.answer_question(&phone, &password)
    }
    Java_app_zrust_unofficial_RustCore_answerCode(phone: text, password: text, code: text) {
        core => core.answer_code(&phone, &password, &code)
    }
    Java_app_zrust_unofficial_RustCore_answerCaptcha(phone: text, password: text, answer: text) {
        core => core.answer_captcha(&phone, &password, &answer)
    }
    Java_app_zrust_unofficial_RustCore_cancelSignIn() { core => core.cancel_sign_in() }
    Java_app_zrust_unofficial_RustCore_logOut(delete_messages: flag) { core => core.log_out(delete_messages) }
    Java_app_zrust_unofficial_RustCore_loadMessages() { core => core.load_messages() }
    Java_app_zrust_unofficial_RustCore_backupNeedsCode() -> jboolean { core => core.backup_needs_code() }
    Java_app_zrust_unofficial_RustCore_restoreBackup(code: text) { core => core.restore_backup(&code) }
    Java_app_zrust_unofficial_RustCore_markOpened(thread_id: long) { core => core.mark_opened(thread_id) }
    Java_app_zrust_unofficial_RustCore_loadMembers(group_id: long) -> jboolean {
        core => core.load_members(group_id)
    }
    Java_app_zrust_unofficial_RustCore_loadProfile(id: long) { core => core.load_profile(id) }
    Java_app_zrust_unofficial_RustCore_loadFriends() { core => core.load_friends() }
    Java_app_zrust_unofficial_RustCore_startChat(id: long) -> jboolean { core => core.start_chat(id) }
    Java_app_zrust_unofficial_RustCore_startCall(peer: long, is_group: flag) -> jboolean {
        core => core.start_call(peer, is_group)
    }
    Java_app_zrust_unofficial_RustCore_acceptCall() { core => core.accept_call() }
    Java_app_zrust_unofficial_RustCore_hangUp() { core => core.hang_up() }
    Java_app_zrust_unofficial_RustCore_loadSenderPictures(group_id: long) { core => core.load_sender_pictures(group_id) }
    Java_app_zrust_unofficial_RustCore_setHidesStrangers(on: flag) { core => core.set_hides_strangers(on) }
    Java_app_zrust_unofficial_RustCore_registerPush(token: text) { core => core.register_push(&token) }
    Java_app_zrust_unofficial_RustCore_unregisterPush() { core => core.unregister_push() }
    Java_app_zrust_unofficial_RustCore_takePush(content: text) { core => core.take_push(&content) }
    Java_app_zrust_unofficial_RustCore_setTakesCalls(on: flag) { core => core.set_takes_calls(on) }
    Java_app_zrust_unofficial_RustCore_loadOlder(thread_id: long, is_group: flag) -> jboolean {
        core => core.load_older(thread_id, is_group)
    }
    Java_app_zrust_unofficial_RustCore_download(thread_id: long, id: long, ts_ms: long) -> jboolean {
        core => core.download(thread_id, id, ts_ms)
    }
    Java_app_zrust_unofficial_RustCore_cancelDownload() { core => core.cancel_download() }
    Java_app_zrust_unofficial_RustCore_sendText(
        thread_id: long, is_group: flag, text: text, reply_to: long
    ) -> jboolean {
        core => core.send_text(thread_id, is_group, &text, reply_to)
    }
    Java_app_zrust_unofficial_RustCore_sendPhoto(thread_id: long, is_group: flag, path: text) -> jboolean {
        core => core.send_media(thread_id, is_group, path.into(), SendAs::Photo)
    }
    Java_app_zrust_unofficial_RustCore_sendFile(
        thread_id: long, is_group: flag, path: text, name: text
    ) -> jboolean {
        core => core.send_media(thread_id, is_group, path.into(), SendAs::File { name })
    }
    Java_app_zrust_unofficial_RustCore_sendVideo(
        thread_id: long, is_group: flag, path: text, poster: text, width: int, height: int, duration_ms: long
    ) -> jboolean {
        core => {
            let send_as = SendAs::Video {
                poster: poster.into(),
                width: width as u32,
                height: height as u32,
                duration_ms: duration_ms as u64,
            };
            core.send_media(thread_id, is_group, path.into(), send_as)
        }
    }
    Java_app_zrust_unofficial_RustCore_recall(thread_id: long, id: long) -> jboolean {
        core => core.recall(thread_id, id)
    }
    Java_app_zrust_unofficial_RustCore_react(thread_id: long, id: long, emoji: text, on: flag) -> jboolean {
        core => core.react(thread_id, id, &emoji, on)
    }
    Java_app_zrust_unofficial_RustCore_loadStickerPacks() { core => core.load_sticker_packs() }
    Java_app_zrust_unofficial_RustCore_loadStickerPack(pack: int) -> jboolean {
        core => core.load_sticker_pack(pack)
    }
    Java_app_zrust_unofficial_RustCore_sendSticker(
        thread_id: long, is_group: flag, id: int, pack: int, kind: int
    ) -> jboolean {
        core => u8::try_from(kind)
            .is_ok_and(|kind| core.send_sticker(thread_id, is_group, Sticker { id, pack, kind }))
    }
    Java_app_zrust_unofficial_RustCore_loadPicture(url: text, max_size: int) {
        core => core.load_picture(url, max_size as u32)
    }
}
