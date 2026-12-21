//! Local Discord Rich Presence. No account credentials. Optional presence uses public artwork search.
use serde_json::{json, Value};
use std::{io::{self, Read, Write}, sync::{Arc, Mutex}, thread, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

#[derive(Clone, Debug, PartialEq)]
struct Activity { path: std::path::PathBuf, title: String, artist: String, album: String, duration: i64, start: i64, end: i64 }
#[derive(Clone, Default, PartialEq)]
struct Desired { id: String, activity: Option<Activity> }
#[derive(Default)]
struct Shared { desired: Desired, status: String, stop: bool }

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CoverKey(std::path::PathBuf, String, String, String, i64);
impl CoverKey { fn of(a: &Activity) -> Self { Self(a.path.clone(), a.title.clone(), a.artist.clone(), a.album.clone(), a.duration) } }
#[derive(Clone)]
pub struct Cover { pub url: String, pub image: Arc<image::RgbaImage> }
#[derive(Default)]
struct Covers { wanted: Option<Activity>, active: Option<CoverKey>, results: std::collections::HashMap<CoverKey, (Instant, Option<Cover>)> }
static COVERS: std::sync::OnceLock<Arc<Mutex<Covers>>> = std::sync::OnceLock::new();
fn covers() -> &'static Arc<Mutex<Covers>> {
    COVERS.get_or_init(|| {
        let state = Arc::new(Mutex::new(Covers::default()));
        let worker = state.clone();
        thread::spawn(move || loop {
            let job = { let mut s = worker.lock().unwrap(); let job = s.wanted.take(); s.active = job.as_ref().map(CoverKey::of); job };
            if let Some(a) = job {
                let key = CoverKey::of(&a);
                let result = disk_cover(&key).or_else(|| artwork(&a).and_then(|url| {
                    let bytes = request(&url, &[])?;
                    let image = match image::load_from_memory(&bytes) {
                        Ok(image) => image.thumbnail(600,600).to_rgba8(),
                        Err(_) => { return None; }
                    };
                    Some(Cover { url, image: Arc::new(image) })
                }));
                if let Some(ref cover) = result { save_cover(&key, cover); }
                let mut s = worker.lock().unwrap();
                if s.results.len() >= 128 { s.results.clear(); }
                s.results.insert(key, (Instant::now(), result)); s.active = None;
            } else { thread::sleep(Duration::from_millis(50)); }
        });
        state
    })
}
fn cache_path(key: &CoverKey) -> Option<std::path::PathBuf> {
    let stamp = std::fs::metadata(&key.0).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    let identity = format!("{:?}:{stamp}", key);
    let hash = identity.bytes().fold(14695981039346656037u64, |h,b| (h ^ u64::from(b)).wrapping_mul(1099511628211));
    Some(dirs::cache_dir()?.join("pulse-player").join("artwork-v2").join(format!("{hash:016x}")))
}
fn disk_cover(key: &CoverKey) -> Option<Cover> {
    let path = cache_path(key)?;
    let url = std::fs::read_to_string(path.with_extension("url")).ok()?;
    if !url.starts_with("https://") { return None; }
    let image = image::open(path.with_extension("png")).ok()?.to_rgba8();
    Some(Cover { url, image: Arc::new(image) })
}
fn save_cover(key: &CoverKey, cover: &Cover) {
    let Some(path) = cache_path(key) else { return; };
    if std::fs::create_dir_all(path.parent().unwrap()).is_err() { return; }
    if cover.image.save(path.with_extension("png")).is_ok() { let _ = std::fs::write(path.with_extension("url"), &cover.url); }
}
fn lookup(a: &Activity) -> Option<Cover> {
    let key = CoverKey::of(a); let mut s = covers().lock().unwrap();
    if let Some((at, result)) = s.results.get(&key) {
        if result.is_some() || at.elapsed() < Duration::from_secs(120) { return result.clone(); }
    }
    s.results.remove(&key);
    if s.active.as_ref() != Some(&key) { s.wanted = Some(a.clone()); }
    else { s.wanted = None; }
    None
}
fn track_duration(t: &crate::library::Track) -> i64 { if t.seconds.is_finite() { t.seconds.max(0.0).round() as i64 } else { 0 } }
pub fn player_cover(t: &crate::library::Track) -> Option<Cover> {
    lookup(&Activity { path:t.path.clone(), title:t.title.clone(), artist:t.artist.clone(), album:t.album.clone(), duration:track_duration(t), start:0, end:0 })
}
const APPLICATION_ID: &str = "1584630632804515994";
pub struct Presence { shared: Arc<Mutex<Shared>>, worker: Option<thread::JoinHandle<()>> }
impl Default for Presence { fn default() -> Self { Self { shared: Arc::new(Mutex::new(Shared::default())), worker: None } } }
impl Presence {
    pub fn publish(&mut self, enabled: bool, track: Option<&crate::library::Track>, playing: bool, position: f32, duration: f32) {
        let id = APPLICATION_ID;
        let valid = enabled;
        let mut shared = self.shared.lock().unwrap();
        let mut activity = if valid && playing { track.map(|t| {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
            let start = now - position.max(0.0) as i64;
            Activity { path: t.path.clone(), title: t.title.clone(), artist: t.artist.clone(), album: t.album.clone(), duration: track_duration(t), start, end: if duration.is_finite() && duration > 0.0 { start + duration as i64 } else { 0 } }
        }) } else { None };
        if let (Some(old), Some(new)) = (&shared.desired.activity, &mut activity) {
            if old.path == new.path && old.title == new.title && old.artist == new.artist && old.album == new.album && (old.start-new.start).abs() <= 2 && (old.end-new.end).abs() <= 2 { new.start = old.start; new.end = old.end; }
        }
        shared.desired = Desired { id: if valid { id.to_owned() } else { String::new() }, activity };
        if !valid { shared.status = "Disabled".into(); }
        drop(shared);
        if valid && self.worker.is_none() { let shared = self.shared.clone(); self.worker = Some(thread::spawn(move || run(shared))); }
    }
    pub fn status(&self) -> String { self.shared.lock().unwrap().status.clone() }
}
impl Drop for Presence { fn drop(&mut self) { if let Ok(mut s) = self.shared.lock() { s.stop = true; } /* Discord clears activity when the process closes its pipe. */ } }
trait Pipe: Read + Write {}
impl<T: Read + Write> Pipe for T {}
// Named pipes opened as ordinary files have no read timeout on Windows.
#[cfg(windows)]
struct WindowsPipe(std::fs::File);
#[cfg(windows)]
impl Read for WindowsPipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "kernel32")]
        extern "system" {
            fn PeekNamedPipe(handle: *mut std::ffi::c_void, buffer: *mut std::ffi::c_void, size: u32, read: *mut u32, available: *mut u32, left: *mut u32) -> i32;
        }
        if buf.is_empty() { return Ok(0); }
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let mut available = 0u32;
            let ok = unsafe { PeekNamedPipe(self.0.as_raw_handle(), std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut available, std::ptr::null_mut()) };
            if ok == 0 { return Err(io::Error::last_os_error()); }
            if available > 0 { let n = buf.len().min(available as usize); return self.0.read(&mut buf[..n]); }
            if Instant::now() >= deadline { return Err(io::Error::new(io::ErrorKind::TimedOut, "Discord IPC read timed out")); }
            thread::sleep(Duration::from_millis(10));
        }
    }
}
#[cfg(windows)]
impl Write for WindowsPipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> { self.0.write(buf) }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}
fn connect() -> io::Result<Box<dyn Pipe>> {
    for i in 0..10 {
        #[cfg(windows)]
        if let Ok(p) = std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{i}")) { return Ok(Box::new(WindowsPipe(p))); }
        #[cfg(unix)]
        {
            let mut roots: Vec<std::path::PathBuf> = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].iter().filter_map(|k| std::env::var_os(k).map(std::path::PathBuf::from)).collect();
            roots.push("/tmp".into());
            for root in roots { for sub in ["", "app/com.discordapp.Discord", "app/dev.vencord.Vesktop", "app/io.github.spacingbat3.webcord", "snap.discord"] {
                if let Ok(p) = std::os::unix::net::UnixStream::connect(root.join(sub).join(format!("discord-ipc-{i}"))) {
                    p.set_read_timeout(Some(Duration::from_secs(3)))?; p.set_write_timeout(Some(Duration::from_secs(3)))?; return Ok(Box::new(p));
                }
            } }
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, "Discord desktop IPC not found"))
}
fn send(p: &mut dyn Pipe, op: u32, value: &Value) -> io::Result<()> {
    let data = serde_json::to_vec(value).map_err(io::Error::other)?;
    p.write_all(&op.to_le_bytes())?; p.write_all(&(data.len() as u32).to_le_bytes())?; p.write_all(&data)?; p.flush()
}
fn receive(p: &mut dyn Pipe) -> io::Result<Value> {
    loop {
        let mut h = [0; 8]; p.read_exact(&mut h)?;
        let op = u32::from_le_bytes(h[..4].try_into().unwrap()); let len = u32::from_le_bytes(h[4..].try_into().unwrap()) as usize;
        if len > 1024*1024 { return Err(io::Error::other("Oversized Discord IPC frame")); }
        let mut data = vec![0; len]; p.read_exact(&mut data)?;
        let v: Value = serde_json::from_slice(&data).map_err(io::Error::other)?;
        if op == 3 { send(p, 4, &v)?; continue; }
        if op == 2 || v["evt"] == "ERROR" { return Err(io::Error::other(format!("Discord rejected IPC request: {}", v))); }
        if op == 1 { return Ok(v); }
    }
}
fn text(s: &str) -> String { let s: String = s.chars().take(128).collect(); if s.trim().is_empty() { "Unknown".into() } else { s } }
fn known_album(s: &str) -> bool { !s.trim().is_empty() && !s.eq_ignore_ascii_case("Unknown album") && !s.eq_ignore_ascii_case("Unknown") }
// Match catalogue metadata without uploading local artwork or paths.
fn normalized(s: &str) -> String {
    let s = s.trim().to_lowercase();
    let s = s.strip_suffix(" - single").or_else(|| s.strip_suffix(" (single)")).unwrap_or(&s);
    s.chars().filter(|c| c.is_alphanumeric()).map(|c| match c { 'é' | 'è' | 'ê' | 'ë' => 'e', 'á' | 'à' | 'â' | 'ä' => 'a', _ => c }).collect()
}
fn request(url: &str, params: &[(&str, &str)]) -> Option<Vec<u8>> {
    let mut cmd = std::process::Command::new("curl");
    #[cfg(windows)] { use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000); }
    cmd.args(["--silent", "--show-error", "--fail", "--location", "--max-time", "5", "--max-filesize", "4194304", "--proto", "=https", "--proto-redir", "=https", "--user-agent", "PulseMusicPlayer/0.4.8 (https://github.com/AlexBartles/Pulse-Music-Player)", "--get", url]);
    for (key, value) in params { cmd.args(["--data-urlencode", &format!("{key}={value}")]); }
    let output = cmd.output().ok()?;
    if !output.status.success() { return None; }
    Some(output.stdout)
}
fn catalogue(url: &str, params: &[(&str, &str)]) -> Option<Value> {
    static BACKOFF: std::sync::OnceLock<Mutex<std::collections::HashMap<String, Instant>>> = std::sync::OnceLock::new();
    let backoff = BACKOFF.get_or_init(Default::default);
    if backoff.lock().unwrap().get(url).is_some_and(|until| *until > Instant::now()) { return None; }
    let Some(bytes) = request(url, params) else {
        backoff.lock().unwrap().insert(url.to_owned(), Instant::now() + Duration::from_secs(60));
        return None;
    };
    serde_json::from_slice(&bytes).ok()
}
fn known_artist(s: &str) -> bool {
    !s.trim().is_empty() && !s.eq_ignore_ascii_case("Unknown artist") && !s.eq_ignore_ascii_case("Unknown")
}
fn same(a: &str, b: &str) -> bool { !normalized(a).is_empty() && normalized(a) == normalized(b) }
fn duration_matches(actual: i64, candidate: i64) -> bool { actual > 0 && candidate > 0 && (actual-candidate).abs() <= 5000 }
// Compare low-resolution RGB thumbnails. This is a conservative heuristic, not an identity proof.
fn resembles(local: &image::RgbaImage, remote: &image::DynamicImage) -> bool {
    let a = image::imageops::resize(local, 24, 24, image::imageops::FilterType::Triangle);
    let b = remote.resize_exact(24, 24, image::imageops::FilterType::Triangle).to_rgba8();
    let error: u64 = a.pixels().zip(b.pixels()).map(|(x,y)| (0..3).map(|i| x[i].abs_diff(y[i]) as u64).sum::<u64>()).sum();
    error <= 24 * 24 * 3 * 22
}
fn accept_cover(url: &str, local: Option<&image::RgbaImage>) -> Option<String> {
    if !url.starts_with("https://") { return None; }
    if let Some(local) = local {
        let remote = image::load_from_memory(&request(url, &[])?).ok()?;
        if !resembles(local, &remote) { return None; }
    }
    Some(url.to_owned())
}
fn artwork(a: &Activity) -> Option<String> {
    if a.duration < 15 { return None; }
    let local = crate::library::cover(&a.path);
    let (artist, title) = a.title.split_once(" - ")
        .filter(|(artist, title)| !artist.trim().is_empty() && !title.trim().is_empty())
        .unwrap_or((&a.artist, &a.title));
    if !known_artist(artist) { return None; }
    let term = format!("{artist} {title}");
    let duration = a.duration*1000;
    let album_ok = |album: &str| !known_album(&a.album) || same(album, &a.album) || local.is_some();
    let mut checked = std::collections::HashSet::new();
    // Limit image downloads per lookup, even if a catalogue has many editions.
    let mut check = |url: &str| {
        if checked.len() >= 8 || !checked.insert(url.to_owned()) { return None; }
        accept_cover(url, local.as_ref())
    };
    for country in ["GB", "US"] {
        for query in [&term[..], title] {
            let Some(data) = catalogue("https://itunes.apple.com/search", &[("term",query),("entity","song"),("country",country),("limit","50")]) else { continue; };
            let Some(items) = data["results"].as_array() else { continue; };
            for item in items {
                if !same(item["artistName"].as_str().unwrap_or(""),artist) || !same(item["trackName"].as_str().unwrap_or(""),title) || !album_ok(item["collectionName"].as_str().unwrap_or("")) || !duration_matches(duration,item["trackTimeMillis"].as_i64().unwrap_or(0)) { continue; }
                if let Some(url) = item["artworkUrl100"].as_str().filter(|s| s.contains(".mzstatic.com/")) { let high = url.replace("100x100bb", "600x600bb"); if let Some(cover) = check(&high) { return Some(cover); } }
            }
        }
    }
    if let Some(data) = catalogue("https://api.deezer.com/search", &[("q",&term),("limit","50")]) {
        if let Some(items) = data["data"].as_array() {
            for item in items {
                if !same(item["artist"]["name"].as_str().unwrap_or(""),artist) || !same(item["title"].as_str().unwrap_or(""),title) || !album_ok(item["album"]["title"].as_str().unwrap_or("")) || !duration_matches(duration,item["duration"].as_i64().unwrap_or(0)*1000) { continue; }
                for field in ["cover_xl", "cover_big"] { if let Some(url) = item["album"][field].as_str() { if let Some(cover) = check(url) { return Some(cover); } } }
            }
        }
    }
    let escape = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let query = format!("recording:\"{}\" AND artist:\"{}\"", escape(title), escape(artist));
    if let Some(data) = catalogue("https://musicbrainz.org/ws/2/recording", &[("query",&query),("fmt","json"),("limit","20")]) {
        if let Some(items) = data["recordings"].as_array() {
            for item in items {
                let credit = item["artist-credit"].as_array().map(|credits| credits.iter().map(|c| format!("{}{}",c["name"].as_str().unwrap_or(""),c["joinphrase"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("")).unwrap_or_default();
                if !same(&credit,artist) || !same(item["title"].as_str().unwrap_or(""),title) || !duration_matches(duration,item["length"].as_i64().unwrap_or(0)) { continue; }
                if let Some(releases) = item["releases"].as_array() {
                    for release in releases {
                        if !album_ok(release["title"].as_str().unwrap_or("")) { continue; }
                        if let Some(id) = release["id"].as_str().filter(|s| s.len()==36 && s.chars().all(|c| c.is_ascii_hexdigit() || c=='-')) {
                            let url = format!("https://coverartarchive.org/release/{id}/front-500");
                            if local.is_none() && request(&url,&[]).and_then(|b| image::load_from_memory(&b).ok()).is_none() { continue; }
                            if let Some(cover) = check(&url) { return Some(cover); }
                        }
                    }
                }
            }
        }
    }
    None
}
fn set_activity(p: &mut dyn Pipe, a: Option<&Activity>, nonce: u64, cover: Option<&str>) -> io::Result<()> {
    let activity = a.map(|a| {
        let mut timestamps = json!({"start":a.start}); if a.end > a.start { timestamps["end"] = json!(a.end); }
        let activity = json!({"type":2, "details":text(&a.title), "state":text(&a.artist), "timestamps":timestamps, "assets":{"large_image":cover.unwrap_or("pulse"), "large_text":if known_album(&a.album) { text(&a.album) } else { "Pulse Music Player".into() }}, "instance":false});
        // Listening activity already displays large_text as the album line.
        activity
    });
    let nonce = nonce.to_string();
    send(p, 1, &json!({"cmd":"SET_ACTIVITY","args":{"pid":std::process::id(),"activity":activity},"nonce":nonce}))?;
    loop { let response = receive(p)?; if response["nonce"].as_str() == Some(nonce.as_str()) { return Ok(()); } }
}
fn run(shared: Arc<Mutex<Shared>>) {
    let mut pipe: Option<Box<dyn Pipe>> = None; let mut id = String::new(); let mut sent: Option<Activity> = None; let mut nonce = 0u64;
    let mut sent_cover: Option<String> = None;
    // Keep one latest desired activity and space all non-clear writes.
    // This is a conservative client-side interval, not a documented Discord limit.
    let interval = Duration::from_secs(15);
    let mut last = Instant::now() - interval;
    let mut retry_after = Instant::now();
    loop {
        let (desired, stop) = { let s = shared.lock().unwrap(); (s.desired.clone(), s.stop) };
        if stop || desired.id != id || desired.activity.is_none() {
            if let Some(mut p) = pipe.take() { if sent.is_some() { nonce += 1; let _ = set_activity(&mut *p, None, nonce, None); } }
            sent = None; sent_cover = None; id = desired.id.clone();
            if stop { return; }
        }
        let cover = desired.activity.as_ref().and_then(lookup).map(|c| c.url);
        let changed = desired.activity != sent || cover != sent_cover;
        if !id.is_empty() && desired.activity.is_some() && changed && last.elapsed() >= interval && Instant::now() >= retry_after {
            let result = (|| -> io::Result<()> {
                if pipe.is_none() { let mut p = connect()?; send(&mut *p, 0, &json!({"v":1,"client_id":id}))?; let ready = receive(&mut *p)?; if ready["evt"] != "READY" { return Err(io::Error::other("Discord handshake failed")); } pipe = Some(p); }
                // Recheck the latest track after connecting.
                let a = desired.activity.as_ref().unwrap();
                // A lookup can take time; do not publish a track that has since changed.
                let current = shared.lock().unwrap().desired.clone();
                if current.id != id || current.activity.as_ref().map(|v| (&v.path, &v.title, &v.artist, &v.album)) != Some((&a.path, &a.title, &a.artist, &a.album)) { return Ok(()); }
                let cover = current.activity.as_ref().and_then(lookup).map(|c| c.url);
                last = Instant::now();
                nonce += 1;
                set_activity(&mut **pipe.as_mut().unwrap(), current.activity.as_ref(), nonce, cover.as_deref())?;
                sent = current.activity.clone(); sent_cover = cover.clone();
                Ok(())
            })();
            let mut s = shared.lock().unwrap();
            if s.desired.id == id { s.status = match result { Ok(()) => "Connected — sharing current song".into(), Err(e) => { pipe = None; sent = None; sent_cover = None; retry_after = Instant::now() + Duration::from_secs(15); format!("Waiting for Discord: {e}") } }; }
        } else if !id.is_empty() && desired.activity.is_none() { let mut s = shared.lock().unwrap(); if s.desired.id == id { s.status = "Ready — play a song to share presence".into(); } }
        thread::sleep(Duration::from_millis(75));
    }
}
