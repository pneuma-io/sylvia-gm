# FFmpeg source and using a modified build

The Windows speech runtime loads two shared FFmpeg 8.1.2 libraries, `swresample-6.dll` and
`avutil-60.dll`, under LGPL-2.1-or-later. They were built from the unmodified official source
with GPL, nonfree, version-3 and auto-detected external components disabled;
`PYAV-LGPL-BUILD.json` records the configuration, the compiler and each library's SHA-256.

Each release offers `DICTATION-CODEC-SOURCE.zip` beside its downloads. It holds the exact FFmpeg
source archive and the Windows build recipe (unchanged since v0.3.0-alpha.2, which first
published it: https://github.com/pneuma-io/sylvia-gm/releases/tag/v0.3.0-alpha.2). The supplement
also carries PyAV material that only the Python build before 0.4.2 used. The FFmpeg source is
also at:

https://ffmpeg.org/releases/ffmpeg-8.1.2.tar.xz

SHA256: `464beb5e7bf0c311e68b45ae2f04e9cc2af88851abb4082231742a74d97b524c`.

To use a modified, ABI-compatible FFmpeg build with Sylvia:

1. Extract the matching application source archive (`sylvia-gm-<version>-source-<commit>.zip`)
   and the codec supplement into new working folders. Keep existing installations and personal
   data separate.
2. Build FFmpeg with the supplement's recipe and your changes. Keep the two DLL names and their
   public ABI.
3. The owner checks each speech library's SHA-256 before loading it, so a different DLL is
   refused until the owner knows it. Replace the two hashes in
   `crates/sylvia-owner/src/dictation/speech.rs` with your DLLs' and rebuild the owner as
   `docs/rust-port/release-build.md` describes (`cargo build --release -p sylvia-owner --features
   dictation` is the core of it). The check guards against a damaged or substituted download;
   it is not a restriction on replacing the LGPL libraries.
4. Put the rebuilt `sylvia-gm-owner.exe` and your two DLLs (in `resources
ative`) into a
   separate copy of the application, such as an extracted portable ZIP, and check that dictation
   starts. Label the result as modified: the official checksums no longer apply.

See LGPL 2.1 sections 5 and 6 for the applicable terms, including library modification and
reverse engineering for debugging such modifications. No additional first-party licence grant
or general legal clearance is asserted.
