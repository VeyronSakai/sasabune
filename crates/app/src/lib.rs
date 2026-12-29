//! 描画、音、窓、ビューア。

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

/// ゲームの `main` から呼ぶ。`assets` は `--assets` がないときに使うフォルダ。
pub fn main<G: Game>(assets: &str) -> ExitCode {
    engine::cli::main_with::<G>(assets, Some(&App))
}

/// iOS と Android でゲームを始める入り口を作る。ゲームの `lib.rs` に 1 回だけ書く。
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
