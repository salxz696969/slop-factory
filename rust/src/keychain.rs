//! The keychain of macOS, over its own tool. An app that is not signed by a known developer would be asked for a
//! password after every update; the tool is not.

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use std::sync::OnceLock;

/// What the tool finds under a name. `None` also when the person did not allow it.
#[cfg(target_os = "macos")]
pub fn read(service: &str) -> Option<String> {
    let mut command = std::process::Command::new("/usr/bin/security");
    command.args(["find-generic-password", "-s", service, "-w"]);
    let done = command.stdin(std::process::Stdio::null()).output().ok()?;
    let found = String::from_utf8(done.stdout).ok()?;
    let found = found.trim();
    (done.status.success() && !found.is_empty()).then(|| found.to_owned())
}

#[cfg(not(target_os = "macos"))]
pub fn read(_service: &str) -> Option<String> {
    None
}

/// Keeps a word without quotes or spaces. It goes in over the input, because other programs can see arguments.
#[cfg(target_os = "macos")]
fn write(service: &str, word: &str) -> bool {
    use std::io::Write;
    let start = || {
        let mut command = std::process::Command::new("/usr/bin/security");
        command.arg("-i").stdin(std::process::Stdio::piped());
        let mut child = command
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        let line = format!("add-generic-password -U -a slop-factory -s \"{service}\" -w {word}\n");
        if let Some(mut input) = child.stdin.take() {
            input.write_all(line.as_bytes())?;
        }
        child.wait()
    };
    start().is_ok_and(|status| status.success())
}

#[cfg(not(target_os = "macos"))]
fn write(_service: &str, _word: &str) -> bool {
    false
}

const OWN: &str = "Slop Factory";
const SEALED: &str = "keychain:";

static KEY: OnceLock<Option<LessSafeKey>> = OnceLock::new();

fn key_of(hex: &str) -> Option<LessSafeKey> {
    let bytes = bytes_of(hex)?;
    Some(LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, &bytes).ok()?,
    ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn bytes_of(hex: &str) -> Option<Vec<u8>> {
    let byte = |place: usize| u8::from_str_radix(hex.get(place..place + 2)?, 16).ok();
    (0..hex.len()).step_by(2).map(byte).collect()
}

/// From now on `seal` uses a key from the keychain, which is made the first time. Without this call, as in tests and
/// for a window with a folder of its own, nothing touches the keychain.
pub fn use_own_key() {
    // Elsewhere the file itself is closed to others, see `stored.rs` of the window.
    if !cfg!(target_os = "macos") {
        return;
    }
    KEY.get_or_init(|| {
        let known = read(OWN).or_else(|| {
            let new = hex(&crate::time::random::<32>());
            // Read again, so that nothing is sealed with a key that was not kept.
            write(OWN, &new).then(|| read(OWN)).flatten()
        });
        known.as_deref().and_then(key_of)
    });
}

/// A secret as it may stand in a file. `None` when it cannot be sealed, so that it is not written.
pub fn seal(secret: &str) -> Option<String> {
    match KEY.get() {
        None => Some(secret.to_owned()),
        Some(key) => seal_with(key.as_ref()?, secret),
    }
}

/// The secret behind such a text. One that earlier versions wrote as it is comes back as it is.
pub fn unseal(text: &str) -> Option<String> {
    match text.strip_prefix(SEALED) {
        None => Some(text.to_owned()),
        Some(sealed) => unseal_with(KEY.get()?.as_ref()?, sealed),
    }
}

fn seal_with(key: &LessSafeKey, secret: &str) -> Option<String> {
    let nonce = crate::time::random::<NONCE_LEN>();
    let mut text = secret.as_bytes().to_vec();
    let whole = Nonce::assume_unique_for_key(nonce);
    key.seal_in_place_append_tag(whole, Aad::empty(), &mut text)
        .ok()?;
    Some(format!("{SEALED}{}{}", hex(&nonce), hex(&text)))
}

fn unseal_with(key: &LessSafeKey, sealed: &str) -> Option<String> {
    let bytes = bytes_of(sealed)?;
    let (nonce, text) = bytes.split_at_checked(NONCE_LEN)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut text = text.to_vec();
    let open = key.open_in_place(nonce, Aad::empty(), &mut text).ok()?;
    String::from_utf8(open.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_secret_opens_only_with_its_key() {
        let [one, other] = ["11", "22"].map(|byte| key_of(&byte.repeat(32)).unwrap());
        let sealed = seal_with(&one, "t3_session=ខ្មែរ").unwrap();
        assert!(sealed.starts_with(SEALED) && !sealed.contains("session"));
        assert_ne!(sealed, seal_with(&one, "t3_session=ខ្មែរ").unwrap());
        let text = sealed.strip_prefix(SEALED).unwrap();
        assert_eq!(unseal_with(&one, text).as_deref(), Some("t3_session=ខ្មែរ"));
        assert_eq!(unseal_with(&other, text), None);
        assert_eq!(unseal_with(&one, &text[..20]), None);
        // Without a key nothing is lost, and what an earlier version wrote still counts.
        assert_eq!(unseal("plain").as_deref(), Some("plain"));
        assert_eq!(unseal(&sealed), None);
    }
}
