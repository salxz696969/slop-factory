//! Keep reply text out of process arguments and off the network.
use eframe::egui;
use std::io::Write;
use std::process::{Child, Command, Stdio};

const SCRIPT: &str = r#"
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Speech
[Console]::InputEncoding=[System.Text.UTF8Encoding]::new($false)
$text=[Security.SecurityElement]::Escape([Console]::In.ReadToEnd())
$s=New-Object System.Speech.Synthesis.SpeechSynthesizer
try {
    $s.SelectVoiceByHints([System.Speech.Synthesis.VoiceGender]::Female)
    $s.SpeakSsml("<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'><prosody pitch='+9%' rate='+12%'>$text</prosody></speak>")
} finally { $s.Dispose() }
"#;

#[derive(Default)]
pub struct Speech(Option<(String, Child)>);

impl Speech {
    pub fn playing(&self, id: &str) -> bool {
        self.0.as_ref().is_some_and(|(key, _)| key == id)
    }

    pub fn toggle(&mut self, id: &str, text: &str) -> std::io::Result<()> {
        let stop = self.playing(id);
        self.stop();
        if stop {
            return Ok(());
        }
        let mut command = Command::new("powershell.exe");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut pipe = child.stdin.take().expect("piped input");
        let words = text.replace("**", "").replace('`', "");
        std::thread::spawn(move || {
            let _ = pipe.write_all(words.as_bytes());
        });
        self.0 = Some((id.to_owned(), child));
        Ok(())
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        let Some((_, child)) = &mut self.0 else { return true };
        match child.try_wait() {
            Ok(None) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
                true
            }
            Ok(Some(status)) => {
                self.0 = None;
                status.success()
            }
            Err(_) => {
                self.stop();
                false
            }
        }
    }

    fn stop(&mut self) {
        if let Some((_, mut child)) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Speech {
    fn drop(&mut self) {
        self.stop();
    }
}
