//! Writes down what a person says, with the recognition of macOS itself. The sound never leaves the Mac.

use crate::mac::ns;
use block2::RcBlock;
use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2_avf_audio::{AVAudioEngine, AVAudioPCMBuffer, AVAudioTime};
use objc2_foundation::{NSBundle, NSError};
use objc2_speech::{
    SFSpeechAudioBufferRecognitionRequest, SFSpeechRecognitionResult, SFSpeechRecognitionTask, SFSpeechRecognizer,
    SFSpeechRecognizerAuthorizationStatus,
};
use std::panic::AssertUnwindSafe;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

/// How long the last words may take once the person stopped.
const LAST_WORDS: Duration = Duration::from_millis(1500);
const REFUSED: &str =
    "Slop Factory may not listen yet. Allow Microphone and Speech Recognition in System Settings, Privacy & Security.";

pub enum Heard {
    /// All words since the last ones that were complete.
    Words {
        text: String,
        complete: bool,
    },
    Failed(String),
    Ended,
}

type Tell = Arc<dyn Fn(Heard) + Send + Sync>;

/// It listens as long as this is there.
pub struct Ears(#[allow(dead_code, reason = "its end is what the thread waits for")] Sender<()>);

/// Begins to listen. macOS asks the person the first time.
pub fn listen(tell: impl Fn(Heard) + Send + Sync + 'static) -> Ears {
    let (held, stops) = mpsc::channel();
    let tell: Tell = Arc::new(tell);
    std::thread::spawn(move || {
        // A microphone that goes away while it is set up can throw.
        let heard = objc2::exception::catch(AssertUnwindSafe(|| hear(&tell, &stops)));
        match heard {
            Ok(Ok(())) => {}
            Ok(Err(problem)) => tell(Heard::Failed(problem)),
            Err(_) => tell(Heard::Failed("The microphone could not be used.".into())),
        }
        tell(Heard::Ended);
    });
    Ears(held)
}

/// macOS ends a program that asks without saying why, and only the app bundle says it.
fn may_ask() -> bool {
    let key = ns("NSSpeechRecognitionUsageDescription");
    NSBundle::mainBundle().objectForInfoDictionaryKey(&key).is_some()
}

fn is_allowed() -> bool {
    let (send, answered) = mpsc::channel();
    let answer = RcBlock::new(move |status: SFSpeechRecognizerAuthorizationStatus| {
        let _ = send.send(status == SFSpeechRecognizerAuthorizationStatus::Authorized);
    });
    // SAFETY: the block lives until it was called, which macOS sees to, and it only sends a word.
    unsafe { SFSpeechRecognizer::requestAuthorization(&answer) };
    answered.recv().unwrap_or(false)
}

fn hear(tell: &Tell, stops: &Receiver<()>) -> Result<(), String> {
    if !may_ask() {
        return Err("Voice typing works in the app that is in Applications.".into());
    }
    if !is_allowed() {
        return Err(REFUSED.into());
    }
    // SAFETY: objects of our own, used by this thread. What macOS calls from others only adds sound and sends words.
    unsafe {
        let recognizer = SFSpeechRecognizer::init(SFSpeechRecognizer::alloc())
            .filter(|recognizer| recognizer.supportsOnDeviceRecognition())
            .ok_or("This Mac cannot write your language by itself. Turn on Dictation in System Settings, Keyboard.")?;
        let request = SFSpeechAudioBufferRecognitionRequest::new();
        request.setRequiresOnDeviceRecognition(true);
        request.setShouldReportPartialResults(true);
        if objc2::available!(macos = 13.0) {
            request.setAddsPunctuation(true);
        }
        let engine = AVAudioEngine::new();
        let input = engine.inputNode();
        if input.outputFormatForBus(0).sampleRate() <= 0.0 {
            return Err("There is no microphone.".into());
        }
        let sound = request.clone();
        let tap = RcBlock::new(move |buffer: NonNull<AVAudioPCMBuffer>, _: NonNull<AVAudioTime>| {
            sound.appendAudioPCMBuffer(buffer.as_ref());
        });
        input.installTapOnBus_bufferSize_format_block(0, 2048, None, RcBlock::as_ptr(&tap));
        engine.prepare();
        let started = engine.startAndReturnError();
        started.map_err(|error| format!("The microphone could not be used: {}", error.localizedDescription()))?;

        let (done, ended) = mpsc::channel();
        let task = follow(&recognizer, &request, tell.clone(), done);
        // Until the person stops, or macOS does.
        let mut over = false;
        while !over && matches!(stops.recv_timeout(Duration::from_millis(100)), Err(mpsc::RecvTimeoutError::Timeout)) {
            over = ended.try_recv().is_ok();
        }
        engine.stop();
        input.removeTapOnBus(0);
        request.endAudio();
        if !over {
            let _ = ended.recv_timeout(LAST_WORDS);
        }
        task.cancel();
    }
    Ok(())
}

/// Hands on the words as they come, and says in `done` that no more will.
///
/// # Safety
/// The request must be new.
unsafe fn follow(
    recognizer: &SFSpeechRecognizer,
    request: &SFSpeechAudioBufferRecognitionRequest,
    tell: Tell,
    done: Sender<()>,
) -> Retained<SFSpeechRecognitionTask> {
    let hears = RcBlock::new(move |result: *mut SFSpeechRecognitionResult, error: *mut NSError| {
        // SAFETY: macOS gives objects that live as long as this call, or nothing.
        let (result, failed) = unsafe { (result.as_ref(), !error.is_null()) };
        let mut last = failed;
        if let Some(result) = result {
            // SAFETY: plain questions to that object.
            let (text, complete) = unsafe {
                last |= result.isFinal();
                (result.bestTranscription().formattedString(), result.speechRecognitionMetadata().is_some())
            };
            tell(Heard::Words { text: text.to_string(), complete: complete || last });
        }
        if last {
            let _ = done.send(());
        }
    });
    // SAFETY: the task keeps the block for as long as it calls it.
    unsafe { recognizer.recognitionTaskWithRequest_resultHandler(request, &hears) }
}
