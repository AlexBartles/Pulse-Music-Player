# Pulse Music Player

A local-file desktop music player written in Rust. Native egui/OpenGL interface. The source has not been compiled.

## Windows quick start (x86_64)

### Prebuilt executable

Download `pulse-player.exe` from the [latest release](https://github.com/AlexBartles/Pulse-Music-Player/releases/latest), then double-click it or open PowerShell in the download directory:

```powershell
.\pulse-player.exe
```

No Rust installation is required to run the prebuilt executable.

### Build from source

Install stable Rust from https://rustup.rs/ using the MSVC toolchain. Install [Microsoft Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the **Desktop development with C++** workload and Windows SDK.

Open a new PowerShell window in the Pulse source directory:

```powershell
rustup update stable
cargo run
```

For an optimised release build:

```powershell
cargo build --release
.\target\release\pulse-player.exe
```

Alternatively, use `run.bat` or `build.bat`. The initial build requires internet access to download dependencies.

Windows x86_64 builds are provided through GitHub Actions. Pulse supports native Windows media controls (SMTC). The update checker requires `curl.exe`, included with modern Windows versions.

## Linux quick start (x86_64)

### Prebuilt executable

Download `pulse-player` from the [latest release](https://github.com/AlexBartles/Pulse-Music-Player/releases/latest), then open a terminal in the download directory:

```bash
chmod +x pulse-player
./pulse-player
```

### Build from source (Debian/Ubuntu)

Install the build dependencies:

```bash
sudo apt update
sudo apt install build-essential pkg-config libasound2-dev libudev-dev libgl1-mesa-dev \
  libxkbcommon-dev libwayland-dev libx11-dev libxi-dev libxcursor-dev \
  libxrandr-dev libdbus-1-dev libgtk-3-dev libayatana-appindicator3-dev libxdo-dev curl
```

Ensure an XDG desktop portal and a suitable backend for your desktop environment are installed for file dialogs. Install stable Rust from https://rustup.rs/, then open a terminal in the Pulse source directory:

```bash
cargo run
```

For an optimised release build:

```bash
cargo build --release
./target/release/pulse-player
```

Linux x86_64 builds are provided through GitHub Actions. Desktop integration (including MPRIS) may vary by environment. `curl` is required for the update checker. macOS is not currently a release target.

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