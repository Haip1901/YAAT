use crate::{
    adb::{is_safe_token, Adb},
    error::{Error, Result},
    icons::IconStore,
    uad::{Safety, UadDb},
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PkgKind {
    User,
    System,
}

/// `Uninstalled` = removed for this user (`pm uninstall -k --user N`) but still
/// present on the system image, so it can be restored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PkgState {
    Enabled,
    Disabled,
    Uninstalled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub package: String,
    pub kind: PkgKind,
    pub state: PkgState,
    pub version_code: u64,
    pub label: Option<String>,
    pub has_icon: bool,
    pub version_name: Option<String>,
    /// Bytes shown to the user: apk + data + cache when Android reports it, else the apk files only.
    pub size_bytes: Option<u64>,
    /// True when `size_bytes` includes data and cache.
    pub size_total: bool,
    pub safety: Safety,
    pub uad_list: Option<String>,
    pub description: Option<String>,
    pub dependencies: Vec<String>,
    pub needed_by: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawPackage {
    pub name: String,
    pub kind: Option<PkgKind>,
    pub state: Option<PkgState>,
    pub version_code: u64,
}

/// One round-trip to the device: all lists in a single shell script.
fn list_script(user: u32) -> String {
    format!(
        "echo @@all; pm list packages -u --user {u} 2>/dev/null; \
         echo @@installed; pm list packages --user {u} 2>/dev/null; \
         echo @@disabled; pm list packages -d --user {u} 2>/dev/null; \
         echo @@system; pm list packages -s -u --user {u} 2>/dev/null; \
         echo @@versions; pm list packages -u --show-versioncode --user {u} 2>/dev/null",
        u = user
    )
}

fn sections(text: &str) -> HashMap<&str, Vec<&str>> {
    let mut map: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut cur = "";
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix("@@") {
            cur = name;
            map.entry(cur).or_default();
        } else if let Some(rest) = line.strip_prefix("package:") {
            map.entry(cur).or_default().push(rest);
        }
    }
    map
}

/// `package:com.foo` or `package:com.foo versionCode:12` (also tolerates `-f` paths).
fn pkg_name(entry: &str) -> &str {
    let first = entry.split_whitespace().next().unwrap_or("");
    // with -f: "/data/app/~~xx==/com.foo-1/base.apk=com.foo" - names never contain '='
    first.rsplit_once('=').map(|(_, n)| n).unwrap_or(first)
}

pub fn parse_package_lists(text: &str) -> Vec<RawPackage> {
    let s = sections(text);
    let names = |k: &str| -> Vec<&str> {
        s.get(k).map(|v| v.iter().map(|e| pkg_name(e)).collect()).unwrap_or_default()
    };
    let installed: HashSet<&str> = names("installed").into_iter().collect();
    let disabled: HashSet<&str> = names("disabled").into_iter().collect();
    let system: HashSet<&str> = names("system").into_iter().collect();
    let mut versions: HashMap<&str, u64> = HashMap::new();
    for e in s.get("versions").into_iter().flatten() {
        if let Some((_, v)) = e.split_once("versionCode:") {
            let code = v.split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(0);
            versions.insert(pkg_name(e), code);
        }
    }
    // If the device printed nothing for "installed" something is off (old pm); treat all as installed.
    let have_installed = !installed.is_empty();

    let mut out: Vec<RawPackage> = names("all")
        .into_iter()
        .map(|n| {
            let state = if have_installed && !installed.contains(n) {
                PkgState::Uninstalled
            } else if disabled.contains(n) {
                PkgState::Disabled
            } else {
                PkgState::Enabled
            };
            RawPackage {
                name: n.to_string(),
                kind: Some(if system.contains(n) { PkgKind::System } else { PkgKind::User }),
                state: Some(state),
                version_code: versions.get(n).copied().unwrap_or(0),
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

pub async fn load_apps(
    adb: &Adb,
    serial: &str,
    user: u32,
    uad: &UadDb,
    icons: &IconStore,
) -> Result<Vec<AppInfo>> {
    let text = adb.shell(serial, &list_script(user)).await?;
    let raw = parse_package_lists(&text);
    if raw.is_empty() {
        return Err(Error::Adb(
            "Không đọc được danh sách ứng dụng. Kiểm tra thiết bị đã cấp quyền USB debugging.".into(),
        ));
    }
    Ok(raw
        .into_iter()
        .map(|r| {
            let u = uad.get(&r.name);
            let meta = icons.meta(&r.name);
            let (size_bytes, size_total) = match &meta {
                Some(m) if m.total_bytes > 0 => (Some(m.total_bytes as u64), true),
                Some(m) if m.apk_bytes > 0 => (Some(m.apk_bytes as u64), false),
                _ => (None, false),
            };
            AppInfo {
                label: icons.label(&r.name),
                has_icon: icons.has_icon(&r.name),
                version_name: meta.and_then(|m| m.version_name),
                size_bytes,
                size_total,
                safety: u.map(|e| e.safety).unwrap_or(Safety::Unknown),
                uad_list: u.map(|e| e.list.clone()),
                description: u.map(|e| e.description.clone()).filter(|d| !d.is_empty()),
                dependencies: u.map(|e| e.dependencies.clone()).unwrap_or_default(),
                needed_by: u.map(|e| e.needed_by.clone()).unwrap_or_default(),
                package: r.name,
                kind: r.kind.unwrap_or(PkgKind::User),
                state: r.state.unwrap_or(PkgState::Enabled),
                version_code: r.version_code,
            }
        })
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// `pm uninstall -k --user N` (reversible with Restore)
    Uninstall,
    /// `pm disable-user --user N`
    Disable,
    Enable,
    /// `cmd package install-existing --user N`
    Restore,
    /// `pm uninstall --user N` (user data removed, NOT restorable). For adware cleanup.
    Remove,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResult {
    pub package: String,
    pub ok: bool,
    pub message: String,
}

fn command_for(action: Action, user: u32, pkg: &str) -> String {
    match action {
        Action::Uninstall => format!("pm uninstall -k --user {user} {pkg}"),
        Action::Remove => format!("pm uninstall --user {user} {pkg}"),
        Action::Disable => format!("pm disable-user --user {user} {pkg}"),
        Action::Enable => format!("pm enable --user {user} {pkg}"),
        // install-existing needs 'cmd package' on 9+, falls back to 'pm' on older; enable afterwards
        // because restored packages can come back disabled.
        Action::Restore => format!(
            "(cmd package install-existing --user {user} {pkg} 2>&1 || pm install-existing --user {user} {pkg} 2>&1) && pm enable --user {user} {pkg} 2>&1"
        ),
    }
}

fn is_success(action: Action, out: &str) -> bool {
    match action {
        Action::Uninstall | Action::Remove => out.contains("Success"),
        Action::Disable | Action::Enable => out.contains("new state:"),
        Action::Restore => out.contains("installed for user") || out.contains("new state:"),
    }
}

/// Parses the `@@pkg` delimited output of `run_actions`.
pub fn parse_action_output(action: Action, packages: &[String], text: &str) -> Vec<ActionResult> {
    let mut chunks: HashMap<&str, String> = HashMap::new();
    let mut cur: Option<&str> = None;
    for line in text.lines() {
        if let Some(p) = line.trim().strip_prefix("@@") {
            cur = Some(p);
            chunks.entry(p).or_default();
        } else if let Some(c) = cur {
            let e = chunks.entry(c).or_default();
            e.push_str(line);
            e.push('\n');
        }
    }
    packages
        .iter()
        .map(|p| {
            let out = chunks.get(p.as_str()).map(|s| s.trim().to_string()).unwrap_or_default();
            let ok = is_success(action, &out);
            ActionResult {
                package: p.clone(),
                ok,
                message: if out.is_empty() { "Không có phản hồi từ thiết bị".into() } else { out },
            }
        })
        .collect()
}

/// Runs `action` for each package, 40 per adb call. `progress` is called after every chunk.
pub async fn run_actions(
    adb: &Adb,
    serial: &str,
    user: u32,
    action: Action,
    packages: &[String],
    mut progress: impl FnMut(&[ActionResult]),
) -> Result<Vec<ActionResult>> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    if let Some(bad) = packages.iter().find(|p| !is_safe_token(p)) {
        return Err(Error::other(format!("Tên gói không hợp lệ: {bad}")));
    }
    let mut all = Vec::with_capacity(packages.len());
    for chunk in packages.chunks(40) {
        let script = chunk
            .iter()
            .map(|p| format!("echo @@{p}; {}", command_for(action, user, p)))
            .collect::<Vec<_>>()
            .join("; ");
        let text = adb.shell_timeout(serial, &script, std::time::Duration::from_secs(120)).await?;
        let res = parse_action_output(action, chunk, &text);
        progress(&res);
        all.extend(res);
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "@@all\npackage:com.a\npackage:com.b\npackage:com.c\npackage:com.d\n\
@@installed\npackage:com.a\npackage:com.b\npackage:com.d\n\
@@disabled\npackage:com.b\n\
@@system\npackage:com.a\npackage:com.c\n\
@@versions\npackage:com.a versionCode:10\npackage:com.b versionCode:20\n";

    #[test]
    fn derives_state_and_kind() {
        let p = parse_package_lists(SAMPLE);
        let get = |n: &str| p.iter().find(|x| x.name == n).unwrap().clone();
        assert_eq!(get("com.a").state, Some(PkgState::Enabled));
        assert_eq!(get("com.a").kind, Some(PkgKind::System));
        assert_eq!(get("com.a").version_code, 10);
        assert_eq!(get("com.b").state, Some(PkgState::Disabled));
        assert_eq!(get("com.c").state, Some(PkgState::Uninstalled));
        assert_eq!(get("com.d").kind, Some(PkgKind::User));
        assert_eq!(get("com.d").version_code, 0);
    }

    #[test]
    fn path_with_equals_signs() {
        assert_eq!(pkg_name("/data/app/~~ab==/com.foo-1==/base.apk=com.foo"), "com.foo");
        assert_eq!(pkg_name("com.foo versionCode:3"), "com.foo");
    }

    #[test]
    fn action_output_parsing() {
        let pk = vec!["com.a".to_string(), "com.b".to_string()];
        let out = "@@com.a\nSuccess\n@@com.b\nFailure [DELETE_FAILED_DEVICE_POLICY_MANAGER]\n";
        let r = parse_action_output(Action::Uninstall, &pk, out);
        assert!(r[0].ok);
        assert!(!r[1].ok);
        assert!(r[1].message.contains("DELETE_FAILED"));
        let r = parse_action_output(Action::Disable, &pk, "@@com.a\nPackage com.a new state: disabled-user\n");
        assert!(r[0].ok && !r[1].ok);
    }

    #[test]
    fn rejects_shell_injection() {
        assert!(!is_safe_token("com.a; rm -rf /"));
        assert!(is_safe_token("com.google.android.apps.maps"));
    }
}
