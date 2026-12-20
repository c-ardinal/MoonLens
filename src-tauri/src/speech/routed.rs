//! Japanese with MoonLens' own voices, other languages with the OS's.
//!
//! The voice list holds the Japanese engine's voices in place of the
//! OS's Japanese ones, so every request in Japanese goes to it whatever
//! voice the settings name. Only when it has no voice (its models
//! failed to load) are the OS's Japanese voices offered instead.

use anyhow::Result;

use super::{primary, Engine, Tuning, Voice};

const JAPANESE: &str = "ja";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Active {
    None,
    Japanese,
    Os,
}

pub struct Routed<J, O> {
    japanese: J,
    os: O,
    /// Ids of the Japanese engine's voices, as last listed.
    own: Vec<String>,
    active: Active,
}

impl<J: Engine, O: Engine> Routed<J, O> {
    pub fn new(japanese: J, os: O) -> Self {
        Self {
            japanese,
            os,
            own: Vec::new(),
            active: Active::None,
        }
    }
}

impl<J: Engine, O: Engine> Engine for Routed<J, O> {
    fn voices(&mut self) -> Vec<Voice> {
        let own = self.japanese.voices();
        self.own = own.iter().map(|v| v.id.clone()).collect();
        let os = self.os.voices();
        let replaced = !own.is_empty();
        own.into_iter()
            .chain(
                os.into_iter()
                    .filter(|v| !replaced || primary(&v.lang) != JAPANESE),
            )
            .collect()
    }

    fn start(&mut self, text: &str, voice: &Voice, tuning: &Tuning) -> Result<()> {
        self.stop();
        let (engine, active): (&mut dyn Engine, _) = if self.own.contains(&voice.id) {
            (&mut self.japanese, Active::Japanese)
        } else {
            (&mut self.os, Active::Os)
        };
        engine.start(text, voice, tuning)?;
        self.active = active;
        Ok(())
    }

    fn playing(&mut self) -> bool {
        match self.active {
            Active::None => false,
            Active::Japanese => self.japanese.playing(),
            Active::Os => self.os.playing(),
        }
    }

    fn stop(&mut self) {
        match std::mem::replace(&mut self.active, Active::None) {
            Active::None => {}
            Active::Japanese => self.japanese.stop(),
            Active::Os => self.os.stop(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        voices: Vec<Voice>,
        started: Vec<String>,
        playing: bool,
        stopped: usize,
    }

    impl Engine for Fake {
        fn voices(&mut self) -> Vec<Voice> {
            self.voices.clone()
        }
        fn start(&mut self, text: &str, _: &Voice, _: &Tuning) -> Result<()> {
            self.started.push(text.to_string());
            self.playing = true;
            Ok(())
        }
        fn playing(&mut self) -> bool {
            self.playing
        }
        fn stop(&mut self) {
            self.stopped += 1;
            self.playing = false;
        }
    }

    fn voice(id: &str, lang: &str) -> Voice {
        Voice {
            id: id.into(),
            name: id.into(),
            lang: lang.into(),
        }
    }

    fn tuning() -> Tuning {
        Tuning {
            voice: String::new(),
            rate: 1.0,
            volume: 1.0,
        }
    }

    fn engines(own: Vec<Voice>) -> Routed<Fake, Fake> {
        Routed::new(
            Fake {
                voices: own,
                ..Fake::default()
            },
            Fake {
                voices: vec![voice("Haruka", "ja-JP"), voice("Zira", "en-US")],
                ..Fake::default()
            },
        )
    }

    fn ids(voices: &[Voice]) -> Vec<&str> {
        voices.iter().map(|v| v.id.as_str()).collect()
    }

    #[test]
    fn own_voices_replace_the_os_japanese_ones() {
        let mut r = engines(vec![voice("chibi:mio", "ja-JP")]);
        assert_eq!(ids(&r.voices()), ["chibi:mio", "Zira"]);
    }

    #[test]
    fn os_japanese_voices_stay_when_there_is_no_own_voice() {
        let mut r = engines(Vec::new());
        assert_eq!(ids(&r.voices()), ["Haruka", "Zira"]);
    }

    #[test]
    fn requests_go_to_the_engine_of_their_voice() {
        let mut r = engines(vec![voice("chibi:mio", "ja-JP")]);
        r.voices();
        r.start("こんにちは", &voice("chibi:mio", "ja-JP"), &tuning())
            .unwrap();
        assert_eq!(r.japanese.started, ["こんにちは"]);
        assert!(r.playing());
        r.start("hello", &voice("Zira", "en-US"), &tuning())
            .unwrap();
        assert_eq!(r.os.started, ["hello"]);
        assert_eq!(r.japanese.stopped, 1, "the Japanese speech was stopped");
        assert!(r.playing());
        r.stop();
        assert_eq!(r.os.stopped, 1);
        assert!(!r.playing());
    }
}
