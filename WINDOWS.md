# Windows English edition

The Windows release is a portable x64 executable. Its embedded models, speech
formatting, hotkeys, recording paths and stored language preferences come from
[upstream](https://github.com/sefga/dictor-tinyasr/tree/4293fbef9265ba089f2879d9b53a75e7f4cb4954).
English UI labels do not force English recognition. Auto remains the default.

## Reviewing a localization change

Search for Cyrillic with `rg -n '\p{Cyrillic}' src build.rs assets -g '*.rs' -g '*.rc' -g '*.manifest'`.
Review Windows UI modules and shared coordinator, audio, ASR errors, clipboard,
storage, hotkey and updater paths. Follow conditional compilation in shared files.
Keep multilingual test transcripts and filenames, model metadata, language
codes, recognition vocabulary and formatting rules intact. Comments and other
platforms' native UI are outside this audit. Device names, transcripts, paths
and Windows common dialogs may use the user's own language.

Run these checks from a Windows x64 Rust MSVC environment.

```powershell
cargo test --release --locked
cargo build --release --locked
python scripts/check-windows-english.py target/release/dictor.exe
```

The binary check flags runs of four or more Cyrillic letters in UTF-8 and
UTF-16LE. Short labels still require source review. Inspect Settings, the tray,
the overlay and Transcribe audio at the target display scale. Test the language
selector and long status text after changing a label.

## Publishing

The Windows release artifact workflow runs on version tags and manual dispatch.
Use a stable tag matching Cargo's version, such as `v0.4.1`. Publish
`dictor.exe` and its matching `SHA256SUMS.txt` together in the fork's release.
The updater accepts stable release URLs under the fork and checks the downloaded
file against that release's checksum. Do not mix artifacts from separate builds.

## Audio capture and empty transcripts in v0.4.2

Windows can report a discontinuity before the first input packet. Dictor logs that
first signal for diagnosis. A repeated signal, an interruption after input begins,
dropped frames and device or disk failures still produce warnings.

For dictation and imports up to eight seconds long, an empty first pass can
trigger one offline retry with a short trailing pause and greedy decoding.
Auto retries in English. A manually selected language stays fixed. The retry
uses only final words from the model and leaves the original audio untouched.
Silence can still yield no text.

If a recording has no transcript, right-click the tray icon and select
**Transcribe last unfinished recording**. This also finds older recordings with
zero-byte transcripts. To retry a specific file, use **Open recordings folder**
and drag the WAV into **Transcribe audio file…**. You can choose the spoken
language explicitly before dropping the file.
