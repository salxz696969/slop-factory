//! The voices and the tones of live talk, for the app and for `slop`.

/// Those of the voice engine for a Mac, by their name there. No name is the voice of the Mac itself.
pub const VOICES: [&str; 18] = [
    "azelma", "alba", "anna", "cosette", "eponine", "eve", "fantine", "jane", "mary", "vera", "charles", "george",
    "javert", "jean", "marius", "michael", "paul", "",
];

/// Before the name of a voice that the system itself has, as it stands in the settings.
pub const SYSTEM: &str = "system:";

/// As they stand in the settings.
pub const TONES: [&str; 2] = ["calm", "conversational"];
