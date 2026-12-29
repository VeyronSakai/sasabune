//! Rendering, audio, windowing and the viewer.

mod audio;
mod host;
#[cfg(any(target_os = "ios", target_os = "android"))]
#[doc(hidden)]
pub mod mobile;
mod model;
pub mod native;
mod render;
mod shot;
#[cfg(test)]
mod tests;
mod text;
mod window;

use std::process::ExitCode;

use engine::cli::{Failure, Screen, Session, unusable};
use engine::{Assets, Game, World};
use winit::event_loop::EventLoop;

struct App;

impl<G: Game> Screen<G> for App {
    fn shot(
        &self,
        assets: &Assets,
        world: &World,
        size: [u32; 2],
    ) -> Result<(Vec<u8>, Vec<String>), Failure> {
        shot::Camera::new()?.shoot(assets, world, size, &[])
    }

    fn open(&self, session: Session<G>, viewer: bool) -> Result<Vec<G::Input>, Failure> {
        let event_loop = EventLoop::new().map_err(|error| unusable("window", error))?;
        window::run(host::Host::new(session, viewer, audio::Audio::new())?, event_loop)
    }
}

/// Call this from the game's `main`. `assets` is the folder to use when `--assets` is not given.
pub fn main<G: Game>(assets: &str) -> ExitCode {
    engine::cli::main_with::<G>(assets, Some(&App))
}

/// Creates the entry points that start the game on iOS and Android. Write it once in the game's
/// `lib.rs`.
#[macro_export]
macro_rules! mobile {
    ($game:ty) => {
        #[cfg(target_os = "ios")]
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn game_main() {
            $crate::mobile::start::<$game>();
        }

        #[cfg(target_os = "android")]
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub fn android_main(app: $crate::mobile::AndroidApp) {
            $crate::mobile::start::<$game>(app);
        }
    };
}
