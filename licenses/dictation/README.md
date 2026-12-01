# Local dictation components (Windows)

From 0.4.2 Sylvia GM's speech worker is part of the Rust owner (`sylvia-gm-owner.exe
--dictation-worker`). It reproduces faster-whisper 1.2.1's transcription and loads these native
files, unchanged from the wheels the earlier Python build shipped, from the `resources/native`
folder beside the owner. The owner checks each file's SHA-256 before it loads any of them.

| File | From | Licence |
| --- | --- | --- |
| `ctranslate2.dll` | CTranslate2 4.8.3 (with Intel oneMKL and oneDNN 3.1.1 inside) | MIT (CTRANSLATE2-MIT.txt); oneMKL: Intel Simplified Software License; oneDNN: Apache-2.0 |
| `libiomp5md.dll` | Intel OpenMP runtime 2025.3.0, as the CTranslate2 wheel ships it | Intel End User License Agreement for Developer Tools |
| `onnxruntime.dll`, `onnxruntime_providers_shared.dll` | ONNX Runtime 1.31.0 | MIT, with its third-party notices |
| `libscipy_openblas64_-ed4f167a5330424524f45258e7ca2c8d.dll` | OpenBLAS from the NumPy 2.5.4 wheel | BSD-3-Clause, with LAPACK and the GCC runtime library exception |
| `swresample-6.dll`, `avutil-60.dll` | FFmpeg 8.1.2, the project's LGPL build (PYAV-LGPL-BUILD.json records it) | LGPL-2.1-or-later (FFMPEG-LGPLv2.1.txt) |
| `silero_vad_v6.onnx` | faster-whisper 1.2.1's Silero VAD v6 graph | MIT (Silero Team, in FASTER-WHISPER-MIT.txt) |

The full licence texts of all of them are in `dependency-notices.txt`, part 2. The transcription
model, `Systran/faster-whisper-base` revision `ebe41f70d5b6dfa9166e2c581c45c9c0cfc57b66`
(about 148 MB, OpenAI's Whisper MIT licence in WHISPER-MIT.txt), is downloaded after the player
turns dictation on; its files are checked against fixed sizes and SHA-256 values before loading.
The decoding options and silence filter follow Nous Research's Hermes Agent
(`tools/transcription_local.py` at `0b10b9f8155a7ecadd8c540b87712c791b5c8ac9`, HERMES-MIT.txt).

Microphone capture uses the `cpal` crate (its notice is with the other crates). PortAudio,
sounddevice and PyAV are no longer used; the Linux build has no local dictation.

Upstream sources:

- https://github.com/SYSTRAN/faster-whisper/tree/v1.2.1
- https://github.com/OpenNMT/CTranslate2/tree/v4.8.3
- https://github.com/microsoft/onnxruntime/tree/v1.31.0
- https://huggingface.co/Systran/faster-whisper-base/tree/ebe41f70d5b6dfa9166e2c581c45c9c0cfc57b66
- https://github.com/NousResearch/hermes-agent/blob/0b10b9f8155a7ecadd8c540b87712c791b5c8ac9/tools/transcription_local.py
- https://ffmpeg.org/legal.html
