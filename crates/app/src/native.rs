//! ネイティブの SDK とのやり取り。
//!
//! ゲームが `World::call_native` で送った要求を、端末側で登録した処理に渡す。端末側からの返事は、
//! 次の回の `Devices::native` としてゲームに届く。返事は `Game::input` で入力に変えるので、記録と再生に
//! SDK は要らない。

use std::sync::Mutex;

use engine::NativeMessage;
use engine::serde_json::Value;

type Handler = Box<dyn Fn(&NativeMessage) + Send>;

static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);
static RECEIVED: Mutex<Vec<NativeMessage>> = Mutex::new(Vec::new());

/// 要求を受け取る処理を登録する。
pub fn set_handler(handler: impl Fn(&NativeMessage) + Send + 'static) {
    *HANDLER.lock().unwrap_or_else(|error| error.into_inner()) = Some(Box::new(handler));
}

/// パソコンで動かすときに SDK の代わりに返事をする処理を登録する。
///
/// `answer` の返した値を同じプラグインからの返事としてゲームに届ける。知らない要求には `None` を返す。
/// iOS と Android はゲームの `main` を通らないので、`main` で登録すればパソコンだけで働く。
pub fn stand_in(answer: impl Fn(&NativeMessage) -> Option<Value> + Send + 'static) {
    set_handler(move |message| match answer(message) {
        Some(payload) => deliver(NativeMessage { plugin: message.plugin.clone(), payload }),
        None => unhandled(message),
    });
}

/// ゲームに返事を届ける。どのスレッドから呼んでもよい。
pub fn deliver(message: NativeMessage) {
    RECEIVED.lock().unwrap_or_else(|error| error.into_inner()).push(message);
}

pub(crate) fn send(message: &NativeMessage) {
    match &*HANDLER.lock().unwrap_or_else(|error| error.into_inner()) {
        Some(handler) => handler(message),
        None => unhandled(message),
    }
}

fn unhandled(message: &NativeMessage) {
    eprintln!("受け取る処理がないネイティブの要求です: {} {}", message.plugin, message.payload);
}

pub(crate) fn receive() -> Vec<NativeMessage> {
    std::mem::take(&mut RECEIVED.lock().unwrap_or_else(|error| error.into_inner()))
}
