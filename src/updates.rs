use serde::Deserialize;
use std::{process::Command, sync::mpsc::{self, Receiver}};

const API: &str = "https://api.github.com/repos/AlexBartles/Pulse-Music-Player/releases/latest";
const RELEASES: &str = "https://github.com/AlexBartles/Pulse-Music-Player/releases";

#[derive(Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub body: Option<String>,
    assets: Vec<Asset>,
    draft: bool,
    prerelease: bool,
}
#[derive(Deserialize)]
struct Asset { name: String, browser_download_url: String }
impl Release {
    pub fn download(&self) -> Option<&str> {
        let name = if cfg!(windows) { "pulse-player.exe" } else { "pulse-player" };
        self.assets.iter().find(|a| a.name == name && a.browser_download_url.starts_with("https://github.com/AlexBartles/Pulse-Music-Player/releases/download/")).map(|a| a.browser_download_url.as_str())
    }
}
fn version(s: &str) -> Option<(u64,u64,u64)> {
    let mut parts = s.strip_prefix('v').unwrap_or(s).split('.');
    let result = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    if parts.next().is_some() { None } else { Some(result) }
}
fn fetch() -> Result<Option<Release>, String> {
    let mut cmd = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000); }
    let output = cmd.args(["-q", "--fail", "--silent", "--show-error", "--connect-timeout", "5", "--max-time", "15", "--max-filesize", "2097152", "--proto", "=https", "--header", "Accept: application/vnd.github+json", "--user-agent", "Pulse-Music-Player", API]).output().map_err(|e| format!("Could not start curl: {e}"))?;
    if !output.status.success() { return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()); }
    let release: Release = serde_json::from_slice(&output.stdout).map_err(|e| format!("Invalid release response: {e}"))?;
    if release.draft || release.prerelease { return Err("No stable release returned.".into()); }
    let latest = version(&release.tag_name).ok_or("Unsupported release version")?;
    let current = version(env!("CARGO_PKG_VERSION")).ok_or("Unsupported installed version")?;
    Ok(if latest > current { Some(release) } else { None })
}
#[derive(Default)]
pub enum State { #[default] Idle, Checking(Receiver<Result<Option<Release>, String>>), Current, Available(Release), Failed(String) }
impl State {
    pub fn start(&mut self, ctx: &eframe::egui::Context) {
        if matches!(self, Self::Checking(_)) { return; }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || { let _ = tx.send(fetch()); ctx.request_repaint(); });
        *self = Self::Checking(rx);
    }
    pub fn poll(&mut self) {
        if let Self::Checking(rx) = self {
            *self = match rx.try_recv() {
                Ok(Ok(Some(r))) => Self::Available(r),
                Ok(Ok(None)) => Self::Current,
                Ok(Err(e)) => Self::Failed(e),
                Err(mpsc::TryRecvError::Disconnected) => Self::Failed("Update checker stopped unexpectedly.".into()),
                Err(mpsc::TryRecvError::Empty) => return,
            };
        }
    }
    pub fn ui(&mut self, ui: &mut eframe::egui::Ui) {
        ui.label(format!("Installed version: {}", env!("CARGO_PKG_VERSION")));
        if ui.add_enabled(!matches!(self, Self::Checking(_)), eframe::egui::Button::new("Check for updates")).clicked() { self.start(ui.ctx()); }
        match self {
            Self::Idle => {},
            Self::Checking(_) => { ui.horizontal(|ui| { ui.spinner(); ui.label("Checking GitHub Releases..."); }); },
            Self::Current => { ui.label("Pulse is up to date."); },
            Self::Failed(e) => { ui.label(format!("Update check failed: {e}")); },
            Self::Available(r) => {
                ui.label(eframe::egui::RichText::new(format!("Update available: {}", r.tag_name)).strong());
                if let Some(url) = r.download() { ui.hyperlink_to("Download update", url); }
                ui.collapsing("Release notes", |ui| { ui.label(r.body.as_deref().unwrap_or("No release notes provided.")); });
            }
        }
        ui.hyperlink_to("View GitHub releases", RELEASES);
    }
}
#[cfg(test)]
mod tests {
    use super::version;
    #[test] fn versions() { assert!(version("v0.4.10") > version("0.4.9")); assert_eq!(version("v0.4.5"), version("0.4.5")); assert_eq!(version("v0.4.5-beta"), None); }
}
