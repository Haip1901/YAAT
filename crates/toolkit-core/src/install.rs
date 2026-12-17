//! Installs `.apk`, and the split bundles `.apkm` / `.xapk` (zip files holding a base APK, split
//! APKs and sometimes OBB data), on the connected phone through plain `adb install` /
//! `adb install-multiple`. Only the splits that fit the phone (CPU, screen density, language) are
//! sent. Nothing here touches the phone beyond installing the app and copying its OBB files.

use crate::{
    adb::{is_safe_token, Adb},
    error::{Error, Result},
};
use serde::Serialize;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

const INSTALL_TIMEOUT: Duration = Duration::from_secs(900);
/// Safety net against zip bombs: nothing in a phone app bundle is this big per entry.
const MAX_ENTRY: u64 = 6 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallOutcome {
    pub ok: bool,
    pub message: String,
    /// APK files sent (1 for a plain apk).
    pub apks: usize,
    /// OBB files copied after the install.
    pub obb: usize,
    pub file: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Apk,
    Bundle,
}

pub fn kind_of(path: &Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "apk" => Some(Kind::Apk),
        "apkm" | "xapk" | "apks" => Some(Kind::Bundle),
        _ => None,
    }
}

/// What the phone needs from a split bundle.
#[derive(Debug, Clone, Default)]
pub struct Target {
    /// CPU ABIs in preference order, normalised with `_` (e.g. `arm64_v8a`).
    pub abis: Vec<String>,
    pub density: u32,
    /// Two/three letter language codes, lowercase.
    pub langs: Vec<String>,
}

const ABIS: &[&str] = &["arm64_v8a", "armeabi_v7a", "armeabi", "x86_64", "x86", "mips64", "mips"];
const DENSITIES: &[(&str, u32)] = &[("ldpi", 120), ("mdpi", 160), ("tvdpi", 213), ("hdpi", 240), ("xhdpi", 320), ("xxhdpi", 480), ("xxxhdpi", 640)];

#[derive(Debug, PartialEq)]
enum Part {
    Base,
    Abi(String),
    Density(u32),
    Lang(String),
    /// Feature splits and anything we do not recognise: always installed.
    Other,
}

fn stem(name: &str) -> String {
    let n = name.rsplit('/').next().unwrap_or(name);
    n.strip_suffix(".apk").or_else(|| n.strip_suffix(".APK")).unwrap_or(n).to_string()
}

fn classify(name: &str) -> Part {
    let s = stem(name).to_ascii_lowercase();
    if s == "base" || s == "base-master" {
        return Part::Base;
    }
    let token = s
        .strip_prefix("split_config.")
        .or_else(|| s.strip_prefix("config."))
        .or_else(|| s.strip_prefix("base-"))
        .or_else(|| s.strip_prefix("split_"));
    let Some(tok) = token else { return Part::Other };
    let tok = tok.replace('-', "_");
    if ABIS.contains(&tok.as_str()) {
        return Part::Abi(tok);
    }
    if let Some((_, d)) = DENSITIES.iter().find(|(n, _)| *n == tok) {
        return Part::Density(*d);
    }
    // `config.en`, `config.pt_br`, `config.fil`
    let lang = tok.split('_').next().unwrap_or("");
    if (2..=3).contains(&lang.len()) && lang.chars().all(|c| c.is_ascii_lowercase()) && !ABIS.contains(&lang) {
        return Part::Lang(lang.to_string());
    }
    Part::Other
}

/// Names of the APK entries to install for `target`, base first. `package` (from the manifest, when
/// the bundle has one) lets an xapk whose base is called `<package>.apk` be recognised.
pub fn select_splits(names: &[String], target: &Target, package: Option<&str>) -> Result<Vec<String>> {
    let mut base: Option<&String> = None;
    let mut rest: Vec<(&String, Part)> = Vec::new();
    for n in names {
        let mut part = classify(n);
        if part == Part::Other && package.is_some_and(|p| stem(n) == p) {
            part = Part::Base;
        }
        if part == Part::Base && base.is_none() {
            base = Some(n);
        } else {
            rest.push((n, part));
        }
    }
    // No `base.apk`: a bundle with a single plainly named apk, or one whose base is the only non-config file.
    if base.is_none() {
        let candidates: Vec<usize> = rest
            .iter()
            .enumerate()
            .filter(|(_, (n, p))| *p == Part::Other && !stem(n).to_ascii_lowercase().starts_with("split_"))
            .map(|(i, _)| i)
            .collect();
        if candidates.len() == 1 {
            base = Some(rest.remove(candidates[0]).0);
        }
    }
    let base = base.ok_or_else(|| Error::other("Không tìm thấy APK chính (base.apk) trong gói này"))?;

    // The first ABI the phone prefers that the bundle ships; every other ABI split is skipped.
    let have_abi: Vec<&str> = rest.iter().filter_map(|(_, p)| if let Part::Abi(a) = p { Some(a.as_str()) } else { None }).collect();
    let abi = if have_abi.is_empty() {
        None
    } else {
        let pick = target.abis.iter().find(|a| have_abi.contains(&a.as_str()));
        match pick {
            Some(a) => Some(a.clone()),
            None => {
                return Err(Error::other(format!(
                    "Gói này không có bản cho CPU của máy ({}). Có: {}",
                    target.abis.first().map(|s| s.as_str()).unwrap_or("?"),
                    have_abi.join(", ")
                )))
            }
        }
    };
    // The density bucket closest to the phone's.
    let dens: Vec<u32> = rest.iter().filter_map(|(_, p)| if let Part::Density(d) = p { Some(*d) } else { None }).collect();
    let density = dens.iter().min_by_key(|d| (**d as i64 - target.density as i64).abs()).copied();

    let mut out = vec![base.clone()];
    let mut lang_hit = false;
    let wants_lang = |l: &str| target.langs.iter().any(|x| x == l);
    for (n, p) in &rest {
        let keep = match p {
            Part::Base => false,
            Part::Abi(a) => abi.as_deref() == Some(a.as_str()),
            Part::Density(d) => density == Some(*d),
            Part::Lang(l) => {
                let k = wants_lang(l);
                lang_hit |= k;
                k
            }
            Part::Other => true,
        };
        if keep {
            out.push((*n).clone());
        }
    }
    // The phone's language is not shipped: fall back to English so the app still has strings.
    if !lang_hit {
        if let Some((n, _)) = rest.iter().find(|(_, p)| matches!(p, Part::Lang(l) if l == "en")) {
            out.push((*n).clone());
        }
    }
    Ok(out)
}

/// Turns adb / package-manager failure text into something a person can act on.
pub fn friendly_error(text: &str) -> String {
    let t = text;
    let hint = if t.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE") || t.contains("INSTALL_FAILED_SIGNATURE") || t.contains("signatures do not match") {
        "Đã có bản cài với chữ ký khác (ví dụ bản Play Store). Gỡ app cũ rồi cài lại (mất dữ liệu app)."
    } else if t.contains("INSTALL_FAILED_VERSION_DOWNGRADE") {
        "Máy đang có bản mới hơn. Gỡ bản hiện tại trước nếu muốn hạ phiên bản."
    } else if t.contains("INSTALL_FAILED_INSUFFICIENT_STORAGE") {
        "Máy hết dung lượng trống."
    } else if t.contains("INSTALL_FAILED_OLDER_SDK") {
        "App yêu cầu Android mới hơn bản trên máy."
    } else if t.contains("INSTALL_FAILED_NO_MATCHING_ABIS") || t.contains("INSTALL_FAILED_CPU_ABI_INCOMPATIBLE") {
        "App không có bản cho CPU của máy này."
    } else if t.contains("INSTALL_FAILED_DEPRECATED_SDK_VERSION") || t.contains("deprecated SDK") || t.contains("targets an older SDK") {
        "App này nhắm Android quá cũ nên Android 14+ từ chối cài."
    } else if t.contains("INSTALL_FAILED_USER_RESTRICTED") || t.contains("INSTALL_FAILED_VERIFICATION_FAILURE") {
        "Máy chặn cài qua USB. Bật \"Cài đặt qua USB\" / \"Install via USB\" trong Tùy chọn nhà phát triển (Xiaomi, Oppo, Vivo hay có mục này) rồi thử lại."
    } else if t.contains("INSTALL_FAILED_MISSING_SPLIT") {
        "Thiếu một phần (split) của app trong gói này."
    } else if t.contains("INSTALL_PARSE_FAILED") {
        "File APK hỏng hoặc không đọc được."
    } else if t.contains("INSTALL_FAILED_ALREADY_EXISTS") {
        "App đã được cài."
    } else {
        ""
    };
    let first = t.lines().rev().find(|l| l.contains("Failure") || l.contains("Error") || l.contains("error")).unwrap_or(t.lines().last().unwrap_or(""));
    if hint.is_empty() {
        first.trim().to_string()
    } else {
        format!("{hint} ({})", first.trim())
    }
}

/// Opens the Windows file dialog and returns the chosen paths (empty when cancelled).
/// A PowerShell dialog keeps the app free of a dialog plugin and extra permissions.
pub fn pick_files_blocking() -> Result<Vec<String>> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let script = "Add-Type -AssemblyName System.Windows.Forms; \
            $d = New-Object System.Windows.Forms.OpenFileDialog; \
            $d.Filter = 'Android apps (*.apk;*.apkm;*.xapk)|*.apk;*.apkm;*.xapk'; \
            $d.Multiselect = $true; $d.Title = 'YAAT'; \
            $f = New-Object System.Windows.Forms.Form; $f.TopMost = $true; \
            if ($d.ShowDialog($f) -eq 'OK') { $d.FileNames -join \"`n\" }";
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .creation_flags(0x0800_0000)
            .output()?;
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
    }
    #[cfg(not(windows))]
    {
        Err(Error::other("Chọn file chỉ hỗ trợ trên Windows, hãy kéo thả file vào cửa sổ"))
    }
}

/// Reads CPU / density / language from the phone.
pub async fn probe_target(adb: &Adb, serial: &str) -> Target {
    let script = "echo abis=$(getprop ro.product.cpu.abilist); echo density=$(wm density 2>/dev/null | tail -n 1); \
                  echo lcd=$(getprop ro.sf.lcd_density); echo loc=$(getprop persist.sys.locale) $(getprop ro.product.locale) $(getprop persist.sys.language)";
    let text = adb.shell(serial, script).await.unwrap_or_default();
    parse_target(&text)
}

pub fn parse_target(text: &str) -> Target {
    let mut t = Target::default();
    let mut lcd = 0u32;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "abis" => t.abis = v.trim().split(',').filter(|s| !s.is_empty()).map(|s| s.trim().replace('-', "_")).collect(),
            "density" => {
                // "Physical density: 440" or "Override density: 420" (the override wins, it is printed last)
                if let Some(n) = v.rsplit(':').next().and_then(|n| n.trim().parse::<u32>().ok()) {
                    t.density = n;
                }
            }
            "lcd" => lcd = v.trim().parse().unwrap_or(0),
            "loc" => {
                for w in v.split_whitespace() {
                    let lang = w.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
                    if (2..=3).contains(&lang.len()) && !t.langs.contains(&lang) {
                        t.langs.push(lang);
                    }
                }
            }
            _ => {}
        }
    }
    if t.density == 0 {
        t.density = lcd;
    }
    if t.density == 0 {
        t.density = 420;
    }
    if t.abis.is_empty() {
        t.abis = vec!["arm64_v8a".into(), "armeabi_v7a".into()];
    }
    t
}

struct Extracted {
    dir: PathBuf,
    apks: Vec<PathBuf>,
    obb: Vec<(PathBuf, String)>, // local file, path relative to /sdcard/Android/obb/
    package: Option<String>,
}

impl Drop for Extracted {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn safe_file_name(n: &str) -> bool {
    !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | ' '))
}

/// Unzips the entries we need into a fresh temp dir. Runs on a blocking thread.
fn extract_bundle(path: &Path, target: &Target) -> Result<Extracted> {
    let file = fs::File::open(path)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| Error::other(format!("File gói hỏng: {e}")))?;

    // manifest.json (xapk) names the package; info.json (apkm) is not needed.
    let mut package = None;
    if let Ok(mut m) = zip.by_name("manifest.json") {
        let mut s = String::new();
        if m.size() < 1_000_000 && m.read_to_string(&mut s).is_ok() {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                package = v.get("package_name").and_then(|p| p.as_str()).filter(|p| is_safe_token(p)).map(str::to_string);
            }
        }
    }

    let mut apk_names: Vec<String> = Vec::new();
    let mut obb_names: Vec<(usize, String)> = Vec::new();
    for i in 0..zip.len() {
        let f = zip.by_index(i).map_err(|e| Error::other(format!("File gói hỏng: {e}")))?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().replace('\\', "/");
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".apk") && !name.contains('/') {
            apk_names.push(name);
        } else if lower.ends_with(".obb") {
            obb_names.push((i, name));
        }
    }
    if apk_names.is_empty() {
        return Err(Error::other("Không có file .apk nào trong gói"));
    }
    let chosen = select_splits(&apk_names, target, package.as_deref())?;

    let dir = std::env::temp_dir().join(format!("yaat-install-{:016x}", rand::random::<u64>()));
    fs::create_dir_all(&dir)?;
    let mut out = Extracted { dir: dir.clone(), apks: Vec::new(), obb: Vec::new(), package };

    let copy = |zip: &mut zip::ZipArchive<fs::File>, idx: usize, dest: &Path| -> Result<()> {
        let mut f = zip.by_index(idx).map_err(|e| Error::other(format!("File gói hỏng: {e}")))?;
        if f.size() > MAX_ENTRY {
            return Err(Error::other("File trong gói quá lớn"));
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut w = fs::File::create(dest)?;
        std::io::copy(&mut f.by_ref().take(MAX_ENTRY), &mut w)?;
        w.flush()?;
        Ok(())
    };

    for name in &chosen {
        let idx = (0..zip.len()).find(|i| zip.by_index(*i).map(|f| f.name().replace('\\', "/") == *name).unwrap_or(false));
        let Some(idx) = idx else { continue };
        if !safe_file_name(name) {
            return Err(Error::other(format!("Tên file lạ trong gói: {name}")));
        }
        let dest = dir.join(name);
        copy(&mut zip, idx, &dest)?;
        out.apks.push(dest);
    }
    // OBB: `Android/obb/<package>/main.1.<package>.obb` inside the bundle -> same place on the phone.
    for (idx, name) in obb_names {
        let rel = match name.to_ascii_lowercase().find("android/obb/") {
            Some(p) => name[p + "android/obb/".len()..].to_string(),
            None => match &out.package {
                Some(pkg) => format!("{pkg}/{}", name.rsplit('/').next().unwrap_or(&name)),
                None => continue,
            },
        };
        let parts: Vec<&str> = rel.split('/').collect();
        if parts.len() != 2 || !is_safe_token(parts[0]) || !safe_file_name(parts[1]) || parts[1].contains(' ') {
            continue;
        }
        let dest = dir.join("obb").join(parts[0]).join(parts[1]);
        copy(&mut zip, idx, &dest)?;
        out.obb.push((dest, rel));
    }
    Ok(out)
}

/// Installs `path` (apk / apkm / xapk) on `serial`. `on_stage` receives short progress lines.
pub async fn install(adb: &Adb, serial: &str, path: &Path, on_stage: impl Fn(&str)) -> Result<InstallOutcome> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let kind = kind_of(path).ok_or_else(|| Error::other("Chỉ hỗ trợ file .apk, .apkm, .xapk"))?;
    if !path.is_file() {
        return Err(Error::other("Không tìm thấy file"));
    }
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let fail = |msg: String| InstallOutcome { ok: false, message: msg, apks: 0, obb: 0, file: file.clone() };

    match kind {
        Kind::Apk => {
            on_stage("Đang cài APK");
            let p = path.to_string_lossy().to_string();
            let out = adb.run_timeout(&["-s", serial, "install", "-r", &p], INSTALL_TIMEOUT).await?;
            let text = out.text();
            if out.success && text.contains("Success") {
                Ok(InstallOutcome { ok: true, message: "Success".into(), apks: 1, obb: 0, file })
            } else {
                Ok(fail(friendly_error(&text)))
            }
        }
        Kind::Bundle => {
            on_stage("Đang đọc cấu hình máy");
            let target = probe_target(adb, serial).await;
            on_stage("Đang giải nén gói");
            let p = path.to_path_buf();
            let t2 = target.clone();
            let ex = tokio::task::spawn_blocking(move || extract_bundle(&p, &t2))
                .await
                .map_err(|e| Error::other(e.to_string()))??;
            on_stage(&format!("Đang cài {} file APK", ex.apks.len()));
            let strs: Vec<String> = ex.apks.iter().map(|p| p.to_string_lossy().to_string()).collect();
            let mut args: Vec<&str> = vec!["-s", serial, "install-multiple", "-r"];
            args.extend(strs.iter().map(|s| s.as_str()));
            let out = adb.run_timeout(&args, INSTALL_TIMEOUT).await?;
            let text = out.text();
            if !(out.success && text.contains("Success")) {
                return Ok(fail(friendly_error(&text)));
            }
            let mut obb_done = 0;
            for (local, rel) in &ex.obb {
                on_stage(&format!("Đang chép dữ liệu OBB ({}/{})", obb_done + 1, ex.obb.len()));
                let dir = rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                let remote_dir = format!("/sdcard/Android/obb/{dir}");
                adb.shell(serial, &format!("mkdir -p {remote_dir}")).await?;
                let l = local.to_string_lossy().to_string();
                let r = format!("/sdcard/Android/obb/{rel}");
                let o = adb.run_timeout(&["-s", serial, "push", &l, &r], INSTALL_TIMEOUT).await?;
                if !o.success {
                    return Ok(InstallOutcome {
                        ok: false,
                        message: format!("Đã cài app nhưng không chép được OBB: {}", o.text()),
                        apks: ex.apks.len(),
                        obb: obb_done,
                        file,
                    });
                }
                obb_done += 1;
            }
            Ok(InstallOutcome { ok: true, message: "Success".into(), apks: ex.apks.len(), obb: obb_done, file })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn phone() -> Target {
        Target { abis: vec!["arm64_v8a".into(), "armeabi_v7a".into()], density: 440, langs: vec!["vi".into(), "en".into()] }
    }

    #[test]
    fn picks_matching_splits_only() {
        let all = names(&[
            "base.apk",
            "split_config.arm64_v8a.apk",
            "split_config.armeabi_v7a.apk",
            "split_config.x86_64.apk",
            "split_config.mdpi.apk",
            "split_config.xhdpi.apk",
            "split_config.xxhdpi.apk",
            "split_config.xxxhdpi.apk",
            "split_config.en.apk",
            "split_config.vi.apk",
            "split_config.de.apk",
            "split_feature_ar.apk",
        ]);
        let got = select_splits(&all, &phone(), None).unwrap();
        assert_eq!(got[0], "base.apk");
        let set: std::collections::HashSet<_> = got.iter().map(|s| s.as_str()).collect();
        assert!(set.contains("split_config.arm64_v8a.apk") && !set.contains("split_config.armeabi_v7a.apk") && !set.contains("split_config.x86_64.apk"));
        // 440 dpi is closest to 480 (xxhdpi): |440-480| = 40 < |440-320| = 120
        assert!(set.contains("split_config.xxhdpi.apk") && !set.contains("split_config.xhdpi.apk") && !set.contains("split_config.mdpi.apk"));
        assert!(set.contains("split_config.vi.apk") && set.contains("split_config.en.apk") && !set.contains("split_config.de.apk"));
        assert!(set.contains("split_feature_ar.apk"));
    }

    #[test]
    fn xapk_base_named_after_package_and_config_prefix() {
        let all = names(&["com.game.app.apk", "config.arm64_v8a.apk", "config.xxhdpi.apk"]);
        let got = select_splits(&all, &phone(), Some("com.game.app")).unwrap();
        assert_eq!(got, names(&["com.game.app.apk", "config.arm64_v8a.apk", "config.xxhdpi.apk"]));
    }

    #[test]
    fn single_plain_apk_is_the_base() {
        let got = select_splits(&names(&["Some App.apk"]), &phone(), None).unwrap();
        assert_eq!(got, names(&["Some App.apk"]));
    }

    #[test]
    fn falls_back_to_english_and_rejects_missing_abi() {
        let all = names(&["base.apk", "split_config.en.apk", "split_config.de.apk"]);
        let only_fr = Target { langs: vec!["fr".into()], ..phone() };
        let got = select_splits(&all, &only_fr, None).unwrap();
        assert_eq!(got, names(&["base.apk", "split_config.en.apk"]));

        let x86_only = names(&["base.apk", "split_config.x86.apk"]);
        let e = select_splits(&x86_only, &phone(), None).unwrap_err().to_string();
        assert!(e.contains("CPU"));
        assert!(select_splits(&names(&["split_config.en.apk", "split_config.vi.apk"]), &phone(), None).is_err());
    }

    #[test]
    fn parses_phone_target() {
        let t = parse_target("abis=arm64-v8a,armeabi-v7a,armeabi\ndensity=Physical density: 440\nlcd=440\nloc=vi-VN  \n");
        assert_eq!(t.abis, vec!["arm64_v8a", "armeabi_v7a", "armeabi"]);
        assert_eq!(t.density, 440);
        assert_eq!(t.langs, vec!["vi"]);
        let t = parse_target("abis=\ndensity=\nlcd=\nloc=\n");
        assert_eq!(t.density, 420);
        assert!(!t.abis.is_empty());
    }

    #[test]
    fn extension_kinds_and_error_hints() {
        assert_eq!(kind_of(Path::new("a.APK")), Some(Kind::Apk));
        assert_eq!(kind_of(Path::new("a.xapk")), Some(Kind::Bundle));
        assert_eq!(kind_of(Path::new("a.apkm")), Some(Kind::Bundle));
        assert_eq!(kind_of(Path::new("a.zip")), None);
        assert!(friendly_error("Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: x]").contains("chữ ký"));
        assert!(friendly_error("Failure [INSTALL_FAILED_USER_RESTRICTED]").contains("USB"));
    }

    #[test]
    fn extracts_a_bundle_and_obb() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("g.xapk");
        {
            let mut w = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            for (n, body) in [
                ("manifest.json", r#"{"package_name":"com.g.app"}"#),
                ("com.g.app.apk", "base"),
                ("config.arm64_v8a.apk", "abi"),
                ("config.armeabi_v7a.apk", "abi32"),
                ("Android/obb/com.g.app/main.1.com.g.app.obb", "obb"),
                ("../evil.apk", "no"),
            ] {
                w.start_file(n, o).unwrap();
                w.write_all(body.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        let ex = extract_bundle(&path, &phone()).unwrap();
        assert_eq!(ex.apks.len(), 2);
        assert!(ex.apks.iter().all(|p| p.starts_with(&ex.dir)));
        assert_eq!(ex.obb.len(), 1);
        assert_eq!(ex.obb[0].1, "com.g.app/main.1.com.g.app.obb");
        assert_eq!(ex.package.as_deref(), Some("com.g.app"));
        let dir = ex.dir.clone();
        drop(ex);
        assert!(!dir.exists(), "temp dir is removed");
    }
}
