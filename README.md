# Pulse Music Player

A local-file desktop music player written in Rust. Native egui/OpenGL interface. Available for Windows and Linux, with local playback, playlists, an equaliser, crossfade and optional Discord Rich Presence.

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

Windows x86_64 builds are provided through GitHub Actions. Pulse supports native Windows media controls (SMTC). The update checker and online artwork lookup require `curl.exe`, included with modern Windows versions.

## Linux quick start (x86_64)

### Prebuilt executable

Download `pulse-player` from the [latest release](https://github.com/AlexBartles/Pulse-Music-Player/releases/latest), then open a terminal in the download directory:

```bash
chmod +x pulse-player
./pulse-player
```

### Wayland and X11/XWayland

Native Wayland is supported and preferred by default on Wayland desktops (`app_id: pulse-player`, parented XDG Desktop Portal file dialogs, native StatusNotifierItem system tray over D-Bus without `libxdo` or GTK3, and background close-to-tray playback with window restoration). X11 remains supported on X11 desktops and can be explicitly selected on Wayland desktops with XWayland installed.

If Pulse has windowing or rendering issues on a particular compositor, try:

```bash
PULSE_FORCE_X11=1 ./pulse-player
```

For a source build, use `PULSE_FORCE_X11=1 cargo run`. The override requires an available X11 display (`DISPLAY`). Both backends are included in the same executable. Note that Wayland protocols do not support client-requested minimise detection or always-on-top window levels, so those two options are disabled when running natively on Wayland.

### Build from source (Debian/Ubuntu)

Install the build dependencies:

```bash
sudo apt update
sudo apt install build-essential pkg-config libasound2-dev libudev-dev libgl1-mesa-dev \
  libxkbcommon-dev libwayland-dev libx11-dev libxi-dev libxcursor-dev \
  libxrandr-dev libdbus-1-dev curl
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

Linux x86_64 builds are provided through GitHub Actions. Desktop integration (including MPRIS) may vary by environment. `curl` is required for the update checker and online artwork lookup. macOS is not currently a release target.

## Using Pulse

- Add folder recursively imports supported audio files; Add files or drag and drop works too. Import adds references, not copies.
- Search by song, artist or album. Artists/Albums provide grouped views.
- Double-click a song or click its play button. Outside text fields: `Space` toggles playback, `M` mutes/unmutes, `Left`/`Right` seeks 5s, `Ctrl+F` focuses search, and `Esc` clears search or navigates back.
- Playback follows the full library alphabetically by artist, album, then song (not just the current filter). Shuffle randomly chooses a different track; Repeat One repeats automatically, Repeat All wraps. Previous restarts a track after 3 seconds or uses playback history.
- Drag the seek slider to jump; seeking depends on the codec and file. Some files may not report a duration.
- Album art uses embedded art or conventional cover/folder filenames in the same directory first. Optional online artwork fills missing covers.
- Create playlists and favourites, manage the playback queue, and view listening statistics and smart playlists (Recently Played, Most Played and Recently Added).
- Use the mini-player, theme and accent settings, and optional system tray controls.

## Audio and integrations

- **Equaliser:** Settings → Audio equaliser. Ten frequency bands, adjustable gain and built-in presets, with automatic headroom reduction.
- **Crossfade:** Settings → Playback transitions. Enable smooth automatic transitions between songs and choose a duration of 1–12 seconds. Manual skips remain immediate.
- **Discord Rich Presence:** Settings → Discord Rich Presence. Enable sharing the current song, artist, album, artwork and playback progress. Requires the Discord desktop client and activity sharing enabled in Discord. No application ID, bot token or account login is needed in Pulse. Updates may take up to 15 seconds during rapid track changes. Pausing clears presence.
- **Online artwork:** Settings → Album artwork → Automatically find missing album artwork. Searches Apple Music, Deezer and MusicBrainz/Cover Art Archive, caches higher-resolution artwork locally and preserves existing local covers. Discord uses the same catalogue lookup and falls back to the Pulse logo if no reliable match is available.
- Crossfade, Discord sharing and online artwork are disabled by default. Discord sharing can search public catalogues even when in-app online artwork is disabled. These lookups send song metadata to external providers; local audio and embedded images are not uploaded. No Pulse-hosted server is required.
- Automatic update checking checks stable releases without forcing an update.

## Library and formats

- Settings and the library are saved to `%APPDATA%\Pulse\library.json` on Windows (OS config directory on Linux/macOS). Files are never modified or deleted. Clear library only forgets references. Moving files requires clearing/reimporting in this prototype.
- Supports MP3, FLAC, PCM WAV, Vorbis OGG, AAC/M4A, ALAC and AIFF through Symphonia when the underlying codec/container is supported. DRM-protected tracks and Opus are not supported by this configuration.

## Layout

- `src/main.rs` — desktop UI, transport controls, library state and JSON persistence
- `src/audio.rs` — native output and playback controls
- `src/library.rs` — recursive scanning, metadata and artwork
- `src/equalizer.rs` — audio equaliser
- `src/discord.rs` — Discord IPC and online artwork lookup/cache

## Known limits / next steps

Pulse plays local files, not streaming services. Gapless playback, tag editing, output-device switching and an installer are not currently provided. Artwork matching is best-effort and Discord cannot directly display locally embedded images. Desktop integration varies by environment; on native Wayland, minimise-to-tray and mini-player always-on-top are unavailable due to Wayland protocol limits. Unsupported codecs are reported in the status line.
