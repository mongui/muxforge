# MuxForge

A Windows desktop app to **remux** videos without re-encoding — in the spirit of MKVToolNix, but
built on top of ffmpeg and able to write many containers.

![Track editor](docs/tracks.png)

## Features

- **Tracks** — load a main file, add tracks from other files (drag & drop, command line or the
  *Add tracks…* button), remove and reorder them, and edit language, title, default/forced flags
  and delay (ms). Language and "forced" are guessed from file names such as `Movie.es.forced.srt`.
- **Output containers** — MP4, MKV, AVI, MOV, WebM, MPEG-TS and M4A/M4B. Each track shows whether
  it will be copied, converted or skipped (with the reason) for the chosen container.
- **No re-encoding** — streams are copied (`-c copy`); only cheap text-subtitle conversions are
  done when the container needs them (SRT/ASS → `mov_text` in MP4, `mov_text` → SRT in MKV,
  → WebVTT in WebM).
- **Chapters** — edit, sort, renumber, generate every N minutes, import/export OGM (`.txt`) and
  FFMETADATA.
- **Attachments** — fonts for MKV, cover art for MP4/M4A.
- **Metadata** — title, artist, date, genre, comment… plus iTunes TV tags (show, season, episode).
- **Track extraction** — save any single track to its own file with a suitable extension.
- **Pre-flight checks** — warnings before muxing: missing languages, several default tracks,
  tracks longer than the video, ASS styles that will be lost, chapters out of range…
- **Built-in player** (libmpv) to preview audio/subtitle tracks and try delays live. It shows the
  chapters you are editing as marks on the seek bar, jumps between them, adds a chapter at the
  current position or moves a chapter's start there, and has a full-screen mode.
- **Multilingual UI** — English, Spanish, German, French, Italian, Chinese and Japanese.
- Keyboard shortcuts in the track table: ↑/↓, Shift+↑/↓, Ctrl+A, Del, Alt+↑/↓ to move tracks.

![Built-in player](docs/player.png)

## Requirements

- Windows 10 or later.
- `ffmpeg.exe` and `ffprobe.exe` next to `muxforge.exe` (or in `PATH`).
- Optional: `libmpv-2.dll` next to the executable for the player.

If any of them is missing, MuxForge offers to download the latest build from GitHub
([FFmpeg-Builds](https://github.com/FFmpeg-Builds/FFmpeg-Builds) and
[mpv](https://github.com/mpv-player/mpv)) and extracts only the needed files.

## Portable

MuxForge is fully portable: there is no installer and it writes nothing to the registry or to
`%APPDATA%`. Its only setting (the UI language) lives in `muxforge.ini` in the program folder, and
ffmpeg, ffprobe and libmpv sit right next to the executable. Copy the folder to a USB drive or
another PC and it runs as is; delete the folder to remove it completely.

## Building

Requires Rust 1.85+ (edition 2024).

```bash
cargo build --release          # target/release/muxforge.exe
cargo run -- "C:\path\video.mkv"
cargo test                     # unit tests (no ffmpeg needed)
```

End-to-end tests run real ffmpeg and are ignored by default:

```powershell
$env:MUXFORGE_SAMPLE = "C:\path\sample.mp4"
cargo test -- --ignored --nocapture
```

## License

[MIT](LICENSE)
