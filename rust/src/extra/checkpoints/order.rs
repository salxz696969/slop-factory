//! Sorts file names as JavaScript's `localeCompare` does: signs, then digits, then letters.
//! Accents, and after them capitals, only decide between names that are otherwise the same.

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const SIGNS: &str = " _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";

pub fn key(name: &str) -> (Vec<u32>, Vec<u32>, Vec<bool>) {
    let (mut letters, mut accents, mut capitals) = (Vec::new(), Vec::new(), Vec::new());
    for character in name.nfd() {
        if is_combining_mark(character) {
            accents.push(letters.len() as u32);
            accents.push(character as u32);
            continue;
        }
        let lower = character.to_lowercase().next().unwrap_or(character);
        letters.push(match SIGNS.find(character) {
            Some(place) => place as u32,
            None => 1000 + lower as u32,
        });
        capitals.push(character.is_uppercase());
    }
    (letters, accents, capitals)
}

#[cfg(test)]
mod tests {
    #[test]
    fn sorts_as_javascript_does() {
        // The order that `localeCompare` gives in Node 26.
        let sorted = [
            "_a", "-a", ".env", "a_b", "a-b", "a.ts", "a/b", "a1", "a10", "a2", "ab", "B", "c",
            "C", "u", "ü", "ünï", "x.log", "日本",
        ];
        let mut names = sorted;
        names.reverse();
        names.sort_by_cached_key(|name| super::key(name));
        assert_eq!(names, sorted);
    }
}
