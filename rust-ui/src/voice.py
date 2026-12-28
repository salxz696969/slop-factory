"""Local Kokoro renderer. Install beside the models and the Scripts folder."""
import base64
import io
import sys
from pathlib import Path

import onnxruntime as ort
import soundfile
from kokoro_onnx import Kokoro

root = Path(__file__).resolve().parent
opts = ort.SessionOptions()
opts.intra_op_num_threads = 2
opts.inter_op_num_threads = 1
session = ort.InferenceSession(str(root / "kokoro-v1.0.int8.onnx"), opts, providers=["CPUExecutionProvider"])
voice = Kokoro.from_session(session, str(root / "voices-v1.0.bin"))
words = sys.stdin.buffer.read().decode("utf-8-sig").strip()
samples, rate = voice.create(words, voice="af_bella", speed=1.06, lang="en-us")
audio = io.BytesIO()
soundfile.write(audio, samples, rate, format="WAV")
sys.stdout.buffer.write(base64.b64encode(audio.getvalue()))
