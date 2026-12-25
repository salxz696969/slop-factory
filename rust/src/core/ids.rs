//! Ids of the records of a thread, made as `idAllocator` makes them, so that both servers name
//! the same thing in the same way.

use std::fmt::Write;

/// Encodes a part of an id as `encodeURIComponent` does.
pub fn part(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte.into());
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// A short random name, as `nanoid` makes them.
pub fn short() -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    crate::time::random::<22>()
        .iter()
        .map(|byte| char::from(LETTERS[usize::from(byte & 63)]))
        .collect()
}

pub fn run(thread: &str, ordinal: i64) -> String {
    format!("run:thread:{}:ordinal:{ordinal}", part(thread))
}

pub fn native(kind: &str, driver: &str, what: &str, native_id: &str) -> String {
    format!("{kind}:provider:{driver}:{what}:{}", part(native_id))
}

/// The id of a record of an item an agent named, such as a tool call or a message.
pub fn item(kind: &str, driver: &str, native_id: &str) -> String {
    native(kind, driver, "native-item", native_id)
}

pub fn provider_turn(driver: &str, native_id: &str) -> String {
    native("provider-turn", driver, "native-turn", native_id)
}

pub fn message_item(message: &str) -> String {
    format!("turn-item:message:{}", part(message))
}

pub fn signal(run: &str, name: &str) -> String {
    format!("turn-item:run:{}:signal:{name}", part(run))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_things_as_the_original_does() {
        assert_eq!(run("a", 2), "run:thread:a:ordinal:2");
        assert_eq!(
            item("node", "codex", "[\"a\",0]"),
            "node:provider:codex:native-item:%5B%22a%22%2C0%5D"
        );
        assert_eq!(
            signal("run:thread:a:ordinal:1", "interrupt-request"),
            "turn-item:run:run%3Athread%3Aa%3Aordinal%3A1:signal:interrupt-request"
        );
        assert_eq!(short().len(), 22);
    }
}
