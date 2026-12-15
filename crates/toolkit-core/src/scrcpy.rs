//! scrcpy launcher: option set -> command line, plus a managed, auto-updated copy of scrcpy.
//!
//! We never link or copy scrcpy code; we download Genymobile's official Windows release
//! (Apache-2.0) into `<app data>/scrcpy/` and start it as a separate process, pointing it
//! at our adb and our private adb server port so both always talk to the same server.

use crate::{
    config::write_atomic,
    error::{Error, Result},
    platform_tools::{agent, extract_with, now, swap_dir},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
};

const DIR: &str = "scrcpy";
const META_FILE: &str = "scrcpy.meta.json";
const OPTIONS_FILE: &str = "scrcpy-options.json";
const API: &str = "https://api.github.com/repos/Genymobile/scrcpy/releases/latest";
const MAX_ZIP: u64 = 200_000_000;
const CHECK_EVERY: u64 = 12 * 3600;

pub fn exe_name() -> &'static str {
    if cfg!(windows) { "scrcpy.exe" } else { "scrcpy" }
}

pub fn managed_dir(root: &Path) -> PathBuf {
    root.join(DIR)
}

pub fn managed_exe(root: &Path) -> PathBuf {
    managed_dir(root).join(exe_name())
}

/// Managed copy first, then PATH.
pub fn resolve(root: &Path) -> Option<(PathBuf, &'static str)> {
    let m = managed_exe(root);
    if m.is_file() {
        return Some((m, "managed"));
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(exe_name())).find(|p| p.is_file()).map(|p| (p, "path"))
}

/// "scrcpy 3.1 <https://...>" -> "3.1"
pub fn parse_version(out: &str) -> Option<String> {
    let first = out.lines().next()?.trim();
    let v = first.strip_prefix("scrcpy ")?.split_whitespace().next()?;
    Some(v.to_string())
}

pub fn version(exe: &Path) -> Option<String> {
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--version").stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    parse_version(&String::from_utf8_lossy(&out.stdout))
}

// ---------------------------------------------------------------- options

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Options {
    /// Shorter side of the picture in pixels (720, 1080...); 0 = device native.
    /// scrcpy only knows the longer side, so `build_args` converts using the phone's aspect ratio.
    pub short_side: u32,
    pub codec: String,
    /// Mbit/s; 0 = scrcpy default (8).
    pub bitrate_mbps: u32,
    /// 0 = no limit.
    pub max_fps: u32,
    /// "auto" | "0" | "90" | "180" | "270" (display orientation)
    pub rotation: String,
    pub renderer: String,
    pub audio: bool,
    pub audio_source: String,
    /// "off" | "media" | "game" | "game+voice" | "all": scrcpy 5 `--audio-dup`, keeps the phone playing sound.
    pub audio_dup: String,
    /// "auto" | "disabled" | "d3d11va" (scrcpy 5 `--hwdec`).
    pub hwdec: String,
    pub audio_codec: String,
    pub audio_buffer_ms: u32,
    pub video_buffer_ms: u32,
    pub stay_awake: bool,
    pub screen_off: bool,
    pub always_on_top: bool,
    pub fullscreen: bool,
    pub borderless: bool,
    pub show_touches: bool,
    pub view_only: bool,
    pub record: bool,
    /// Folder for recordings; empty = the user's Videos folder.
    pub record_dir: String,
    /// Extra raw arguments for power users, split on whitespace.
    pub extra: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            short_side: 0,
            codec: "h264".into(),
            bitrate_mbps: 16,
            max_fps: 60,
            rotation: "auto".into(),
            renderer: "auto".into(),
            audio: true,
            audio_source: "output".into(),
            audio_dup: "off".into(),
            hwdec: "auto".into(),
            audio_codec: "opus".into(),
            audio_buffer_ms: 0,
            video_buffer_ms: 0,
            stay_awake: true,
            screen_off: false,
            always_on_top: false,
            fullscreen: false,
            borderless: false,
            show_touches: false,
            view_only: false,
            record: false,
            record_dir: String::new(),
            extra: String::new(),
        }
    }
}

fn pick<'a>(v: &'a str, allowed: &[&'a str], what: &str) -> Result<&'a str> {
    allowed.iter().find(|a| **a == v).copied().ok_or_else(|| Error::other(format!("Giá trị {what} không hợp lệ: {v}")))
}

/// Builds scrcpy arguments. `record_file` is the full output path when recording.
/// Converts a short-side target to scrcpy's `--max-size` (longer side) for a screen of `(w, h)`.
/// Returns None when the target is not smaller than the screen (never upscale).
pub fn max_size_for(short_side: u32, screen: Option<(u32, u32)>) -> Option<u32> {
    if short_side == 0 {
        return None;
    }
    let (w, h) = screen.filter(|(w, h)| *w > 0 && *h > 0).unwrap_or((1080, 2400));
    let (short, long) = (w.min(h), w.max(h));
    if short_side >= short {
        return None;
    }
    Some(((short_side as u64 * long as u64 + short as u64 / 2) / short as u64) as u32)
}

pub fn build_args(o: &Options, serial: &str, record_file: Option<&Path>, screen: Option<(u32, u32)>) -> Result<Vec<String>> {
    if serial.trim().is_empty() || serial.starts_with('-') {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let mut a = vec![format!("--serial={serial}")];
    if let Some(m) = max_size_for(o.short_side, screen) {
        a.push(format!("--max-size={m}"));
    }
    a.push(format!("--video-codec={}", pick(&o.codec, &["h264", "h265", "av1"], "codec")?));
    if o.bitrate_mbps > 0 {
        a.push(format!("--video-bit-rate={}M", o.bitrate_mbps));
    }
    if o.max_fps > 0 {
        a.push(format!("--max-fps={}", o.max_fps));
    }
    if o.rotation != "auto" {
        a.push(format!("--display-orientation={}", pick(&o.rotation, &["0", "90", "180", "270"], "hướng xoay")?));
    }
    if o.renderer != "auto" {
        let r = pick(&o.renderer, &["direct3d", "opengl", "opengles2", "opengles", "metal", "software"], "renderer")?;
        a.push(format!("--render-driver={r}"));
    }
    if o.hwdec != "auto" {
        a.push(format!("--hwdec={}", pick(&o.hwdec, &["disabled", "d3d11va", "vaapi", "videotoolbox"], "hwdec")?));
    }
    if o.audio {
        match pick(&o.audio_dup, &["off", "media", "game", "game+voice", "all"], "audio-dup")? {
            "off" => {}
            "media" => a.push("--audio-dup".into()),
            "game" => a.push("--audio-dup=game".into()),
            "game+voice" => a.push("--audio-dup=game,voice-communication".into()),
            _ => a.push("--audio-dup=all".into()),
        }
    }
    if o.audio {
        // With --audio-dup the source is implied (playback), so do not pass it again.
        if o.audio_dup == "off" {
            a.push(format!(
            "--audio-source={}",
            pick(&o.audio_source, &["output", "playback", "mic", "mic-unprocessed", "mic-camcorder", "mic-voice-recognition", "mic-voice-communication", "voice-call", "voice-performance"], "nguồn âm thanh")?
            ));
        }
        a.push(format!("--audio-codec={}", pick(&o.audio_codec, &["opus", "aac", "flac", "raw"], "codec âm thanh")?));
        if o.audio_buffer_ms > 0 {
            a.push(format!("--audio-buffer={}", o.audio_buffer_ms));
        }
    } else {
        a.push("--no-audio".into());
    }
    if o.video_buffer_ms > 0 {
        a.push(format!("--video-buffer={}", o.video_buffer_ms));
    }
    for (on, flag) in [
        (o.stay_awake, "--stay-awake"),
        (o.screen_off, "--turn-screen-off"),
        (o.always_on_top, "--always-on-top"),
        (o.fullscreen, "--fullscreen"),
        (o.borderless, "--window-borderless"),
        (o.show_touches, "--show-touches"),
        (o.view_only, "--no-control"),
    ] {
        if on {
            a.push(flag.into());
        }
    }
    if let Some(f) = record_file {
        a.push(format!("--record={}", f.display()));
    }
    a.extend(o.extra.split_whitespace().map(str::to_string));
    Ok(a)
}

/// `<dir>/scrcpy-<unix>.mkv` (mkv holds every codec we offer).
pub fn record_path(o: &Options) -> Option<PathBuf> {
    if !o.record {
        return None;
    }
    let dir = if o.record_dir.trim().is_empty() {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
        home.join("Videos")
    } else {
        PathBuf::from(o.record_dir.trim())
    };
    let _ = fs::create_dir_all(&dir);
    Some(dir.join(format!("scrcpy-{}.mkv", now())))
}

pub fn load_options(root: &Path) -> Options {
    fs::read(root.join(OPTIONS_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_options(root: &Path, o: &Options) -> Result<()> {
    write_atomic(&root.join(OPTIONS_FILE), &serde_json::to_vec_pretty(o)?)
}

// ---------------------------------------------------------------- device capabilities

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub sdk: u32,
    pub model: String,
    pub width: u32,
    pub height: u32,
}

/// Parses output of `getprop ro.build.version.sdk; getprop ro.product.model; wm size`.
pub fn parse_device_info(text: &str) -> DeviceInfo {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let sdk = lines.next().and_then(|l| l.parse().ok()).unwrap_or(0);
    let model = lines.next().unwrap_or("").to_string();
    let (mut width, mut height) = (0, 0);
    for l in lines {
        // "Physical size: 1220x2712" (an "Override size:" line wins when present)
        if let Some(rest) = l.strip_prefix("Override size:").or_else(|| l.strip_prefix("Physical size:")) {
            if let Some((w, h)) = rest.trim().split_once('x') {
                width = w.parse().unwrap_or(0);
                height = h.parse().unwrap_or(0);
            }
        }
    }
    DeviceInfo { sdk, model, width, height }
}

pub async fn device_info(adb: &crate::adb::Adb, serial: &str) -> Result<DeviceInfo> {
    let t = adb.shell(serial, "getprop ro.build.version.sdk; getprop ro.product.model; wm size").await?;
    Ok(parse_device_info(&t))
}

// ---------------------------------------------------------------- download / update

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Meta {
    tag: String,
    checked_at: u64,
}

fn load_meta(root: &Path) -> Meta {
    fs::read(root.join(META_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn installed_tag(root: &Path) -> Option<String> {
    let m = load_meta(root);
    (managed_exe(root).is_file() && !m.tag.is_empty()).then_some(m.tag)
}

pub fn checked_at(root: &Path) -> u64 {
    load_meta(root).checked_at
}

/// Picks the Windows 64-bit zip out of GitHub's "latest release" JSON: (tag, name, url).
pub fn pick_asset(json: &[u8]) -> Result<(String, String, String)> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|_| Error::other("GitHub trả về dữ liệu lạ"))?;
    let tag = v["tag_name"].as_str().ok_or_else(|| Error::other("GitHub không trả về bản phát hành (hết lượt gọi API?)"))?.to_string();
    let want = if cfg!(windows) { "scrcpy-win64-" } else if cfg!(target_os = "macos") { "scrcpy-macos-" } else { "scrcpy-linux-" };
    let assets = v["assets"].as_array().cloned().unwrap_or_default();
    for a in assets {
        let name = a["name"].as_str().unwrap_or("");
        let url = a["browser_download_url"].as_str().unwrap_or("");
        if name.starts_with(want) && name.ends_with(".zip") && url.starts_with("https://") {
            return Ok((tag, name.to_string(), url.to_string()));
        }
    }
    Err(Error::other("Không tìm thấy bản scrcpy phù hợp hệ điều hành này trên GitHub"))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOutcome {
    pub updated: bool,
    pub installed: bool,
    pub tag: String,
    pub message: String,
}

/// Installs scrcpy when missing, or when GitHub has a newer release. Blocking.
pub fn update_blocking(root: &Path, force: bool) -> Result<UpdateOutcome> {
    let meta = load_meta(root);
    let have = installed_tag(root);
    if !force && have.is_some() && now().saturating_sub(meta.checked_at) < CHECK_EVERY {
        return Ok(UpdateOutcome { updated: false, installed: true, tag: meta.tag, message: "Đã kiểm tra gần đây".into() });
    }
    let r = agent()
        .get(API)
        .set("User-Agent", "adb-toolkit")
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| Error::other(format!("Không hỏi được GitHub: {e}")))?;
    let mut body = Vec::new();
    r.into_reader().take(2_000_000).read_to_end(&mut body)?;
    let (tag, _name, url) = pick_asset(&body)?;
    if have.as_deref() == Some(tag.as_str()) {
        write_atomic(&root.join(META_FILE), &serde_json::to_vec(&Meta { tag: tag.clone(), checked_at: now() })?)?;
        return Ok(UpdateOutcome { updated: false, installed: true, tag, message: "scrcpy đã là bản mới nhất".into() });
    }
    let resp = agent().get(&url).set("User-Agent", "adb-toolkit").call().map_err(|e| Error::other(format!("Tải scrcpy lỗi: {e}")))?;
    let mut zip = Vec::new();
    resp.into_reader().take(MAX_ZIP).read_to_end(&mut zip)?;
    if zip.len() < 500_000 {
        return Err(Error::other("File scrcpy tải về quá nhỏ, có thể bị chặn mạng"));
    }
    let fresh = root.join("scrcpy.new");
    extract_with(&zip, &fresh, exe_name())?;
    swap_dir(&managed_dir(root), &root.join("scrcpy.old"), &fresh)?;
    write_atomic(&root.join(META_FILE), &serde_json::to_vec(&Meta { tag: tag.clone(), checked_at: now() })?)?;
    Ok(UpdateOutcome { updated: true, installed: true, message: format!("Đã cài scrcpy {tag}"), tag })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(a: &[String], s: &str) -> bool {
        a.iter().any(|x| x == s)
    }

    #[test]
    fn default_args_are_minimal_and_sane() {
        let a = build_args(&Options::default(), "ABC123", None, None).unwrap();
        assert_eq!(a[0], "--serial=ABC123");
        assert!(has(&a, "--video-codec=h264") && has(&a, "--video-bit-rate=16M") && has(&a, "--stay-awake"));
        assert!(has(&a, "--audio-source=output") && has(&a, "--audio-codec=opus"));
        assert!(!a.iter().any(|x| x.starts_with("--max-size") || x.starts_with("--render-driver") || x.starts_with("--display-orientation")));
    }

    #[test]
    fn options_map_to_flags() {
        let o = Options {
            short_side: 720,
            codec: "h265".into(),
            max_fps: 60,
            rotation: "90".into(),
            renderer: "opengl".into(),
            audio: false,
            screen_off: true,
            view_only: true,
            borderless: true,
            extra: "--no-clipboard-autosync  --window-title=Hai".into(),
            ..Options::default()
        };
        let a = build_args(&o, "192.168.1.37:5555", Some(Path::new("/v/x.mkv")), Some((1220, 2712))).unwrap();
        for f in ["--max-size=1601", "--video-codec=h265", "--max-fps=60", "--display-orientation=90", "--render-driver=opengl", "--no-audio", "--turn-screen-off", "--no-control", "--window-borderless", "--record=/v/x.mkv", "--no-clipboard-autosync", "--window-title=Hai"] {
            assert!(has(&a, f), "missing {f}");
        }
        assert!(!a.iter().any(|x| x.starts_with("--audio-")));
    }

    #[test]
    fn audio_dup_replaces_source_and_hwdec_maps() {
        let o = Options { audio_dup: "game+voice".into(), hwdec: "d3d11va".into(), ..Options::default() };
        let a = build_args(&o, "s", None, None).unwrap();
        assert!(has(&a, "--audio-dup=game,voice-communication") && has(&a, "--hwdec=d3d11va"));
        assert!(!a.iter().any(|x| x.starts_with("--audio-source")));
        let o = Options { audio_dup: "media".into(), ..Options::default() };
        assert!(has(&build_args(&o, "s", None, None).unwrap(), "--audio-dup"));
        let o = Options { audio_dup: "game".into(), audio: false, ..Options::default() };
        assert!(!build_args(&o, "s", None, None).unwrap().iter().any(|x| x.starts_with("--audio-dup")));
        assert!(build_args(&Options { audio_dup: "x".into(), ..Options::default() }, "s", None, None).is_err());
    }

    #[test]
    fn parses_device_info() {
        let d = parse_device_info("36\nPOCO X6 Pro\nPhysical size: 1220x2712\n");
        assert_eq!((d.sdk, d.model.as_str(), d.width, d.height), (36, "POCO X6 Pro", 1220, 2712));
        assert_eq!(parse_device_info("").sdk, 0);
    }

    #[test]
    fn rejects_bad_values() {
        let bad = Options { codec: "x264; calc".into(), ..Options::default() };
        assert!(build_args(&bad, "a", None, None).is_err());
        assert!(build_args(&Options::default(), "--evil", None, None).is_err());
        assert!(build_args(&Options::default(), "  ", None, None).is_err());
    }

    #[test]
    fn short_side_converts_to_long_side() {
        assert_eq!(max_size_for(0, None), None);
        assert_eq!(max_size_for(1080, Some((1220, 2712))), Some(2401));
        assert_eq!(max_size_for(720, Some((1220, 2712))), Some(1601));
        assert_eq!(max_size_for(720, Some((2712, 1220))), Some(1601)); // landscape reading of wm size
        assert_eq!(max_size_for(1440, Some((1080, 2400))), None); // never upscale
        assert_eq!(max_size_for(720, None), Some(1600)); // assumes 1080x2400
    }

    #[test]
    fn parses_version_line() {
        assert_eq!(parse_version("scrcpy 3.1 <https://github.com/Genymobile/scrcpy>\n    dependencies:"), Some("3.1".into()));
        assert_eq!(parse_version("nope"), None);
    }

    #[test]
    fn picks_platform_asset() {
        let prefix = if cfg!(windows) { "scrcpy-win64-" } else if cfg!(target_os = "macos") { "scrcpy-macos-" } else { "scrcpy-linux-" };
        let j = format!(
            r#"{{"tag_name":"v3.3","assets":[{{"name":"scrcpy-server-v3.3","browser_download_url":"https://x/server"}},{{"name":"scrcpy-win32-v3.3.zip","browser_download_url":"https://x/w32.zip"}},{{"name":"{prefix}v3.3.zip","browser_download_url":"https://x/ok.zip"}}]}}"#
        );
        let (tag, name, url) = pick_asset(j.as_bytes()).unwrap();
        assert_eq!((tag.as_str(), url.as_str()), ("v3.3", "https://x/ok.zip"));
        assert!(name.starts_with(prefix));
        assert!(pick_asset(br#"{"message":"rate limit"}"#).is_err());
    }

    #[test]
    fn options_roundtrip_and_default_on_garbage() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(load_options(d.path()), Options::default());
        let o = Options { max_fps: 30, ..Options::default() };
        save_options(d.path(), &o).unwrap();
        assert_eq!(load_options(d.path()), o);
        fs::write(d.path().join(OPTIONS_FILE), "{").unwrap();
        assert_eq!(load_options(d.path()), Options::default());
    }
}
