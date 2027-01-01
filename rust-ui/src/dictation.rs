//! Writing by voice: what a person says appears in the message box while they speak. The system of the computer turns
//! it into words, and the sound goes nowhere else.

use crate::app::App;
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub const COMMAND: &str = "composer.dictate";

#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub enum Heard {
    /// All words since the last ones that were complete.
    Words {
        text: String,
        complete: bool,
    },
    Failed(String),
    Ended,
}

pub struct Dictation {
    /// It listens as long as this is there.
    ears: Option<ears::Ears>,
    news: Receiver<Heard>,
    /// The box that it writes in, what was in it before, and what it wrote there last.
    key: String,
    before: String,
    shown: String,
    said: Said,
}

/// What was said so far. The recognition begins anew after a pause, not always with a word about it.
#[derive(Default)]
struct Said {
    complete: Vec<String>,
    now: String,
}

impl Said {
    fn hear(&mut self, text: &str, complete: bool) {
        let words = |text: &str| text.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>();
        let (old, new) = (words(&self.now), words(text));
        // Words can still be heard differently, but not all of them, and they do not become much fewer.
        let same = old.iter().zip(&new).filter(|(one, other)| one == other).count();
        if old.len() > 3 && new.len() * 2 < old.len() && same == 0 && !new.is_empty() {
            self.complete.push(std::mem::take(&mut self.now));
        }
        if !text.trim().is_empty() {
            self.now = text.trim().to_owned();
        }
        if complete && !self.now.is_empty() {
            self.complete.push(std::mem::take(&mut self.now));
        }
    }

    fn after(&self, before: &str) -> String {
        let mut out = before.to_owned();
        for part in self.complete.iter().chain([&self.now]).filter(|part| !part.is_empty()) {
            if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                out.push(' ');
            }
            out.push_str(part);
        }
        out
    }
}

/// Whether this computer can turn a voice into words by itself.
pub const CAN_HEAR: bool = cfg!(any(windows, target_os = "macos"));

impl App {
    pub fn is_dictating(&self) -> bool {
        self.dictation.as_ref().is_some_and(|it| it.ears.is_some())
    }

    pub fn toggle_dictation(&mut self) {
        if self.is_dictating() {
            return self.end_dictation();
        }
        let (send, news) = mpsc::channel();
        let ctx = self.ctx.clone();
        let ears = ears::listen(move |heard| {
            let _ = send.send(heard);
            ctx.request_repaint();
        });
        self.dictate(ears, news);
    }

    fn dictate(&mut self, ears: ears::Ears, news: Receiver<Heard>) {
        let key = self.box_key();
        let before = self.stored.draft(&key).to_owned();
        let (shown, said) = (before.clone(), Said::default());
        self.dictation = Some(Dictation { ears: Some(ears), news, key, before, shown, said });
    }

    #[cfg(test)]
    pub fn show_dictation(&mut self, on: bool) {
        self.dictation = None;
        if on {
            let (send, news) = mpsc::channel();
            // Nobody ever stops talking in a picture.
            std::mem::forget(send);
            self.dictate(ears::Ears, news);
        }
    }

    /// The last words may still come.
    pub fn end_dictation(&mut self) {
        if let Some(dictation) = &mut self.dictation {
            dictation.ears = None;
        }
    }

    /// Before the box is drawn: writes down what was heard since the last picture.
    pub fn follow_dictation(&mut self) {
        let Some(mut dictation) = self.dictation.take() else { return };
        // A person who goes on typing, sends it or looks at another chat is done with speaking.
        if self.stored.draft(&dictation.key) != dictation.shown || self.box_key() != dictation.key {
            return;
        }
        let mut goes_on = true;
        loop {
            match dictation.news.try_recv() {
                Ok(Heard::Words { text, complete }) => dictation.said.hear(&text, complete),
                Ok(Heard::Failed(problem)) => self.say(problem),
                Ok(Heard::Ended) | Err(TryRecvError::Disconnected) => {
                    goes_on = false;
                    break;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        self.write_down(&mut dictation);
        if goes_on {
            self.dictation = Some(dictation);
        }
    }

    fn write_down(&mut self, dictation: &mut Dictation) {
        let text = dictation.said.after(&dictation.before);
        if text != dictation.shown {
            self.stored.set_draft(&dictation.key, text.clone());
            dictation.shown = text;
            self.composer.focus = true;
        }
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod ears {
    use super::Heard;
    pub use crate::webview::ears::Ears;

    pub fn listen(tell: impl Fn(Heard) + Send + Sync + 'static) -> Ears {
        use crate::webview::ears::Heard as Mac;
        crate::webview::ears::listen(move |heard| {
            tell(match heard {
                Mac::Words { text, complete } => Heard::Words { text, complete },
                Mac::Failed(problem) => Heard::Failed(problem),
                Mac::Ended => Heard::Ended,
            });
        })
    }
}

/// Windows has its older recognition without the internet. Its newer one sends the sound to Microsoft.
#[cfg(all(windows, not(test)))]
mod ears {
    use super::Heard;
    use std::io::{BufRead, BufReader};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};

    pub struct Ears(Child);

    impl Drop for Ears {
        fn drop(&mut self) {
            // Its input ends, so it says the last words and goes.
            drop(self.0.stdin.take());
        }
    }

    pub fn listen(tell: impl Fn(Heard) + Send + Sync + 'static) -> Ears {
        let mut command = Command::new("powershell.exe");
        command.creation_flags(0x0800_0000);
        command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", include_str!("dictation.ps1")]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                tell(Heard::Failed(format!("Voice typing could not start: {error}")));
                tell(Heard::Ended);
                // Something that ends at once stands in for it.
                return Ears(Command::new("cmd.exe").arg("/c").spawn().expect("Windows has cmd.exe"));
            }
        };
        let lines = BufReader::new(child.stdout.take().expect("piped output")).lines();
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                match line.split_once(' ') {
                    Some(("part", text)) => tell(Heard::Words { text: text.into(), complete: false }),
                    Some(("said", text)) => tell(Heard::Words { text: text.into(), complete: true }),
                    Some(("failed", why)) => tell(Heard::Failed(why.into())),
                    _ => {}
                }
            }
            tell(Heard::Ended);
        });
        Ears(child)
    }
}

#[cfg(any(test, not(any(windows, target_os = "macos"))))]
mod ears {
    use super::Heard;

    pub struct Ears;

    pub fn listen(tell: impl Fn(Heard) + Send + Sync + 'static) -> Ears {
        tell(Heard::Failed("Voice typing works on a Mac and on Windows.".into()));
        tell(Heard::Ended);
        Ears
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_begin_anew_after_a_pause_are_added() {
        let mut said = Said::default();
        said.hear("fix", false);
        said.hear("Fix the cart on", false);
        said.hear("Fix the cart on the phone page", false);
        said.hear("Then", false);
        said.hear("Then run the tests.", true);
        said.hear("", true);
        said.hear("Thanks", false);
        assert_eq!(said.after("Hi."), "Hi. Fix the cart on the phone page Then run the tests. Thanks");
        assert_eq!(Said::default().after("Hi"), "Hi");
    }

    #[test]
    fn it_writes_behind_what_was_typed_and_stops_for_the_keyboard() {
        let (mut app, _wire) = crate::app::fake::window();
        let key = app.box_key();
        app.stored.set_draft(&key, "Please".into());
        let (send, news) = mpsc::channel();
        app.dictate(ears::Ears, news);
        assert!(app.is_dictating());
        send.send(Heard::Words { text: "look at this".into(), complete: false }).unwrap();
        app.follow_dictation();
        assert_eq!(app.stored.draft(&key), "Please look at this");
        // The last words come after the button was pressed again.
        app.end_dictation();
        send.send(Heard::Words { text: "look at this file".into(), complete: true }).unwrap();
        app.follow_dictation();
        assert_eq!(app.stored.draft(&key), "Please look at this file");
        app.stored.set_draft(&key, "Please look".into());
        app.follow_dictation();
        assert!(app.dictation.is_none());
        assert_eq!(app.stored.draft(&key), "Please look");

        app.toggle_dictation();
        app.follow_dictation();
        assert!(!app.is_dictating());
        assert!(app.notice.is_some());
    }
}
