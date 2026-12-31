//! The small sounds: keys while one types, and two that say that an agent is done or needs the person. The files of
//! `assets/keys` hold a sound every 0.3 seconds: down on the five rows of a keyboard, Enter, Backspace and Space, then
//! up on any key, Enter, Backspace and Space.

use crate::look;
use eframe::egui::{Event, InputState, Key};

/// Each switch, its name, how it feels, and the sounds that its recording lacks.
pub const SWITCHES: [(&str, &str, &str, &[usize]); 18] = [
    ("cream", "NovelKeys Cream", "Linear", &[]),
    ("mxred", "Cherry MX Red", "Linear", &[]),
    ("mxblack", "Cherry MX Black", "Linear", &[]),
    ("gatred", "Gateron Red", "Linear", &[8, 9, 10, 11]),
    ("blackink", "Gateron Ink Black", "Linear", &[]),
    ("redink", "Gateron Ink Red", "Linear", &[]),
    ("alpaca", "Alpaca", "Linear", &[]),
    ("turquoise", "Turquoise Tealios", "Linear", &[]),
    ("oreo", "EG Oreo", "Tactile", &[]),
    ("purple", "EG Crystal Purple", "Tactile", &[]),
    ("holypanda", "Holy Panda", "Tactile", &[]),
    ("mxbrown", "Cherry MX Brown", "Tactile", &[]),
    ("topre", "Topre", "Tactile", &[]),
    ("mxblue", "Cherry MX Blue", "Clicky", &[5, 6, 7, 9, 10, 11]),
    ("boxwhite", "Kailh White", "Clicky", &[5, 6, 7, 9, 10, 11]),
    ("boxnavy", "Kailh Box Navy", "Clicky", &[]),
    ("bluealps", "Alps SKCM Blue", "Clicky", &[]),
    ("buckling", "Buckling spring", "Clicky", &[]),
];

const ENTER: usize = 5;
const BACKSPACE: usize = 6;
const SPACE: usize = 7;
const UP: usize = 8;

/// Something to be heard.
#[derive(Clone, Debug, PartialEq)]
pub enum Sound {
    /// A key of a switch, by the number of its sound, so many seconds from now.
    Key { switch: String, slot: usize, after: f32 },
    /// An agent has finished.
    Done,
    /// An agent asks something.
    Asks,
}

/// The number of the sound of a key that goes down.
fn slot(key: Key) -> usize {
    match key {
        Key::Enter => ENTER,
        Key::Backspace | Key::Delete => BACKSPACE,
        Key::Space => SPACE,
        Key::Num0
        | Key::Num1
        | Key::Num2
        | Key::Num3
        | Key::Num4
        | Key::Num5
        | Key::Num6
        | Key::Num7
        | Key::Num8
        | Key::Num9
        | Key::Minus
        | Key::Equals => 0,
        Key::Q | Key::W | Key::E | Key::R | Key::T | Key::Y | Key::U | Key::I | Key::O | Key::P => 1,
        Key::A | Key::S | Key::D | Key::F | Key::G | Key::H | Key::J | Key::K | Key::L => 2,
        Key::Z | Key::X | Key::C | Key::V | Key::B | Key::N | Key::M | Key::Comma | Key::Period | Key::Slash => 3,
        _ => 4,
    }
}

/// The sound that a switch has for this one, when its recording lacks it.
fn known(switch: &str, slot: usize) -> Option<usize> {
    let lacks = SWITCHES.iter().find(|(id, ..)| *id == switch)?.3;
    match slot {
        _ if !lacks.contains(&slot) => Some(slot),
        SPACE => Some(4),
        0..UP => Some(3),
        _ => (!lacks.contains(&UP)).then_some(UP),
    }
}

/// The keys that were typed into a field since the last picture.
pub fn hear_keys(input: &InputState) {
    let Some(switch) = look::chosen().and_then(|choice| choice.typing) else { return };
    for event in &input.events {
        let Event::Key { key, pressed, repeat: false, modifiers, .. } = event else { continue };
        if modifiers.command || modifiers.ctrl {
            continue;
        }
        let down = slot(*key);
        let slot = if *pressed {
            down
        } else if down >= ENTER {
            down + 4
        } else {
            UP
        };
        play(Sound::Key { switch: switch.clone(), slot, after: 0.0 });
    }
}

/// A few words of typing, to hear what a switch is like.
pub fn sample(switch: &str) {
    let run = [(1, 0.0), (2, 0.1), (3, 0.19), (1, 0.3), (SPACE, 0.41), (2, 0.56), (1, 0.65), (2, 0.76), (ENTER, 0.95)];
    for (down, at) in run {
        let up = if down >= ENTER { down + 4 } else { UP };
        for (slot, after) in [(down, at), (up, at + 0.09)] {
            play(Sound::Key { switch: switch.to_owned(), slot, after });
        }
    }
}

/// Says that an agent is done or needs the person, if the person wants to hear it.
pub fn tell(asks: bool) {
    let wanted = look::chosen().is_some_and(|choice| if asks { choice.sound_asks } else { choice.sound_done });
    if wanted {
        play(if asks { Sound::Asks } else { Sound::Done });
    }
}

#[cfg(any(test, not(any(windows, target_os = "macos"))))]
pub fn play(sound: Sound) {
    #[cfg(test)]
    PLAYED.with(|played| played.borrow_mut().push(sound));
    #[cfg(not(test))]
    let _ = known("", if let Sound::Key { slot, .. } = sound { slot } else { 0 });
}

#[cfg(test)]
thread_local!(pub static PLAYED: std::cell::RefCell<Vec<Sound>> = const { std::cell::RefCell::new(Vec::new()) });

#[cfg(all(not(test), any(windows, target_os = "macos")))]
pub use machine::play;

#[cfg(any(windows, target_os = "macos"))]
mod machine {
    use super::{Sound, known};
    use rodio::buffer::SamplesBuffer;
    use rodio::{ChannelCount, Decoder, DeviceSinkBuilder, MixerDeviceSink, SampleRate, Source as _};
    use std::collections::HashMap;
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
    use std::sync::{LazyLock, Mutex, PoisonError};
    use std::time::Duration;

    /// Where the first sound of a file is, and how long each one is.
    const FIRST: f32 = 0.0205;
    const STEP: f32 = 0.3;
    const LONG: f32 = 0.27;
    /// The computer can rest again when nothing was heard for this long.
    const IDLE: Duration = Duration::from_secs(20);

    macro_rules! files {
        ($($name:literal)*) => { [$(($name, include_bytes!(concat!("../assets/keys/", $name, ".mp3")).as_slice())),*] };
    }

    static FILES: [(&str, &[u8]); 18] = files!(
        "alpaca" "blackink" "bluealps" "boxnavy" "boxwhite" "buckling" "cream" "gatred" "holypanda" "mxblack" "mxblue"
        "mxbrown" "mxred" "oreo" "purple" "redink" "topre" "turquoise"
    );

    /// The samples of a sound with one channel, and how many of them make a second.
    #[derive(Clone)]
    pub struct Heard {
        pub samples: Vec<f32>,
        pub rate: SampleRate,
    }

    static SENDER: LazyLock<Mutex<Sender<Sound>>> = LazyLock::new(|| {
        let (send, receive) = channel();
        std::thread::Builder::new().name("sounds".into()).spawn(move || run(&receive)).ok();
        Mutex::new(send)
    });

    #[cfg_attr(test, allow(dead_code, reason = "tests make no noise"))]
    pub fn play(sound: Sound) {
        let _ = SENDER.lock().unwrap_or_else(PoisonError::into_inner).send(sound);
    }

    fn run(sounds: &Receiver<Sound>) {
        let mut out: Option<MixerDeviceSink> = None;
        let mut switches = HashMap::new();
        loop {
            let sound = match sounds.recv_timeout(IDLE) {
                Ok(sound) => sound,
                Err(RecvTimeoutError::Timeout) => {
                    out = None;
                    match sounds.recv() {
                        Ok(sound) => sound,
                        Err(_) => return,
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if out.is_none() {
                out = DeviceSinkBuilder::open_default_sink().ok();
                if let Some(out) = &mut out {
                    out.log_on_drop(false);
                }
            }
            // A computer without a speaker is quiet.
            let Some(out) = &out else { continue };
            let (heard, after, loud) = match sound {
                Sound::Done => (Some(chime(&[(0.0, 659.3), (0.13, 987.8)])), 0.0, 0.16),
                Sound::Asks => (Some(chime(&[(0.0, 740.0), (0.16, 587.3), (0.32, 740.0)])), 0.0, 0.16),
                Sound::Key { switch, slot, after } => {
                    let all = switches.entry(switch.clone()).or_insert_with(|| read(&switch));
                    let up = slot >= super::UP;
                    (known(&switch, slot).and_then(|slot| all.get(slot).cloned()), after, if up { 0.3 } else { 0.6 })
                }
            };
            if let Some(Heard { samples, rate }) = heard {
                let sound = SamplesBuffer::new(ChannelCount::MIN, rate, samples);
                out.mixer().add(sound.amplify(loud).delay(Duration::from_secs_f32(after)));
            }
        }
    }

    /// The twelve sounds of a switch.
    pub fn read(switch: &str) -> Vec<Heard> {
        let Some((_, bytes)) = FILES.iter().find(|(id, _)| *id == switch) else { return Vec::new() };
        let Ok(sound) = Decoder::try_from(std::io::Cursor::new(*bytes)) else { return Vec::new() };
        let (rate, channels) = (sound.sample_rate(), usize::from(sound.channels().get()));
        let samples: Vec<f32> = sound.step_by(channels).collect();
        // Some readers put a little silence before the first sound.
        let hears = samples.iter().position(|it| it.abs() > 0.03).unwrap_or_default();
        let first = (hears as f32 - 0.001 * rate.get() as f32).max(0.0) - FIRST * rate.get() as f32;
        let at = |seconds: f32| (first + (FIRST + seconds) * rate.get() as f32).max(0.0) as usize;
        let slots = (0..12).map(|slot| slot as f32 * STEP);
        slots
            .map(|from| {
                let end = at(from + LONG).min(samples.len());
                Heard { samples: samples[at(from).min(end)..end].to_vec(), rate }
            })
            .collect()
    }

    /// A few soft tones like a small bell: when each begins and how high it is.
    pub fn chime(tones: &[(f32, f32)]) -> Heard {
        let rate = 44_100.0;
        let long = tones.last().map_or(0.0, |(at, _)| at + 0.7);
        let samples = (0..(long * rate) as usize).map(|place| {
            let time = place as f32 / rate;
            let tone = |(at, high): &(f32, f32)| {
                let age = time - at;
                if age < 0.0 {
                    return 0.0;
                }
                let turn = age * high * std::f32::consts::TAU;
                let bell = turn.sin() + 0.35 * (turn * 2.0).sin() * (-age * 14.0).exp();
                bell * (-age * 7.0).exp() * (age / 0.004).min(1.0) * ((long - time) / 0.05).min(1.0)
            };
            tones.iter().map(tone).sum::<f32>() / 1.6
        });
        Heard { samples: samples.collect(), rate: SampleRate::new(44_100).expect("it is more than nothing") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_sound_is_taken_from_another_key() {
        assert_eq!(known("cream", SPACE), Some(SPACE));
        assert_eq!((known("mxblue", SPACE), known("mxblue", ENTER)), (Some(4), Some(3)));
        assert_eq!((known("mxblue", 11), known("gatred", UP)), (Some(UP), None));
        assert_eq!(known("a later one", 1), None);
    }

    #[test]
    fn keys_are_heard_only_when_the_person_wants_them() {
        use eframe::egui::Modifiers;
        let heard = |typing: Option<&str>, modifiers: Modifiers| {
            PLAYED.with(|played| played.borrow_mut().clear());
            look::choose(look::Choice { typing: typing.map(str::to_owned), ..Default::default() });
            let key = |pressed| Event::Key { key: Key::Space, physical_key: None, pressed, repeat: false, modifiers };
            let mut input = InputState::default();
            input.events = vec![key(true), key(false)];
            hear_keys(&input);
            PLAYED.with(|played| played.borrow().len())
        };
        assert_eq!(heard(Some("cream"), Modifiers::NONE), 2);
        assert_eq!(heard(Some("cream"), Modifiers::COMMAND), 0, "a shortcut types nothing");
        assert_eq!(heard(None, Modifiers::NONE), 0);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn every_switch_can_be_read_and_each_of_its_sounds_begins_at_once() {
        for (id, _, _, lacks) in SWITCHES {
            let all = machine::read(id);
            assert_eq!(all.len(), 12, "{id}");
            for (slot, heard) in all.iter().enumerate().filter(|(slot, _)| !lacks.contains(slot)) {
                let rate = heard.rate.get() as f32;
                assert!(heard.samples.len() as f32 > 0.2 * rate, "{id} {slot}");
                let begins = heard.samples.iter().position(|it| it.abs() > 0.02).map(|it| it as f32 / rate);
                assert!(begins.is_some_and(|it| it < 0.06), "{id} {slot}: {begins:?}");
            }
        }
        let chime = machine::chime(&[(0.0, 659.3), (0.13, 987.8)]);
        assert!(chime.samples.iter().all(|it| it.abs() <= 1.0) && chime.samples[0] == 0.0);
    }
}
