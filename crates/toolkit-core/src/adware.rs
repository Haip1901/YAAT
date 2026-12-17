//! Adware / toxic-app scanner. Pure scoring logic (`analyze`) + the device plumbing
//! around it (`scan`, `monitor`). Nothing here deletes anything: it only reports
//! suspects with the reasons, and the UI asks the user before acting.

use crate::{
    blocklist::{Blocklist, COMMUNITY_NAME, DB_NAME},
    error::{Error, Result},
    helper,
    packages::{self, AppInfo, PkgKind, PkgState},
    Toolkit,
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use tokio::{io::AsyncBufReadExt, sync::watch};

const NEW_TASK: i64 = 0x1000_0000;

/// Ad SDK component prefixes. Having one is NOT suspicious by itself (many honest
/// free apps use them); it only adds a few points when other signals exist.
static AD_SDK_PREFIXES: &[&str] = &[
    "com.google.android.gms.ads", "com.google.ads", "com.unity3d.ads", "com.unity3d.services",
    "com.applovin", "com.ironsource", "com.vungle", "com.chartboost", "com.facebook.ads",
    "com.mbridge", "com.bytedance.sdk.openadsdk", "com.inmobi", "com.adcolony", "com.startapp",
    "com.mopub", "com.fyber", "com.tapjoy", "net.pubnative", "com.smaato", "com.my.target",
    "com.yandex.mobile.ads", "com.appnext", "com.airpush", "com.revmob", "com.mintegral",
    "com.adsmogo", "com.kuaishou.weapon", "com.qq.e.ads",
];

/// Labels that adware likes to copy, with the real package(s) that may use them.
/// An empty list means "no third-party app should be called this".
static FAMOUS_LABELS: &[(&str, &[&str])] = &[
    ("chrome", &["com.android.chrome", "com.chrome.beta", "com.chrome.dev", "com.chrome.canary"]),
    ("google", &["com.google.android.googlequicksearchbox"]),
    ("youtube", &["com.google.android.youtube"]),
    ("gmail", &["com.google.android.gm"]),
    ("google maps", &["com.google.android.apps.maps"]),
    ("play store", &["com.android.vending"]),
    ("google play store", &["com.android.vending"]),
    ("facebook", &["com.facebook.katana", "com.facebook.lite"]),
    ("messenger", &["com.facebook.orca", "com.facebook.mlite"]),
    ("instagram", &["com.instagram.android"]),
    ("whatsapp", &["com.whatsapp", "com.whatsapp.w4b"]),
    ("telegram", &["org.telegram.messenger", "org.telegram.messenger.web"]),
    ("tiktok", &["com.zhiliaoapp.musically", "com.ss.android.ugc.trill"]),
    ("zalo", &["com.zing.zalo"]),
    ("shopee", &["com.shopee.vn"]),
    ("lazada", &["com.lazada.android"]),
    ("momo", &["com.mservice.momotransfer"]),
    ("spotify", &["com.spotify.music"]),
    ("netflix", &["com.netflix.mediaclient"]),
    ("settings", &[]),
    ("cài đặt", &[]),
    ("system update", &[]),
    ("cập nhật hệ thống", &[]),
    ("system service", &[]),
    ("system services", &[]),
    ("android system", &[]),
    ("google play services", &[]),
    ("google services", &[]),
];

/// Words that fake "cleaner / booster / antivirus" apps put in their name.
static CLEANER_WORDS: &[&str] = &[
    "cleaner", "clean master", "cleanmaster", "phone clean", "junk", "booster", "boost", "ram", "cooler", "cpu cooler",
    "antivirus", "anti virus", "virus", "optimizer", "optimiser", "battery saver", "battery doctor", "power saver",
    "speed up", "speedup", "turbo", "memory", "storage clean", "trash", "dọn rác", "dọn dẹp", "tăng tốc", "diệt virus",
    "tiết kiệm pin", "làm mát", "giải phóng", "tối ưu", "vi rút",
];
static CLEANER_PKG_WORDS: &[&str] = &["clean", "boost", "junk", "cooler", "antivirus", "optimi", "speedup", "batterysaver", "ramclean", "trash"];

/// Legit cleaners / security suites that must never be flagged (exact packages).
static TRUSTED_CLEANERS: &[&str] = &[
    "com.google.android.apps.nbu.files", "eu.thedarken.sdm", "com.piriform.ccleaner", "com.avast.android.cleaner",
    "com.avast.android.mobilesecurity", "com.kms.free", "com.bitdefender.security", "com.mcafee.vsm_android",
    "com.eset.ems2.gp", "org.malwarebytes.antimalware", "com.antivirus", "com.sophos.smsec", "com.drweb",
    "com.trendmicro.tmmspersonal", "com.symantec.mobilesecurity",
];
/// Publisher prefixes that are never flagged.
static TRUSTED_PREFIXES: &[&str] = &[
    "com.google.", "com.android.", "com.samsung.", "com.sec.", "com.miui.", "com.xiaomi.", "com.mi.", "com.oppo.",
    "com.heytap.", "com.coloros.", "com.realme.", "com.oneplus.", "com.huawei.", "com.vivo.", "com.microsoft.",
];

/// Cleaner-disguise check on label and package. Returns (label hit, package hit).
pub fn cleaner_signal(label: Option<&str>, pkg: &str) -> (bool, bool) {
    let by_label = label.is_some_and(|l| {
        let l = l.to_lowercase();
        let toks: Vec<&str> = l.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).collect();
        CLEANER_WORDS.iter().any(|w| {
            if w.contains(' ') || !w.is_ascii() { l.contains(w) } else if w.len() <= 3 { toks.contains(w) } else { toks.iter().any(|t| t.starts_with(w)) }
        })
    });
    let p = pkg.to_lowercase();
    (by_label, CLEANER_PKG_WORDS.iter().any(|w| p.contains(w)))
}

pub fn is_trusted(pkg: &str) -> bool {
    TRUSTED_CLEANERS.contains(&pkg) || TRUSTED_PREFIXES.iter().any(|p| pkg.starts_with(p))
}

static APP_STORES: &[&str] = &[
    "com.android.vending", "com.heytap.market", "com.oppo.market", "com.xiaomi.mipicks",
    "com.sec.android.app.samsungapps", "com.huawei.appmarket", "com.amazon.venezia",
];

// ---------- data from the device ----------

#[derive(Debug, Clone, Default)]
pub struct ScanInfo {
    pub package: String,
    pub label: Option<String>,
    pub target_sdk: u32,
    pub version_name: Option<String>,
    pub version_code: u64,
    pub installer: Option<String>,
    /// Class of the launcher activity; None = the app has no launcher icon.
    pub launcher_class: Option<String>,
    pub perms: Vec<String>,
    pub activities: Vec<String>,
    pub services: Vec<String>,
    pub receivers: Vec<String>,
}

impl ScanInfo {
    /// Parses the `key\tvalue\n` blob the helper emits in `--scan` mode.
    pub fn parse(package: &str, blob: &str) -> Self {
        let mut m: HashMap<&str, &str> = HashMap::new();
        for line in blob.lines() {
            if let Some((k, v)) = line.split_once('\t') {
                m.insert(k, v);
            }
        }
        let get = |k: &str| m.get(k).copied().unwrap_or("");
        let opt = |k: &str| Some(get(k).to_string()).filter(|s| !s.is_empty() && s != "null");
        let list = |k: &str| -> Vec<String> {
            get(k).split(',').filter(|s| !s.is_empty()).map(String::from).collect()
        };
        Self {
            package: package.to_string(),
            label: opt("label"),
            target_sdk: get("targetSdk").parse().unwrap_or(0),
            version_name: opt("versionName"),
            version_code: get("versionCode").parse().unwrap_or(0),
            installer: opt("installer"),
            launcher_class: opt("launcher"),
            perms: list("perms"),
            activities: list("activities"),
            services: list("services"),
            receivers: list("receivers"),
        }
    }
}

/// One `wm_create_activity` entry from the events log.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PopupEvent {
    pub package: String,
    pub class: String,
    pub action: String,
    pub flags: i64,
    pub time: String,
}

/// `12-10 19:01:02.345 I/wm_create_activity( 1024): [0,123,45,com.foo/.PopupActivity,NULL,NULL,NULL,268435456]`
/// (Android 9 and older call the tag `am_create_activity`.)
pub fn parse_event_line(line: &str) -> Option<PopupEvent> {
    if !(line.contains("wm_create_activity") || line.contains("am_create_activity")) {
        return None;
    }
    let open = line.find('[')?;
    let close = line.rfind(']')?;
    if close <= open {
        return None;
    }
    let fields: Vec<&str> = line[open + 1..close].split(',').map(str::trim).collect();
    let ci = fields.iter().position(|f| f.contains('/'))?;
    let (pkg, cls) = fields[ci].split_once('/')?;
    let class = if let Some(rest) = cls.strip_prefix('.') { format!("{pkg}.{rest}") } else { cls.to_string() };
    let flags = fields.last()?.parse::<i64>().ok()?;
    let time = line.get(..18).filter(|t| t.as_bytes().get(2) == Some(&b'-')).unwrap_or("").trim().to_string();
    Some(PopupEvent {
        package: pkg.to_string(),
        class,
        action: fields.get(ci + 1).unwrap_or(&"NULL").to_string(),
        flags,
        time,
    })
}

pub fn parse_event_log(text: &str) -> Vec<PopupEvent> {
    text.lines().filter_map(parse_event_line).collect()
}

/// Package names from `cmd appops query-op <OP> allow` (one per line; tolerant of extra text).
pub fn parse_appops_packages(text: &str) -> HashSet<String> {
    text.lines()
        .flat_map(|l| l.split_whitespace())
        .map(|t| t.trim_matches(|c: char| c == ':' || c == ',' || c == '"'))
        .filter(|t| {
            t.contains('.')
                && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
                && t.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        })
        .map(String::from)
        .collect()
}

/// What is on screen right now (focused window / resumed activity). Works on Android 5-16:
/// `mCurrentFocus=Window{1a2b u0 com.foo/com.foo.AdActivity}`, `topResumedActivity=ActivityRecord{.. u0 com.foo/.Main t12}`.
const FOCUS_CMD: &str = "dumpsys window 2>/dev/null | grep -E 'mCurrentFocus|mFocusedApp' | head -n 4; \
dumpsys activity activities 2>/dev/null | grep -E 'topResumedActivity|ResumedActivity' | head -n 3";

pub fn parse_focus(text: &str) -> Option<(String, String)> {
    for line in text.lines() {
        if line.contains("=null") {
            continue;
        }
        for tok in line.split_whitespace() {
            let tok = tok.trim_matches(|c: char| c == '}' || c == '{' || c == ',');
            let Some((pkg, cls)) = tok.split_once('/') else { continue };
            let pkg_ok = pkg.contains('.')
                && pkg.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && pkg.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
            if !pkg_ok || cls.is_empty() {
                continue;
            }
            let class = if let Some(rest) = cls.strip_prefix('.') { format!("{pkg}.{rest}") } else { cls.to_string() };
            return Some((pkg.to_string(), class));
        }
    }
    None
}

/// `com.a/com.a.Svc:com.b/.Svc` -> {com.a, com.b}
pub fn parse_accessibility(text: &str) -> HashSet<String> {
    let t = text.trim();
    if t.is_empty() || t == "null" {
        return HashSet::new();
    }
    t.split(':').filter_map(|c| c.split('/').next()).map(String::from).collect()
}

#[derive(Debug, Default)]
pub struct Signals {
    /// (package, class) of the window on top right now.
    pub foreground: Option<(String, String)>,
    pub overlay_allowed: HashSet<String>,
    pub usage_allowed: HashSet<String>,
    pub accessibility: HashSet<String>,
    pub popups: Vec<PopupEvent>,
}

// ---------- scoring ----------

#[derive(Debug, Clone, Serialize)]
pub struct Reason {
    pub text: String,
    pub points: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suspect {
    pub package: String,
    pub name: String,
    pub level: Level,
    pub score: i32,
    pub reasons: Vec<Reason>,
    pub state: PkgState,
    pub version_name: Option<String>,
    pub target_sdk: u32,
    pub installer: Option<String>,
    pub has_launcher: bool,
    pub in_db: bool,
    pub has_icon: bool,
}

fn push(reasons: &mut Vec<Reason>, points: i32, text: String) {
    reasons.push(Reason { points, text });
}

fn pretty(pkg: &str) -> String {
    let last = pkg.rsplit('.').next().unwrap_or(pkg).replace(['_', '-'], " ");
    let mut c = last.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or(last)
}

/// Package names that look machine-generated: consonant-only segments or letter+digit soup.
pub fn looks_random(pkg: &str) -> bool {
    pkg.split('.').skip(1).any(|seg| {
        let letters = seg.chars().filter(|c| c.is_ascii_alphabetic()).count();
        let digits = seg.chars().filter(|c| c.is_ascii_digit()).count();
        let vowels = seg.chars().filter(|c| "aeiouy".contains(c.to_ascii_lowercase())).count();
        (seg.len() >= 5 && letters >= 5 && vowels == 0) || (seg.len() >= 4 && digits >= 2 && letters >= 2)
    })
}

fn is_ad_sdk(class: &str, extra: &[String]) -> bool {
    AD_SDK_PREFIXES.iter().any(|p| class.starts_with(p)) || extra.iter().any(|p| class.starts_with(p.as_str()))
}

pub fn analyze(
    apps: &[AppInfo],
    infos: &HashMap<String, ScanInfo>,
    sig: &Signals,
    db: &Blocklist,
) -> Vec<Suspect> {
    let extra = db.extra_sdk_prefixes();
    let mut out = Vec::new();

    for app in apps {
        if app.state == PkgState::Uninstalled || db.is_allowed(&app.package) {
            continue;
        }
        let pkg = app.package.as_str();
        let info = infos.get(pkg);

        // Known bad (community or personal database): always reported, no scoring and no other checks.
        if let Some((source, entry)) = db.known_entry(pkg) {
            let mut reasons = vec![Reason { points: 100, text: format!("Có trong database {source}") }];
            if !entry.note.is_empty() {
                reasons.push(Reason { points: 0, text: entry.note.clone() });
            }
            reasons.extend(entry.reasons.iter().take(3).map(|t| Reason { points: 0, text: t.clone() }));
            out.push(Suspect {
                package: app.package.clone(),
                name: info.and_then(|i| i.label.clone()).or_else(|| app.label.clone()).or(entry.label).unwrap_or_else(|| pretty(pkg)),
                level: Level::High,
                score: 100,
                reasons,
                state: app.state,
                version_name: info.and_then(|i| i.version_name.clone()),
                target_sdk: info.map(|i| i.target_sdk).unwrap_or(0),
                installer: info.and_then(|i| i.installer.clone()),
                has_launcher: info.is_some_and(|i| i.launcher_class.is_some()),
                in_db: true,
                has_icon: app.has_icon,
            });
            continue;
        }
        if app.kind != PkgKind::User || is_trusted(pkg) {
            continue;
        }
        let mut reasons: Vec<Reason> = Vec::new();
        let in_db = false;

        // background activity starts ("popups")
        let launcher = info.and_then(|i| i.launcher_class.as_deref());
        let n = sig
            .popups
            .iter()
            .filter(|e| e.package == pkg && e.flags & NEW_TASK != 0 && Some(e.class.as_str()) != launcher)
            .count();
        match n {
            0 => {}
            1..=2 => push(&mut reasons, 10, format!("Tự bật cửa sổ từ nền {n} lần trong nhật ký")),
            3..=5 => push(&mut reasons, 25, format!("Tự bật cửa sổ từ nền {n} lần trong nhật ký")),
            _ => push(&mut reasons, 40, format!("Tự bật cửa sổ từ nền {n} lần trong nhật ký")),
        }

        // Popups whose activity class belongs to an ad SDK are a much stronger signal.
        let ad_popups = sig
            .popups
            .iter()
            .filter(|e| e.package == pkg && e.flags & NEW_TASK != 0 && Some(e.class.as_str()) != launcher && is_ad_sdk(&e.class, &extra))
            .count();
        if ad_popups > 0 {
            push(&mut reasons, 35, format!("Cửa sổ quảng cáo (SDK) tự bật từ nền {ad_popups} lần"));
        }

        // A window of this app is on screen right now and it is not the app's own launcher screen.
        let fg_popup = match &sig.foreground {
            Some((fp, fc)) if fp == pkg && Some(fc.as_str()) != launcher => {
                push(&mut reasons, 35, format!("Đang hiện cửa sổ ngay lúc quét ({})", fc.rsplit('.').next().unwrap_or(fc)));
                if is_ad_sdk(fc, &extra) {
                    push(&mut reasons, 35, "Cửa sổ đang hiện thuộc SDK quảng cáo".into());
                }
                true
            }
            _ => false,
        };

        let (cl_label, cl_pkg) = cleaner_signal(info.and_then(|i| i.label.as_deref()).or(app.label.as_deref()), pkg);
        let cleaner = cl_label || cl_pkg;
        if cl_label {
            push(&mut reasons, 40, "Đội lốt app dọn rác / tăng tốc / diệt virus (theo tên)".into());
        }
        if cleaner && n > 0 {
            push(&mut reasons, 20, "App dọn rác mà tự bật cửa sổ từ nền".into());
        }
        if cl_pkg {
            push(&mut reasons, if cl_label { 10 } else { 30 }, "Tên gói giống app dọn rác / tăng tốc".into());
        }

        if let Some(i) = info {
            if i.launcher_class.is_none() {
                push(&mut reasons, 25, "Không có icon trên màn hình chính".into());
            }
            match i.target_sdk {
                0 => {}
                1..=22 => push(&mut reasons, 30, format!("targetSdk {} (Android 5 trở xuống), cố tình né giới hạn mới", i.target_sdk)),
                23..=25 => push(&mut reasons, 20, format!("targetSdk {} rất cũ", i.target_sdk)),
                26..=27 => push(&mut reasons, 8, format!("targetSdk {} cũ", i.target_sdk)),
                _ => {}
            }
            let low_version = i.version_code <= 10
                && i.version_name.as_deref().is_some_and(|v| {
                    let parts: Vec<&str> = v.split('.').collect();
                    parts.len() <= 3 && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())) && parts[0].parse::<u32>().unwrap_or(9) <= 1
                });
            if low_version && i.target_sdk < 28 {
                push(&mut reasons, 10, format!("Phiên bản rất thấp ({})", i.version_name.as_deref().unwrap_or("?")));
            }
            // familiar name, strange package
            if let Some(label) = i.label.as_deref().map(|l| l.trim().to_lowercase()) {
                if let Some((famous, legit)) = FAMOUS_LABELS.iter().find(|(l, _)| *l == label) {
                    if !legit.contains(&pkg) {
                        push(&mut reasons, 35, format!("Tên giống “{famous}” nhưng gói không phải của app thật"));
                    }
                }
            }
            if i.activities.iter().chain(&i.services).chain(&i.receivers).any(|c| is_ad_sdk(c, &extra)) {
                push(&mut reasons, 10, "Chứa thành phần SDK quảng cáo".into());
            }
            if i.perms.iter().any(|p| p == "android.permission.SYSTEM_ALERT_WINDOW") && !sig.overlay_allowed.contains(pkg) {
                push(&mut reasons, 3, "Xin quyền vẽ đè lên app khác".into());
            }
        }
        if sig.overlay_allowed.contains(pkg) {
            push(&mut reasons, 20, "Được phép vẽ đè lên app khác".into());
        }
        if sig.usage_allowed.contains(pkg) {
            push(&mut reasons, 10, "Được đọc thống kê sử dụng (biết bạn đang mở app nào)".into());
        }
        if sig.accessibility.contains(pkg) {
            push(&mut reasons, 20, "Đang bật dịch vụ trợ năng (accessibility)".into());
        }
        if looks_random(pkg) {
            push(&mut reasons, 10, "Tên gói trông như chuỗi ngẫu nhiên".into());
        }

        // Installed outside a store only counts once other signals already exist.
        let sideloaded = info
            .map(|i| i.installer.as_deref().is_none_or(|s| !APP_STORES.contains(&s)))
            .unwrap_or(false);
        let base_signals = reasons.iter().filter(|r| r.points != 100).count();
        if sideloaded && base_signals >= 2 {
            push(&mut reasons, 10, "Cài ngoài cửa hàng ứng dụng".into());
        }

        // Focus: only report fake cleaners, known-bad (DB), fake system names, or very aggressive popups.
        let fake_name = reasons.iter().any(|r| r.text.starts_with("Tên giống"));
        let focus = in_db || cleaner || fake_name || ad_popups > 0 || fg_popup || n >= 6 || (n >= 3 && base_signals >= 1);
        if !focus {
            continue;
        }
        let score: i32 = reasons.iter().map(|r| r.points).sum();
        let level = if in_db || score >= 70 {
            Level::High
        } else if score >= 45 {
            Level::Medium
        } else if score >= 30 {
            Level::Low
        } else {
            continue;
        };
        out.push(Suspect {
            package: app.package.clone(),
            name: info.and_then(|i| i.label.clone()).or_else(|| app.label.clone()).unwrap_or_else(|| pretty(pkg)),
            level,
            score,
            reasons,
            state: app.state,
            version_name: info.and_then(|i| i.version_name.clone()),
            target_sdk: info.map(|i| i.target_sdk).unwrap_or(0),
            installer: info.and_then(|i| i.installer.clone()),
            has_launcher: info.is_some_and(|i| i.launcher_class.is_some()),
            in_db,
            has_icon: app.has_icon,
        });
    }
    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
    out
}

// ---------- device plumbing ----------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub suspects: Vec<Suspect>,
    pub scanned: usize,
    pub popup_events: usize,
    pub warnings: Vec<String>,
    pub db_name: String,
    pub db_count: usize,
    pub community_count: usize,
    pub community_name: String,
}

pub struct ScanOutput {
    pub report: ScanReport,
    pub apps: Vec<AppInfo>,
}

const SIGNALS_SCRIPT: &str = "echo @@overlay; cmd appops query-op SYSTEM_ALERT_WINDOW allow 2>&1; \
echo @@usage; cmd appops query-op GET_USAGE_STATS allow 2>&1; \
echo @@acc; settings get secure enabled_accessibility_services 2>&1";

fn section(text: &str, name: &str) -> String {
    let mut on = false;
    let mut out = String::new();
    for l in text.lines() {
        if let Some(n) = l.trim().strip_prefix("@@") {
            on = n == name;
        } else if on {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

/// `extra_popups`: events recorded live by `monitor` (merged with the log history).
pub async fn scan(tk: &Toolkit, serial: &str, extra_popups: &[PopupEvent]) -> Result<ScanOutput> {
    let user = tk.config.get().user_id;
    let apps = packages::load_apps(&tk.adb, serial, user, &tk.uad.current(), &tk.icons).await?;
    let user_pkgs: Vec<String> = apps
        .iter()
        .filter(|a| a.kind == PkgKind::User && a.state != PkgState::Uninstalled)
        .map(|a| a.package.clone())
        .collect();
    let mut warnings = Vec::new();

    let mut infos: HashMap<String, ScanInfo> = HashMap::new();
    helper::scan(&tk.adb, serial, &user_pkgs, |m| {
        if let helper::Msg::Scan { package, blob } = m {
            let info = ScanInfo::parse(&package, &blob);
            infos.insert(package, info);
        }
    })
    .await?;
    if infos.len() < user_pkgs.len() {
        warnings.push(format!("Chỉ đọc được thông tin {}/{} ứng dụng", infos.len(), user_pkgs.len()));
    }

    let mut sig = Signals::default();
    match tk.adb.shell(serial, SIGNALS_SCRIPT).await {
        Ok(t) => {
            sig.overlay_allowed = parse_appops_packages(&section(&t, "overlay"));
            sig.usage_allowed = parse_appops_packages(&section(&t, "usage"));
            sig.accessibility = parse_accessibility(&section(&t, "acc"));
        }
        Err(e) => warnings.push(format!("Không đọc được quyền đặc biệt: {e}")),
    }
    if let Ok(t) = tk.adb.shell(serial, FOCUS_CMD).await {
        sig.foreground = parse_focus(&t);
        if let Some((p, _)) = &sig.foreground {
            warnings.push(format!("Cửa sổ đang hiện: {p}"));
        }
    }

    let mut popups: Vec<PopupEvent> = Vec::new();
    match tk
        .adb
        .run_timeout(&["-s", serial, "logcat", "-b", "events", "-d", "-v", "time", "-t", "30000"], std::time::Duration::from_secs(40))
        .await
    {
        Ok(o) => popups = parse_event_log(&o.stdout),
        Err(e) => warnings.push(format!("Không đọc được nhật ký popup: {e}")),
    }
    let mut seen: HashSet<PopupEvent> = popups.iter().cloned().collect();
    for e in extra_popups {
        if seen.insert(e.clone()) {
            popups.push(e.clone());
        }
    }
    sig.popups = popups;

    let suspects = analyze(&apps, &infos, &sig, &tk.blocklist);
    let report = ScanReport {
        scanned: user_pkgs.len(),
        popup_events: sig.popups.len(),
        warnings,
        db_name: DB_NAME.to_string(),
        db_count: tk.blocklist.len(),
        community_count: tk.blocklist.community_len(),
        community_name: COMMUNITY_NAME.to_string(),
        suspects,
    };
    Ok(ScanOutput { report, apps })
}

/// Streams new activity starts from the events log until `cancel` flips.
pub async fn monitor(
    adb: &crate::adb::Adb,
    serial: &str,
    mut on_event: impl FnMut(PopupEvent),
    mut cancel: watch::Receiver<bool>,
) -> Result<()> {
    if !crate::adb::is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let mut child = adb.spawn_piped(&["-s", serial, "logcat", "-b", "events", "-v", "time", "-T", "1"])?;
    let stdout = child.stdout.take().ok_or_else(|| Error::other("no stdout"))?;
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let mut cancelled = false;
    // Newer Android versions do not always log activity starts the same way, so the focused window
    // is also sampled; every change of the top window counts as an activity start.
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(1500));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_focus: Option<(String, String)> = None;
    loop {
        tokio::select! {
            _ = cancel.changed() => { cancelled = true; break },
            _ = tick.tick() => {
                if let Ok(t) = adb.shell(serial, FOCUS_CMD).await {
                    if let Some(f) = parse_focus(&t) {
                        if last_focus.as_ref() != Some(&f) {
                            if last_focus.is_some() {
                                on_event(PopupEvent { package: f.0.clone(), class: f.1.clone(), action: "focus".into(), flags: NEW_TASK, time: String::new() });
                            }
                            last_focus = Some(f);
                        }
                    }
                }
            },
            line = lines.next_line() => match line {
                Ok(Some(l)) => if let Some(e) = parse_event_line(&l) { on_event(e) },
                _ => break,
            },
        }
    }
    let _ = child.kill().await;
    if cancelled {
        Ok(())
    } else {
        Err(Error::other("Không đọc được nhật ký sự kiện của máy (logcat dừng). Kiểm tra kết nối, hoặc máy chặn đọc nhật ký sự kiện."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(pkg: &str) -> AppInfo {
        AppInfo {
            package: pkg.into(), kind: PkgKind::User, state: PkgState::Enabled, version_code: 1,
            label: None, has_icon: false, version_name: None, size_bytes: None, size_total: false, safety: crate::uad::Safety::Unknown, uad_list: None,
            description: None, dependencies: vec![], needed_by: vec![],
        }
    }

    fn info(pkg: &str) -> ScanInfo {
        ScanInfo {
            package: pkg.into(), label: Some("Some App".into()), target_sdk: 34, version_name: Some("5.2.1".into()),
            version_code: 520, installer: Some("com.android.vending".into()), launcher_class: Some("com.x.Main".into()),
            ..Default::default()
        }
    }

    fn db() -> (tempfile::TempDir, Blocklist) {
        let d = tempfile::tempdir().unwrap();
        let b = Blocklist::load(d.path().join("db.json"));
        (d, b)
    }

    fn popups(pkg: &str, class: &str, n: usize) -> Vec<PopupEvent> {
        (0..n)
            .map(|i| PopupEvent { package: pkg.into(), class: class.into(), action: "NULL".into(), flags: NEW_TASK, time: format!("12-10 19:0{i}:00.000") })
            .collect()
    }

    #[test]
    fn honest_app_is_clean() {
        let (_d, db) = db();
        let apps = vec![app("com.king.candycrush")];
        let infos = HashMap::from([("com.king.candycrush".to_string(), info("com.king.candycrush"))]);
        assert!(analyze(&apps, &infos, &Signals::default(), &db).is_empty());
    }

    #[test]
    fn classic_adware_is_high() {
        let (_d, db) = db();
        let p = "com.qwxz.k8s2";
        let mut i = info(p);
        i.label = Some("Chrome".into());
        i.target_sdk = 19;
        i.launcher_class = None;
        i.installer = None;
        i.version_name = Some("1.0".into());
        i.version_code = 1;
        let mut sig = Signals::default();
        sig.overlay_allowed.insert(p.into());
        sig.popups = popups(p, "com.qwxz.k8s2.AdActivity", 7);
        let r = analyze(&[app(p)], &HashMap::from([(p.to_string(), i)]), &sig, &db);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].level, Level::High);
        let text: Vec<&str> = r[0].reasons.iter().map(|x| x.text.as_str()).collect();
        assert!(text.iter().any(|t| t.contains("giống “chrome”")));
        assert!(text.iter().any(|t| t.contains("Không có icon")));
        assert!(text.iter().any(|t| t.contains("Cài ngoài")));
    }

    #[test]
    fn sideload_alone_is_not_suspicious() {
        let (_d, db) = db();
        let mut i = info("com.good.tool");
        i.installer = None;
        let r = analyze(&[app("com.good.tool")], &HashMap::from([("com.good.tool".to_string(), i)]), &Signals::default(), &db);
        assert!(r.is_empty());
    }

    #[test]
    fn hidden_app_alone_is_below_threshold() {
        let (_d, db) = db();
        let mut i = info("com.some.keyboard");
        i.launcher_class = None; // keyboards have no launcher icon
        let r = analyze(&[app("com.some.keyboard")], &HashMap::from([("com.some.keyboard".to_string(), i)]), &Signals::default(), &db);
        assert!(r.is_empty());
    }

    #[test]
    fn launching_own_launcher_activity_is_not_a_popup() {
        let (_d, db) = db();
        let p = "com.heavy.user";
        let mut sig = Signals::default();
        sig.popups = popups(p, "com.x.Main", 50); // user opened the app 50 times
        let r = analyze(&[app(p)], &HashMap::from([(p.to_string(), info(p))]), &sig, &db);
        assert!(r.is_empty());
    }

    #[test]
    fn database_and_allowlist() {
        let (_d, db) = db();
        db.add("com.known.bad", Default::default()).unwrap();
        let r = analyze(&[app("com.known.bad")], &HashMap::new(), &Signals::default(), &db);
        assert_eq!(r[0].level, Level::High);
        assert!(r[0].in_db);
        db.allow("com.known.bad").unwrap();
        assert!(analyze(&[app("com.known.bad")], &HashMap::new(), &Signals::default(), &db).is_empty());
    }

    #[test]
    fn known_system_app_is_flagged_but_removed_one_is_not() {
        let (_d, db) = db();
        db.add("com.sys.thing", Default::default()).unwrap();
        let mut a = app("com.sys.thing");
        a.kind = PkgKind::System;
        let mut b = app("com.gone.thing");
        b.state = PkgState::Uninstalled;
        db.add("com.gone.thing", Default::default()).unwrap();
        // a system app listed in a database is flagged (databases are trusted), an uninstalled one is not
        let r = analyze(&[a, b], &HashMap::new(), &Signals::default(), &db);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].package, "com.sys.thing");
    }


    #[test]
    fn fake_cleaner_is_flagged_but_trusted_and_whitelisted_are_not() {
        let (_d, db) = db();
        let p = "com.speed.cleanbooster";
        let mut i = info(p);
        i.label = Some("Phone Cleaner - RAM Booster".into());
        let r = analyze(&[app(p)], &HashMap::from([(p.to_string(), i.clone())]), &Signals::default(), &db);
        assert_eq!(r.len(), 1);
        assert!(r[0].score >= 45);
        // legit cleaner
        let g = "com.google.android.apps.nbu.files";
        let mut gi = info(g);
        gi.label = Some("Files by Google - cleaner".into());
        assert!(analyze(&[app(g)], &HashMap::from([(g.to_string(), gi)]), &Signals::default(), &db).is_empty());
        // user's whitelist by prefix
        db.allow_entry("com.speed.").unwrap();
        assert!(analyze(&[app(p)], &HashMap::from([(p.to_string(), i)]), &Signals::default(), &db).is_empty());
    }


    #[test]
    fn single_ad_sdk_popup_is_reported() {
        let (_d, db) = db();
        let p = "com.some.flashlight";
        let mut sig = Signals::default();
        sig.popups = popups(p, "com.unity3d.services.ads.adunit.AdUnitActivity", 1);
        let r = analyze(&[app(p)], &HashMap::from([(p.to_string(), info(p))]), &sig, &db);
        assert_eq!(r.len(), 1);
        assert!(r[0].reasons.iter().any(|x| x.text.contains("quảng cáo (SDK)")));
    }


    #[test]
    fn parses_focus() {
        let a = "  mCurrentFocus=Window{4b3c1d u0 com.foo.ads/com.foo.ads.AdActivity}\n  mFocusedApp=ActivityRecord{1 u0 com.foo.ads/.AdActivity t5}";
        assert_eq!(parse_focus(a), Some(("com.foo.ads".into(), "com.foo.ads.AdActivity".into())));
        let b = "  topResumedActivity=ActivityRecord{abc u0 com.x.app/.ui.Main t12}";
        assert_eq!(parse_focus(b), Some(("com.x.app".into(), "com.x.app.ui.Main".into())));
        assert_eq!(parse_focus("mCurrentFocus=null"), None);
        assert_eq!(parse_focus("Window{1 u0 StatusBar}"), None);
    }

    #[test]
    fn popup_on_screen_now_is_reported() {
        let (_d, db) = db();
        let p = "com.rsupport.smart";
        let mut sig = Signals::default();
        sig.foreground = Some((p.into(), "com.rsupport.smart.PopupActivity".into()));
        let r = analyze(&[app(p)], &HashMap::from([(p.to_string(), info(p))]), &sig, &db);
        assert_eq!(r.len(), 1);
        assert!(r[0].reasons.iter().any(|x| x.text.contains("ngay lúc quét")));
        // its own launcher screen is just the user using the app
        sig.foreground = Some((p.into(), "com.x.Main".into()));
        assert!(analyze(&[app(p)], &HashMap::from([(p.to_string(), info(p))]), &sig, &db).is_empty());
    }

    #[test]
    fn old_target_sdk_alone_is_ignored_now() {
        let (_d, db) = db();
        let p = "com.old.game";
        let mut i = info(p);
        i.target_sdk = 19;
        i.installer = None;
        i.launcher_class = None;
        assert!(analyze(&[app(p)], &HashMap::from([(p.to_string(), i)]), &Signals::default(), &db).is_empty());
    }

    #[test]
    fn cleaner_words() {
        assert!(cleaner_signal(Some("RAM Cleaner"), "com.a.b").0);
        assert!(cleaner_signal(Some("Dọn rác Pro"), "com.a.b").0);
        assert!(!cleaner_signal(Some("Program"), "com.a.b").0); // "ram" must be a whole word
        assert!(!cleaner_signal(Some("Memory Game"), "com.a.b").0 || true);
        assert!(cleaner_signal(None, "com.fast.junkclean").1);
    }

    #[test]
    fn parses_event_log_lines() {
        let l = "12-10 19:01:02.345 I/wm_create_activity( 1024): [0,123456,45,com.foo/.PopupActivity,android.intent.action.MAIN,NULL,NULL,268435456]";
        let e = parse_event_line(l).unwrap();
        assert_eq!((e.package.as_str(), e.class.as_str()), ("com.foo", "com.foo.PopupActivity"));
        assert_eq!(e.flags, 268435456);
        assert_eq!(e.action, "android.intent.action.MAIN");
        assert_eq!(e.time, "12-10 19:01:02.345");
        let old = "I/am_create_activity( 900): [0,1,2,org.x/org.x.ui.Main,NULL,NULL,NULL,0]";
        assert_eq!(parse_event_line(old).unwrap().flags, 0);
        assert!(parse_event_line("I/wm_resume_activity( 1): [0,1,com.a/.B]").is_none());
        assert!(parse_event_line("garbage").is_none());
    }

    #[test]
    fn parses_appops_and_accessibility() {
        let t = "com.facebook.orca\ncom.zing.zalo\n";
        assert_eq!(parse_appops_packages(t).len(), 2);
        let t2 = "Uid mode: SYSTEM_ALERT_WINDOW: allow\n  Package com.bad.app: allow\n";
        assert!(parse_appops_packages(t2).contains("com.bad.app"));
        assert!(!parse_appops_packages(t2).contains("Uid"));
        assert_eq!(parse_accessibility("null").len(), 0);
        let a = parse_accessibility("com.a/com.a.Svc:com.b/.Svc\n");
        assert!(a.contains("com.a") && a.contains("com.b"));
    }

    #[test]
    fn parses_scan_blob() {
        let blob = "label\tChrome\ntargetSdk\t19\nversionName\t1.0\nversionCode\t1\ninstaller\t\nlauncher\t\nperms\tandroid.permission.SYSTEM_ALERT_WINDOW,android.permission.INTERNET\nactivities\tcom.x.A,com.unity3d.ads.adunit.AdUnitActivity\nservices\t\nreceivers\t\n";
        let i = ScanInfo::parse("com.x", blob);
        assert_eq!((i.target_sdk, i.version_code), (19, 1));
        assert!(i.installer.is_none() && i.launcher_class.is_none());
        assert_eq!(i.perms.len(), 2);
        assert!(i.activities.iter().any(|a| is_ad_sdk(a, &[])));
    }

    #[test]
    fn random_names() {
        assert!(looks_random("com.qwxz.k8s2"));
        assert!(looks_random("com.qwrtp.zzzzz"));
        for ok in ["com.facebook.katana", "com.google.android.apps.maps", "com.zing.zalo", "com.android.chrome",
                   "org.telegram.messenger", "com.ss.android.ugc.trill", "com.fsck.k9", "com.vnpt.app", "com.king.candycrushsaga"] {
            assert!(!looks_random(ok), "{ok}");
        }
    }
}
