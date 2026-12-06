# Third-party code Sylvia translates

Some of Sylvia's Rust code follows another project's algorithm or source closely enough to be a
translation of it, not only a reimplementation of its behaviour. Those translations carry the
original licence. This file lists each one; the release's dependency notices
(`dependency-notices.txt`, written by `cargo xtask notices write` from
`licenses/third-party/components.json`) include each licence text.

A pull request that translates third-party code adds its row here, with the upstream version it
read and the Rust files that hold the translation. Behaviour reproduced only from observation,
without reading or following the source, does not need a row. Prefer a maintained crate to a new
translation: the architecture clean-up (#624 to #636) replaced most of the port's copies of
Python internals with crates, listed under "Translations replaced by crates" below.

| Rust code | Translates | Upstream version | Licence | Added by |
| --- | --- | --- | --- | --- |
| `sylvia-base/src/json/` (`text.rs`, `locate.rs`) | CPython's JSON encoder rules and float `repr` (`Lib/json/encoder.py`, `Python/dtoa.c` behaviour), which keep canonical JSON's bytes, and where its decoder finds the first error and how `JSONDecodeError` words it (`Modules/_json.c` scanner, `Lib/json/decoder.py`), which the model and authors are shown. Reading values is `serde_json` | CPython 3.12.11 | PSF License Version 2 | manager; #624 |
| `sylvia-base/src/text/` (`int_parse.rs`, `float_parse.rs`, `digit_table.rs`, `repr.rs`) | CPython's `int()` and `float()` string parsing (any script's decimal digits) and `repr` quoting (`Objects/longobject.c`, `Objects/floatobject.c`, `Python/pystrtod.c`, `Objects/unicodeobject.c`). Case folding, identifiers, letters and printability are `std`, `caseless` and `unicode-ident` since #629 | CPython 3.12.11 | PSF License Version 2 | lanes 1 and 2; #629 |
| `sylvia-engine/src/dice_stream.rs` | CPython's `random.Random` seeding of an integer (`random_seed` in `Modules/_randommodule.c`) and its draws (`getrandbits`, `_randbelow_with_getrandbits`, `randrange`, `choice`, `shuffle` in `Lib/random.py`), so seeded dice repeat 0.4.1's. MT19937 itself is the `rand_mt` crate since #626 | CPython 3.12.11 | PSF License Version 2 | lane 2; #626 |
| `sylvia-engine/src/json_sum.rs` | CPython's builtin `sum()` (`builtin_sum_impl` in `Python/bltinmodule.c`: the integer and Neumaier-compensated float paths; one 64-bit bound on every platform since #629) | CPython 3.12.11 | PSF License Version 2 | lane 2 |
| `sylvia-engine/src/float_math.rs` (`hypot`, `dist`) | CPython's `math.hypot` and `math.dist` (`vector_norm` in `Modules/mathmodule.c`): scaling, exact squares with `fma`, compensated sum and the Newton correction, so distances round as 0.4.1's did | CPython 3.12.11 | PSF License Version 2 | lane 2 |
| `sylvia-engine/src/expr/ops.rs`, `sylvia-engine/src/expr/compare.rs` | CPython's float `//`, `%` and `**` (`_float_div_mod`, `float_rem`, `float_pow` in `Objects/floatobject.c`) and `list.sort`'s `count_run` and `binarysort` (`Objects/listobject.c`) | CPython 3.12.11 | PSF License Version 2 | lane 2 |
| `sylvia-domain/src/content/schema.rs` | `jsonschema`'s Draft 2020-12 validation order and messages | jsonschema 4.26 | MIT | lane 1 |
| `sylvia-domain/src/package_archive/zipfile.rs` | CPython's `zipfile` read path (`Lib/zipfile/__init__.py`: end-of-central-directory search, central directory, extra fields, local headers, `ZipExtFile` reads and CRC checks, and their messages) | CPython 3.12.11 | PSF License Version 2 | lane 1 |
| `sylvia-domain/src/package_archive/zipfile_write.rs` | CPython's `zipfile` write path for seekable output (`ZipFile(..., 'w')`, `writestr`, `ZipInfo.FileHeader`, `_write_end_record`, `_get_compressor`'s DEFLATE parameters; and `StreamingZipWriter`: stored members streamed through `ZipFile.open(info, "w")` with the header rewrite on close, and `_write_end_record`'s zip64 central-directory extras and zip64 end records) | CPython 3.12.11 | PSF License Version 2 | lane 1; streaming writer lane 3 (#376) |
| `libz-sys` (dependency, `static`: builds madler zlib from source; used through flate2's `zlib` backend) | zlib's DEFLATE and INFLATE, compiled as C, not translated | zlib 1.3.1 (libz-sys 1.1.24) | zlib License | lane 1 |
| `sylvia-base/src/yaml/` (`compose.rs`, `construct.rs`, `emit.rs`, `error.rs`, `value.rs`) | PyYAML's composer, resolver, `SafeConstructor`, `SafeRepresenter`, serializer and emitter (`lib/yaml/*.py`). Reading and parsing are libyaml's, through the `libyaml-safer` crate, since #625 | PyYAML 6.0.3 | MIT | lane 4; #625 |
| `sylvia-provider/src/sse.rs`, `openai_compat.rs`, `chat.rs`, `chat_models.rs` | The OpenAI Python SDK's SSE decoder (`_streaming.py`), request assembly (`_base_client.py`, `_utils/_json.py`) and `construct` model reading (`_models.py`) | openai 2.53.0 | Apache-2.0 | lane 4 |
| `sylvia-provider/src/proxy.rs` | `urllib.request.getproxies_environment` and the registry parsing of `getproxies_registry` (`Lib/urllib/request.py`), and `Reg2Py` with `countStrings`/`fixupMultiSZ` for the value types `sylvia_base::winreg` leaves to its callers (`PC/winreg.c`); httpx's `get_environment_proxies`, `URLPattern` and its priority order (`httpx/_utils.py`) | CPython 3.12.11; httpx 0.28.1 | PSF License Version 2; BSD-3-Clause | lane 4 |
| `sylvia-provider/src/net.rs` | httpx's response header decoding (`httpx/_models.py`, `Headers`) and its client timing defaults | httpx 0.28.1 | BSD-3-Clause | lane 4 |
| `sylvia-provider/src/config/host_browser/mod.rs` (`posix_normpath`) | CPython's `posixpath.normpath` (`Lib/posixpath.py`, `_path_normpath` in `Python/fileutils.c`) | CPython 3.12.11 | PSF License Version 2 | lane 4 |
| `sylvia-store/src/launch.rs` (`py_fromhex`) | CPython's `bytes.fromhex` (`Objects/bytesobject.c`, `_PyBytes_FromHex`): whitespace skipped before each pair | CPython 3.12.11 | PSF License Version 2 | lane 3 |
| `sylvia-store/src/safe_file/linux.rs` (`normpath`, `abspath`) | CPython's `posixpath.normpath` and `posixpath.abspath` (`Lib/posixpath.py`) | CPython 3.12.11 | PSF License Version 2 | lane 3 |
| `sylvia-store/src/sessions.rs` (`is_reserved_windows_name`) | CPython's `PureWindowsPath.is_reserved` and `_WIN_RESERVED_NAMES` (`Lib/pathlib.py`) | CPython 3.12.11 | PSF License Version 2 | lane 3 |
| `sylvia-owner/src/desktop_update/manifest.rs` (`b64decode_strict`) | CPython's `binascii.a2b_base64` in strict mode, as `base64.b64decode(..., validate=True)` calls it (`Modules/binascii.c`) | CPython 3.12.11 | PSF License Version 2 | lane 5 |
| `sylvia-owner/src/desktop_update/windows.rs` (`disk_free`, `dirname_wide`) | CPython's `os__getdiskusage_impl` and `_dirnameW` (`Modules/posixmodule.c`), as `shutil.disk_usage` calls them | CPython 3.12.11 | PSF License Version 2 | lane 5 |
| `sylvia-base/src/winreg.rs` (`sz_units`, `dword`, `Key::query_raw`) | CPython's `winreg.QueryValueEx` and `Reg2Py` for `REG_SZ` (`PC/winreg.c`): the size query, the doubling read and the cut at the first NUL | CPython 3.12 (source read from the 3.12 branch; vectors from 3.12.11) | PSF License Version 2 | lane 5 |
| `sylvia-owner/src/desktop_update/installed.rs` (`list2cmdline`) | CPython's `subprocess.list2cmdline` (`Lib/subprocess.py`) | CPython 3.12.11 | PSF License Version 2 | lane 5 |
| `sylvia-owner/src/webui/file_response.rs` (`prepare`, `etags`, `etag_match`, `http_range`) | aiohttp's `FileResponse.prepare`, `_make_response`, `_prepare_open_file` and `_etag_match` (`web_fileresponse.py`), the request's `if_match`, `_etag_values` and `http_range` (`web_request.py`) and `LIST_QUOTED_ETAG_RE` (`helpers.py`) | aiohttp 3.14.3 | Apache License 2.0 | lane 5 |
| `sylvia-owner/src/webui/file_response.rs` (`parsedate`) | CPython's `email._parseaddr._parsedate_tz` (`Lib/email/_parseaddr.py`), as `email.utils.parsedate` and aiohttp's `parse_http_date` call it | CPython 3.12.11 | PSF License Version 2 | lane 5 |
| `sylvia-owner/src/dictation/features.rs` (`RealFft`, `SinCos`, `radf4`, `radf5`) | pocketfft's real transform: `rfftp` (`factorize`, `comp_twiddle`, `exec`, `radf4`, `radf5`) and `sincos_2pibyn` (`pocketfft_hdronly.h`), and NumPy's half-complex unpacking (`rfft_impl` in `numpy/fft/_pocketfft_umath.cpp`) | pocketfft C++ at NumPy 2.5.4's submodule `33ae5dc`; NumPy 2.5.4 | BSD-3-Clause (pocketfft: Max-Planck-Society; NumPy) | lane 5 |
| `sylvia-owner/src/dictation/features.rs` (`hann_window`, `mel_filters`, `linspace`, `pad_reflect`, `cabs`) | NumPy's `hanning`, `linspace`, `pad(mode="reflect")` (`_set_reflect_both`) and the SIMD complex `absolute` (`loops_unary_complex.dispatch.c.src`) | NumPy 2.5.4 | BSD-3-Clause | lane 5 |
| `sylvia-owner/src/dictation/features.rs` (`log_mel`), `sylvia-owner/src/dictation/audio.rs` | faster-whisper's `FeatureExtractor` (`feature_extractor.py`) and `decode_audio`, `_group_frames` (`audio.py`) | faster-whisper 1.2.1 | MIT | lane 5 |
| `sylvia-owner/src/dictation/whisper.rs`, `sylvia-owner/src/dictation/vad.rs` | faster-whisper's `WhisperModel.transcribe`, `generate_segments`, `generate_with_fallback`, `_split_segments_by_timestamps`, `detect_language`, `restore_speech_timestamps` and `SpeechTimestampsMap` (`transcribe.py`), `Tokenizer`, `non_speech_tokens` and `get_suppressed_tokens` (`tokenizer.py`), `SileroVADModel`, `get_speech_timestamps` and `collect_chunks` (`vad.py`), for the options the worker sets | faster-whisper 1.2.1 | MIT | lane 5 |

### Kept on purpose in 0.4.2 (#636)

- **`zipfile` (read and write).** A package archive's bytes are what its hash is taken over, and
  a portable export's bytes are what its receipt records, so the writer must keep 0.4.1's exact
  bytes; the reader's refusals are shown to players and authors. Replacing either with a crate
  needs its own byte-compatibility check across every shipped and recorded archive, which is
  follow-up #730, not 0.4.2 work.
- **`webui/file_response.rs`.** The browser host's downloads: strong ETags, `Last-Modified`,
  conditional requests and single byte ranges. It is ordinary HTTP behaviour on `hyper`, which
  has no file-serving layer; the alternative (`tower-http`'s `ServeFile` on an `http-body`
  adapter) would add a dependency stack to replace 495 well-tested lines with no player-visible
  gain. Kept, with no follow-up.

### Translations replaced by crates (#624 to #629)

Each crate's own licence is in the dependency notices with every other crate.

| Was | Now | Crate and version | Licence |
| --- | --- | --- | --- |
| CPython's JSON decoder (`pyjson`) | reading values | `serde_json` 1.0.154 | MIT OR Apache-2.0 |
| CPython's MT19937 (`pyrandom`) | the dice stream's generator | `rand_mt` 6.1.0 | MIT OR Apache-2.0 |
| PyYAML's reader, scanner and parser, and libyaml's (`pyyaml/scanner*.rs`, `parser*.rs`) | YAML events | `libyaml-safer` 0.3.0, itself a translation of libyaml 0.2.5, whose licence the notices keep | MIT |
| CPython's Unicode 15.0 tables in `pystr` | case folding; identifiers | `caseless` 0.2.2; `unicode-ident` 1.0.27 | MIT; (MIT OR Apache-2.0) AND Unicode-3.0 |
| CPython's `binascii` (`pybase64`) | base64 | `base64` 0.22.1 | MIT OR Apache-2.0 |
| CPython's `re` templates and case tables (`pyre`) | case-insensitive search | `regex` 1.13.2 | MIT OR Apache-2.0 |
| CPython's `urllib.parse` and `ipaddress` (`pyurl`), `httpx.URL` (`httpx_url.rs`), `urllib.request` (`sylvia-owner/src/urllib`) | URL checks; HTTPS downloads | `url` 2.5.9; `reqwest` | MIT OR Apache-2.0 |
| CPython's `datetime` formatting (`pydatetime`) and `%g` (`pyfmt`) | timestamps; numbers in provider text | `time` 0.3.55; `std` | MIT OR Apache-2.0 |

Not a translation, but a notice the release needs: the TLS trust roots of the provider HTTP client are the `webpki-roots` crate (1.0, CDLA-Permissive-2.0), Mozilla's CA bundle, as httpx uses `certifi`'s copy of the same bundle. `SSL_CERT_FILE` and `SSL_CERT_DIR` replace it, as they do for httpx.

Also not a translation: the Builder's PDF sources are read by `pdf-extract` on `lopdf`
(`sylvia-store/src/builder_source_ingest.rs`, lane 3), where Python uses `pypdf`. The release's
notices must carry these crates, all pure Rust, new to `Cargo.lock` with them and pinned there:
`pdf-extract` 0.12.1 (MIT), `lopdf` 0.42.0 (MIT), `adobe-cmap-parser` 0.4.1 (MIT), `cff-parser`
0.2.0 (MIT OR Apache-2.0), `type1-encoding-parser` 0.1.1 (MIT), `postscript` 0.14.1 (Apache-2.0 OR
MIT), `euclid` 0.20.14 (MIT OR Apache-2.0), `ttf-parser` 0.25.1 (MIT OR Apache-2.0), `nom` 8.0.0
(MIT), `pom` 1.1.0 (MIT), `rangemap` 1.9.0 (MIT OR Apache-2.0), `weezl` 0.1.12 (MIT OR Apache-2.0),
`unicode-bidi` 0.3.18 (MIT OR Apache-2.0), `unicode-properties` 0.1.5 ((MIT OR Apache-2.0) AND
Unicode-3.0), `stringprep` 0.1.5 (MIT OR Apache-2.0), `md-5` 0.10.6 (MIT OR Apache-2.0), `cbc` 0.1.2
(MIT OR Apache-2.0), `ecb` 0.1.2 (MIT) and `block-padding` 0.3.3 (MIT OR Apache-2.0). The
decryption crates come with `lopdf` unconditionally; Sylvia refuses every encrypted PDF. `lopdf`'s
`flate2` is the workspace's, on the zlib backend already listed above, so no C code is added.

## Native libraries the Rust build loads

Not translations: the Rust owner loads these libraries, the same files the Python build ships,
so its results are theirs. Packaging must ship each one beside `sylvia-gm-owner` with its
licence notice, and the hash pins the file the vectors were recorded with.

| Library | Loaded by | File and SHA-256 | Version | Licence | Added by |
| --- | --- | --- | --- | --- | --- |
| OpenBLAS (NumPy's scipy-openblas, ILP64) | `sylvia-owner/src/dictation/openblas/windows.rs` | `libscipy_openblas64_-ed4f167a5330424524f45258e7ca2c8d.dll`, `ed4f167a5330424524f45258e7ca2c8d7f03c0cba1f30ee4985553ac1f88ecf8` (from the NumPy 2.5.4 wheel in `uv.lock`) | OpenBLAS 0.3.34.106.0 | BSD-3-Clause | lane 5 |
| libswresample, libavutil (FFmpeg) | `sylvia-owner/src/dictation/swresample/windows.rs` | `swresample-6.dll`, `3d950dfb94a55fc3b25fdd55ea4c49aa0361506d0c304d2615d3fa49a21634ad`; `avutil-60.dll`, `4afe3a74c43b9860d64ebdbdaef30b8758d907a1d3128ff8fc0e28d3b7227008` (the project's MSVC LGPL build, `licenses/dictation/PYAV-LGPL-BUILD.json`) | FFmpeg 8.1.2 | LGPL-2.1-or-later (source offer as for the PyAV build) | lane 5 |
| CTranslate2 (with Intel oneMKL and oneDNN 3.1.1 linked statically inside it) | `sylvia-owner/src/dictation/engine.rs` (ct2rs `=0.10.2`'s C++ bridge, linked against an import library generated by `cargo xtask dictation-natives`, delay-loaded) | `ctranslate2.dll`, `ca1127837d032bf8217d0cbcd68e8cef1f93bda3111eff00ced98795d9e51160` (from the ctranslate2 4.8.3 wheel in `uv.lock`) | CTranslate2 4.8.3 | MIT (`licenses/dictation/CTRANSLATE2-MIT.txt`); oneMKL under the Intel Simplified Software License; oneDNN Apache-2.0 | lane 5 |
| Intel OpenMP runtime | loaded by `ctranslate2.dll` | `libiomp5md.dll`, `982233366b0afcda1e0f55a0b134097e35b779613f54ddb69e685e6cd06b755f` (the same wheel) | build 20250910 | Intel Simplified Software License | lane 5 |
| ONNX Runtime | `sylvia-owner/src/dictation/vad.rs` (ort `=2.0.0-rc.15`, `load-dynamic`) | `onnxruntime.dll`, `aa7737cc5c987286f09f6f12304fa786ea697b11b4ca7ab59a027ff4ce343a9c`; `onnxruntime_providers_shared.dll`, `029af27204cff24103c5837a0eb507e4a31ef269116f400c6b25c5457ddc9a32` (from the onnxruntime 1.31.0 wheel in `uv.lock`) | ONNX Runtime 1.31.0 | MIT (with the wheel's third-party notices) | lane 5 |
| Silero VAD v6 (an ONNX model, data) | `sylvia-owner/src/dictation/vad.rs` | `silero_vad_v6.onnx`, `4cbf549b8326f60f80f2536d9eefeb450a9abe83365a098031c89719f1be17d2` (faster-whisper 1.2.1's `assets/`) | Silero VAD v6 | MIT (Silero Team, in `licenses/dictation/FASTER-WHISPER-MIT.txt`) | lane 5 |

Packaging: the Rust worker checks every file above against its hash before it loads any of them
(`dictation::speech::verify`), so packaging copies them unchanged from the locked wheels into the
owner's folder, flat. `ctranslate2.dll` is delay-loaded: an owner without it still starts, and
its dictation answers as a build without the speech runtime.
