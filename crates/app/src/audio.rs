use std::collections::BTreeMap;
use std::io::Cursor;

use engine::view::Music;
use engine::{Assets, World};
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle};
use kira::{AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Tween};

pub(crate) struct Audio {
    manager: AudioManager<DefaultBackend>,
    sounds: BTreeMap<String, Option<StaticSoundData>>,
    music: Option<(Music, StaticSoundHandle)>,
}

impl Audio {
    /// Where audio is unavailable, prints the reason and carries on silently.
    pub fn new() -> Option<Self> {
        AudioManager::new(AudioManagerSettings::default())
            .map(|manager| Self { manager, sounds: BTreeMap::new(), music: None })
            .inspect_err(|error| eprintln!("cannot open the audio output: {error}"))
            .ok()
    }

    /// Plays the sounds requested during this tick.
    pub fn play_requests(&mut self, world: &World, assets: &Assets) {
        for sound in world.requests().0 {
            if let Some(data) = self.load(assets, sound.as_str()) {
                self.start(data);
            }
        }
    }

    /// Matches the music to the state. Music is paused while `playing` is `false`.
    pub fn follow_music(&mut self, world: &World, assets: &Assets, playing: bool) {
        let wanted = world.query::<Music>().next().map(|(_, music)| music).filter(|_| playing);
        if self.music.as_ref().map(|(music, _)| music) == wanted {
            return;
        }
        if let Some((_, mut handle)) = self.music.take() {
            handle.stop(Tween::default());
        }
        if let Some(music) = wanted
            && let Some(data) = self.load(assets, music.file.as_str())
        {
            let volume = Decibels(20.0 * engine::libm::log10f(music.volume.max(0.001)));
            let handle = self.start(data.loop_region(..).volume(volume));
            self.music = handle.map(|handle| (music.clone(), handle));
        }
    }

    fn start(&mut self, data: StaticSoundData) -> Option<StaticSoundHandle> {
        self.manager.play(data).inspect_err(|error| eprintln!("cannot play a sound: {error}")).ok()
    }

    fn load(&mut self, assets: &Assets, path: &str) -> Option<StaticSoundData> {
        if !self.sounds.contains_key(path) {
            let sound = assets.read(path).map_err(|error| error.to_string()).and_then(|bytes| {
                StaticSoundData::from_cursor(Cursor::new(bytes)).map_err(|error| error.to_string())
            });
            let sound = sound.inspect_err(|error| eprintln!("{path}: {error}")).ok();
            self.sounds.insert(path.into(), sound);
        }
        self.sounds.get(path)?.clone()
    }
}
