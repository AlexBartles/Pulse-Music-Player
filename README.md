# Pulse Music Player

A local-file desktop music player written in Rust. Native egui/OpenGL interface. The source has not been compiled.

## Windows quick start

1. Install Rust using https://rustup.rs/ (stable MSVC toolchain).
2. If prompted, install Microsoft Visual Studio Build Tools with the **Desktop development with C++** workload and Windows SDK: https://visualstudio.microsoft.com/visual-cpp-build-tools/.
3. Open a new PowerShell window in this directory.
4. Run `cargo run` (or double-click `run.bat`). The initial build needs internet access to download dependencies.
5. For a release build, run `cargo build --release` (or `build.bat`). The executable is `target\release\pulse-player.exe`.

Use current stable Rust (`rustup update stable`). This project uses pinned versions of eframe, rodio and lofty but does not include a generated Cargo.lock yet; Cargo will generate one on the first build. Keep it for reproducibility.

## Linux (experimental)

On Debian/Ubuntu install `build-essential pkg-config libasound2-dev libgl1-mesa-dev libxkbcommon-dev libwayland-dev libx11-dev libxi-dev libxcursor-dev libxrandr-dev libdbus-1-dev` and ensure an XDG desktop portal is available for file dialogs. Then install Rust and run `cargo run`. macOS: install Xcode Command Line Tools and Rust, then `cargo run`. Neither platform has been tested.

## Using Pulse

- Add folder recursively imports supported audio files; Add files or drag and drop works too. Import adds references, not copies.
- Search by song, artist or album. Artists/Albums provide grouped views.
- Double-click a song or click its play button. Space toggles playback outside text fields.
- Playback follows the full library alphabetically by artist, album, then song (not just the current filter). Shuffle randomly chooses a different track; Repeat One repeats automatically, Repeat All wraps. Previous restarts a track after 3 seconds or uses playback history.
- Drag the seek slider to jump; seeking depends on the codec and file. Some files may not report a duration.
- Album art uses embedded art or conventional cover/folder filenames in the same directory.
- Settings and the library are saved to `%APPDATA%\Pulse\library.json` on Windows (OS config directory on Linux/macOS). Files are never modified or deleted. Clear library only forgets references. Moving files requires clearing/reimporting in this prototype.
- Supports MP3, FLAC, PCM WAV, Vorbis OGG, AAC/M4A, ALAC and AIFF through Symphonia when the underlying codec/container is supported. DRM-protected tracks and Opus are not supported by this configuration.

## Layout

- `src/main.rs` — desktop UI, transport controls, library state and JSON persistence
- `src/audio.rs` — native output and playback controls
- `src/library.rs` — recursive scanning, metadata and artwork

## Known limits / next steps

No playlists, media keys, output-device switching, gapless playback, tag editing, streaming, installer, or tested performance measurements yet. File dialogs and loading artwork may briefly block the UI. Large libraries may benefit from indexing rather than sorting on repaint. A track with an unsupported codec is reported in the status line. No music or external services are included.

## Interface update
Flat charcoal theme, column-based library, and custom vector playback controls. Existing library settings are retained.
