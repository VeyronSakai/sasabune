//! Communication with native SDKs.
//!
//! Requests the game sends with `World::call_native` are passed to the handler registered on the
//! device side. Replies from the device reach the game as `Devices::native` on the next tick.
//! `Game::input` turns replies into input, so recording and replaying need no SDK.

use std::sync::Mutex;

use engine::NativeMessage;
use engine::serde_json::Value;

type Handler = Box<dyn Fn(&NativeMessage) + Send>;

static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);
static RECEIVED: Mutex<Vec<NativeMessage>> = Mutex::new(Vec::new());

/// Registers the handler that receives requests.
pub fn set_handler(handler: impl Fn(&NativeMessage) + Send + 'static) {
    *HANDLER.lock().unwrap_or_else(|error| error.into_inner()) = Some(Box::new(handler));
}

/// Registers a handler that replies in place of the SDK when running on a computer.
///
/// The value returned by `answer` is delivered to the game as a reply from the same plugin. Return
/// `None` for unknown requests. iOS and Android do not go through the game's `main`, so a handler
/// registered in `main` only takes effect on computers.
pub fn stand_in(answer: impl Fn(&NativeMessage) -> Option<Value> + Send + 'static) {
    set_handler(move |message| match answer(message) {
        Some(payload) => deliver(NativeMessage { plugin: message.plugin.clone(), payload }),
        None => unhandled(message),
    });
}

/// Delivers a reply to the game. May be called from any thread.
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
    eprintln!("no handler for this native request: {} {}", message.plugin, message.payload);
}

pub(crate) fn receive() -> Vec<NativeMessage> {
    std::mem::take(&mut RECEIVED.lock().unwrap_or_else(|error| error.into_inner()))
}
