//! Thin command layer: validate, call toolkit-core, emit events. No business logic here.

use crate::state::AppState;
use toolkit_core::Toolkit;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{mpsc, watch};
use toolkit_core::{
    adware::{self, ScanReport},
    backup::{self, BackupMeta, RestoreMode},
    blocklist::DbEntry,
    config::Config,
    device::{self, Device},
    helper,
    packages::{self, Action, ActionResult, AppInfo, PkgKind, PkgState},
    uad::UpdateOutcome,
    wifi::{self, PairTarget, QrSession, WifiEvent},
    Error, Result,
};

type St<'a> = State<'a, AppState>;

// ---------- adb / devices / config ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdbStatus {
    ok: bool,
    path: Option<String>,
    version: Option<String>,
    error: Option<String>,
    helper_available: bool,
    too_old: bool,
    server_port: u16,
}

#[tauri::command]
pub async fn adb_status(state: St<'_>) -> Result<AdbStatus> {
    let helper_available = helper::available();
    Ok(match state.tk.adb.resolve() {
        Ok(p) => {
            let version = state.tk.adb.version().await.ok();
            let too_old = version.as_deref().is_some_and(toolkit_core::adb::is_too_old);
            AdbStatus { ok: true, path: Some(p.display().to_string()), version, error: None, helper_available, too_old, server_port: state.tk.adb.server_port() }
        }
        Err(e) => AdbStatus { ok: false, path: None, version: None, error: Some(e.to_string()), helper_available, too_old: false, server_port: state.tk.adb.server_port() },
    })
}

#[tauri::command]
pub async fn list_devices(state: St<'_>) -> Result<Vec<Device>> {
    device::list(&state.tk.adb).await
}

#[tauri::command]
pub fn get_config(state: St<'_>) -> Config {
    state.tk.config.get()
}

#[tauri::command]
pub fn set_config(state: St<'_>, config: Config) -> Result<Config> {
    state.tk.adb.set_path(config.adb_path.clone().filter(|s| !s.trim().is_empty()).map(Into::into));
    state.tk.adb.set_server_port(config.adb_server_port);
    state.tk.adb.set_managed_dir(config.auto_platform_tools.then(|| toolkit_core::platform_tools::managed_dir(&state.tk.paths.root)));
    state.tk.config.set(config.clone())?;
    Ok(config)
}

// ---------- apps ----------

fn rank(a: &AppInfo) -> u8 {
    // fetch order: user apps first, then enabled system apps, disabled, removed
    match (a.kind, a.state) {
        (PkgKind::User, _) => 0,
        (_, PkgState::Enabled) => 1,
        (_, PkgState::Disabled) => 2,
        (_, PkgState::Uninstalled) => 3,
    }
}

#[tauri::command]
pub async fn list_apps(state: St<'_>, serial: String) -> Result<Vec<AppInfo>> {
    let tk = &state.tk;
    let apps = packages::load_apps(&tk.adb, &serial, tk.config.get().user_id, &tk.uad.current(), &tk.icons).await?;
    state
        .last_apps
        .lock()
        .unwrap()
        .insert(serial, apps.iter().map(|a| (a.package.clone(), a.version_code, rank(a))).collect());
    Ok(apps)
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct IconReady {
    package: String,
    label: Option<String>,
    has_icon: bool,
    version_name: Option<String>,
    size_bytes: Option<u64>,
    size_total: bool,
}

#[derive(Serialize, Clone)]
struct IconsProgress {
    done: usize,
    total: usize,
}

/// Starts a background icon fetch and returns immediately. Progress arrives as
/// `icons:ready` (batches) and `icons:progress` events, then `icons:done`.
#[tauri::command]
pub async fn fetch_icons(app: AppHandle, state: St<'_>, serial: String) -> Result<usize> {
    let tk = state.tk.clone();
    if !helper::available() || !tk.config.get().fetch_icons {
        return Ok(0);
    }
    let mut todo: Vec<(String, u64, u8)> = state
        .last_apps
        .lock()
        .unwrap()
        .get(&serial)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|(p, v, _)| tk.icons.needs_fetch(p, *v))
        .collect();
    if todo.is_empty() || !state.icon_jobs.lock().unwrap().insert(serial.clone()) {
        return Ok(0);
    }
    todo.sort_by_key(|(_, _, r)| *r);
    let total = todo.len();

    let app2 = app.clone();
    let serial2 = serial.clone();
    tauri::async_runtime::spawn(async move {
        let versions: std::collections::HashMap<String, u64> =
            todo.iter().map(|(p, v, _)| (p.clone(), *v)).collect();
        let names: Vec<String> = todo.into_iter().map(|(p, _, _)| p).collect();
        let mut batch: Vec<IconReady> = Vec::new();
        let mut done = 0usize;
        let mut last_emit = std::time::Instant::now();

        let result = helper::fetch(&tk.adb, &serial2, &names, |msg| {
            done += 1;
            match msg {
                helper::Msg::Icon { package, label, png, meta } => {
                    let v = versions.get(&package).copied().unwrap_or(0);
                    let has_icon = !png.is_empty();
                    let version_name = Some(meta.version_name.clone()).filter(|s| !s.is_empty());
                    let (size_bytes, size_total) = if meta.total_bytes > 0 {
                        (Some(meta.total_bytes as u64), true)
                    } else if meta.apk_bytes > 0 {
                        (Some(meta.apk_bytes as u64), false)
                    } else {
                        (None, false)
                    };
                    let m = toolkit_core::icons::AppMeta { version_name: version_name.clone(), apk_bytes: meta.apk_bytes, total_bytes: meta.total_bytes };
                    let _ = tk.icons.put(&package, v, Some(label.clone()), has_icon.then_some(&png[..]), Some(m));
                    batch.push(IconReady { package, label: Some(label), has_icon, version_name, size_bytes, size_total });
                }
                helper::Msg::Failed { package, .. } => {
                    let v = versions.get(&package).copied().unwrap_or(0);
                    let _ = tk.icons.put(&package, v, None, None, None);
                }
                helper::Msg::Scan { .. } => {}
            }
            if batch.len() >= 20 || last_emit.elapsed().as_millis() > 400 {
                if !batch.is_empty() {
                    let _ = app2.emit("icons:ready", std::mem::take(&mut batch));
                }
                let _ = app2.emit("icons:progress", IconsProgress { done, total });
                last_emit = std::time::Instant::now();
            }
        })
        .await;

        if !batch.is_empty() {
            let _ = app2.emit("icons:ready", std::mem::take(&mut batch));
        }
        let _ = tk.icons.flush();
        if let Err(e) = result {
            let _ = app2.emit("icons:error", e.to_string());
        }
        let _ = app2.emit("icons:done", ());
        if let Some(s) = app2.try_state::<AppState>() {
            s.icon_jobs.lock().unwrap().remove(&serial2);
        }
    });
    Ok(total)
}

#[tauri::command]
pub fn clear_icon_cache(state: St<'_>) -> Result<()> {
    state.tk.icons.clear()
}

#[derive(Serialize, Clone)]
struct ActionProgress {
    done: usize,
    total: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyOutcome {
    results: Vec<ActionResult>,
    backup: Option<BackupMeta>,
}

fn model_of(devs: &[Device], serial: &str) -> Option<String> {
    devs.iter().find(|d| d.serial == serial).map(|d| d.display_name())
}

async fn auto_backup(state: &AppState, serial: &str, why: &str) -> Result<BackupMeta> {
    let tk = &state.tk;
    let user = tk.config.get().user_id;
    let apps = packages::load_apps(&tk.adb, serial, user, &tk.uad.current(), &tk.icons).await?;
    let model = device::list(&tk.adb).await.ok().and_then(|d| model_of(&d, serial));
    tk.backups.create(&format!("Tự động: {why}"), serial, model, user, &apps, true)
}

#[tauri::command]
pub async fn apply_action(
    app: AppHandle,
    state: St<'_>,
    serial: String,
    packages: Vec<String>,
    action: Action,
) -> Result<ApplyOutcome> {
    let tk = &state.tk;
    let cfg = tk.config.get();
    let mut backup = None;
    if cfg.auto_backup_before_change && matches!(action, Action::Uninstall | Action::Disable) {
        // A failed safety backup must stop the change, not be silently skipped.
        backup = Some(auto_backup(&state, &serial, &format!("trước khi {:?} {} ứng dụng", action, packages.len()).to_lowercase()).await?);
    }
    let total = packages.len();
    let mut done = 0usize;
    let results = packages::run_actions(&tk.adb, &serial, cfg.user_id, action, &packages, |chunk| {
        done += chunk.len();
        let _ = app.emit("action:progress", ActionProgress { done, total });
    })
    .await?;
    Ok(ApplyOutcome { results, backup })
}

// ---------- backups ----------

#[tauri::command]
pub fn list_backups(state: St<'_>) -> Vec<BackupMeta> {
    state.tk.backups.list()
}

#[tauri::command]
pub async fn create_backup(state: St<'_>, serial: String, name: String) -> Result<BackupMeta> {
    let tk = &state.tk;
    let user = tk.config.get().user_id;
    let apps = packages::load_apps(&tk.adb, &serial, user, &tk.uad.current(), &tk.icons).await?;
    let model = device::list(&tk.adb).await.ok().and_then(|d| model_of(&d, &serial));
    let name = if name.trim().is_empty() { "Backup thủ công".to_string() } else { name.trim().to_string() };
    tk.backups.create(&name, &serial, model, user, &apps, false)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOutcome {
    planned: usize,
    results: Vec<ActionResult>,
    safety_backup: Option<BackupMeta>,
}

#[tauri::command]
pub async fn restore_backup(
    app: AppHandle,
    state: St<'_>,
    serial: String,
    id: String,
    mode: RestoreMode,
) -> Result<RestoreOutcome> {
    let tk = &state.tk;
    let cfg = tk.config.get();
    let file = tk.backups.load(&id)?;
    let current = packages::load_apps(&tk.adb, &serial, cfg.user_id, &tk.uad.current(), &tk.icons).await?;
    let plan = backup::plan_restore(&file, &current, mode);
    if plan.is_empty() {
        return Ok(RestoreOutcome { planned: 0, results: vec![], safety_backup: None });
    }
    let safety = if mode == RestoreMode::Exact && cfg.auto_backup_before_change {
        Some(auto_backup(&state, &serial, "trước khi khôi phục chính xác").await?)
    } else {
        None
    };

    // Group consecutive same-action items so each group is one adb call, keeping order.
    let total = plan.len();
    let mut done = 0usize;
    let mut results = Vec::with_capacity(total);
    let mut i = 0;
    while i < plan.len() {
        let action = plan[i].action;
        let mut j = i;
        let mut pkgs = Vec::new();
        while j < plan.len() && plan[j].action == action {
            pkgs.push(plan[j].package.clone());
            j += 1;
        }
        let r = packages::run_actions(&tk.adb, &serial, cfg.user_id, action, &pkgs, |chunk| {
            done += chunk.len();
            let _ = app.emit("action:progress", ActionProgress { done, total });
        })
        .await?;
        results.extend(r);
        i = j;
    }
    Ok(RestoreOutcome { planned: total, results, safety_backup: safety })
}

#[tauri::command]
pub fn delete_backup(state: St<'_>, id: String) -> Result<()> {
    state.tk.backups.delete(&id)
}

#[tauri::command]
pub fn rename_backup(state: St<'_>, id: String, name: String) -> Result<()> {
    state.tk.backups.rename(&id, name.trim())
}

#[tauri::command]
pub fn backups_dir(state: St<'_>) -> String {
    state.tk.backups.dir().display().to_string()
}

// ---------- UAD list ----------

#[tauri::command]
pub fn uad_info(state: St<'_>) -> usize {
    state.tk.uad.current().len()
}

#[tauri::command]
pub async fn uad_update(state: St<'_>) -> Result<UpdateOutcome> {
    state.tk.uad.update().await
}

// ---------- wireless adb ----------

#[tauri::command]
pub async fn wifi_qr_start(app: AppHandle, state: St<'_>) -> Result<QrSession> {
    let session = wifi::new_qr_session();
    let (cancel_tx, cancel_rx) = watch::channel(false);
    // Starting a new session cancels the previous one.
    if let Some(prev) = state.qr_cancel.lock().unwrap().replace(cancel_tx) {
        let _ = prev.send(true);
    }
    let (tx, mut rx) = mpsc::unbounded_channel::<WifiEvent>();
    let app_events = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(e) = rx.recv().await {
            let _ = app_events.emit("wifi:event", e);
        }
    });

    let tk = state.tk.clone();
    let s2 = session.clone();
    tauri::async_runtime::spawn(async move {
        let outcome = wifi::qr_pair(&tk.adb, &s2, tx.clone(), cancel_rx).await;
        let final_event = match outcome {
            Ok(serial) => WifiEvent { stage: "done", message: format!("Đã kết nối {serial}"), serial: Some(serial) },
            Err(Error::Cancelled) => return,
            Err(e) => WifiEvent { stage: "error", message: e.to_string(), serial: None },
        };
        let _ = tx.send(final_event);
    });
    Ok(session)
}

#[tauri::command]
pub fn wifi_qr_cancel(state: St<'_>) {
    if let Some(tx) = state.qr_cancel.lock().unwrap().take() {
        let _ = tx.send(true);
    }
}

/// Starts listing phones that show a pairing code; emits `wifi:pairing` with the full list on every change.
#[tauri::command]
pub fn wifi_scan_start(app: AppHandle, state: St<'_>) {
    let (cancel_tx, cancel_rx) = watch::channel(false);
    if let Some(prev) = state.scan_cancel.lock().unwrap().replace(cancel_tx) {
        let _ = prev.send(true);
    }
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<PairTarget>>();
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(list) = rx.recv().await {
            let _ = a.emit("wifi:pairing", list);
        }
    });
    let tk = state.tk.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = wifi::browse_pairing(&tk.adb, tx, cancel_rx).await {
            let _ = app.emit("wifi:pairing-error", e.to_string());
        }
    });
}

#[tauri::command]
pub fn wifi_scan_stop(state: St<'_>) {
    if let Some(tx) = state.scan_cancel.lock().unwrap().take() {
        let _ = tx.send(true);
    }
}

/// Pair with a discovered phone using only the 6-digit code, then connect. Returns the new serial.
#[tauri::command]
pub async fn wifi_pair_code(state: St<'_>, ip: String, port: u16, code: String) -> Result<String> {
    let target = PairTarget { name: String::new(), ip, port };
    wifi::pair_with_code(&state.tk.adb, &target, &code).await
}

#[tauri::command]
pub async fn wifi_pair_manual(state: St<'_>, addr: String, code: String) -> Result<String> {
    wifi::pair_manual(&state.tk.adb, addr.trim(), code.trim()).await
}

#[tauri::command]
pub async fn wifi_connect(state: St<'_>, addr: String) -> Result<String> {
    let addr = addr.trim().to_string();
    let r = wifi::connect(&state.tk.adb, &addr).await?;
    remember_fixed(&state.tk, &addr);
    Ok(r)
}

/// Remember fixed tcpip addresses (not random wireless-debugging ports) for auto-reconnect.
fn remember_fixed(tk: &Toolkit, addr: &str) {
    let cfg = tk.config.get();
    let fixed = addr.rsplit_once(':').and_then(|(_, p)| p.parse::<u16>().ok()) == Some(cfg.tcpip_port);
    if fixed && !cfg.wifi_known.iter().any(|k| k == addr) {
        let a = addr.to_string();
        let _ = tk.config.update(|c| c.wifi_known.push(a));
    }
}

#[tauri::command]
pub async fn wifi_diagnose(state: St<'_>) -> Result<wifi::Diagnosis> {
    Ok(wifi::diagnose(&state.tk.adb, &state.tk.config.get().wifi_known).await)
}

#[tauri::command]
pub async fn wifi_disconnect(state: St<'_>, addr: String) -> Result<()> {
    wifi::disconnect(&state.tk.adb, addr.trim()).await
}

#[tauri::command]
pub async fn wifi_tcpip(state: St<'_>, serial: String) -> Result<String> {
    let port = state.tk.config.get().tcpip_port;
    let addr = wifi::enable_tcpip(&state.tk.adb, &serial, port).await?;
    remember_fixed(&state.tk, &addr);
    Ok(addr)
}

// ---------- ad / toxic app scanner ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbInfo {
    name: &'static str,
    path: String,
    count: usize,
    community: usize,
    community_name: &'static str,
    allow: Vec<String>,
}

fn db_info(tk: &toolkit_core::Toolkit) -> DbInfo {
    DbInfo { name: toolkit_core::blocklist::DB_NAME, path: tk.blocklist.path().display().to_string(), count: tk.blocklist.len(), community: tk.blocklist.community_len(), community_name: toolkit_core::blocklist::COMMUNITY_NAME, allow: tk.blocklist.allow_list() }
}

#[tauri::command]
pub async fn ads_scan(state: St<'_>, serial: String) -> Result<ScanReport> {
    let extra = state.popups.lock().unwrap().clone();
    let out = adware::scan(&state.tk, &serial, &extra).await?;
    state
        .last_apps
        .lock()
        .unwrap()
        .insert(serial.clone(), out.apps.iter().map(|a| (a.package.clone(), a.version_code, rank(a))).collect());
    state.last_suspects.lock().unwrap().insert(serial, out.report.suspects.clone());
    Ok(out.report)
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AdsAction {
    Disable,
    Enable,
    Remove,
}

/// Disable / re-enable / remove suspects. No backup here by design; removed
/// packages are added to the personal database.
#[tauri::command]
pub async fn ads_apply(state: St<'_>, serial: String, packages: Vec<String>, action: AdsAction) -> Result<Vec<ActionResult>> {
    let tk = &state.tk;
    let act = match action {
        AdsAction::Disable => Action::Disable,
        AdsAction::Enable => Action::Enable,
        AdsAction::Remove => Action::Remove,
    };
    let results = packages::run_actions(&tk.adb, &serial, tk.config.get().user_id, act, &packages, |_| {}).await?;
    if action == AdsAction::Remove {
        let known = state.last_suspects.lock().unwrap().get(&serial).cloned().unwrap_or_default();
        for r in results.iter().filter(|r| r.ok) {
            let s = known.iter().find(|s| s.package == r.package);
            let entry = DbEntry {
                label: s.map(|s| s.name.clone()),
                note: "Gỡ bằng nút Xoá quảng cáo".into(),
                reasons: s.map(|s| s.reasons.iter().map(|x| x.text.clone()).collect()).unwrap_or_default(),
                added: 0,
            };
            tk.blocklist.add(&r.package, entry)?;
        }
    }
    Ok(results)
}

/// "This one is fine": never flag it again.
#[tauri::command]
pub fn ads_ignore(state: St<'_>, package: String) -> Result<DbInfo> {
    state.tk.blocklist.allow(&package)?;
    Ok(db_info(&state.tk))
}

#[tauri::command]
pub fn ads_allow_add(state: St<'_>, entry: String) -> Result<DbInfo> {
    state.tk.blocklist.allow_entry(&entry)?;
    Ok(db_info(&state.tk))
}

#[tauri::command]
pub fn ads_allow_remove(state: St<'_>, entry: String) -> Result<DbInfo> {
    state.tk.blocklist.unallow(&entry)?;
    Ok(db_info(&state.tk))
}

#[tauri::command]
pub fn ads_db_info(state: St<'_>) -> DbInfo {
    db_info(&state.tk)
}

#[tauri::command]
pub fn ads_db_export(state: St<'_>) -> String {
    state.tk.blocklist.export_json()
}

#[tauri::command]
pub fn ads_db_add(state: St<'_>, package: String, note: String) -> Result<DbInfo> {
    state.tk.blocklist.add(&package, DbEntry { note: note.trim().to_string(), ..Default::default() })?;
    Ok(db_info(&state.tk))
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct MonitorStatus {
    running: bool,
    events: usize,
    packages: usize,
}

fn monitor_status(state: &AppState, running: bool) -> MonitorStatus {
    let p = state.popups.lock().unwrap();
    let pk: std::collections::HashSet<&str> = p.iter().map(|e| e.package.as_str()).collect();
    MonitorStatus { running, events: p.len(), packages: pk.len() }
}

/// Records every activity start while running; the next scan merges them in.
#[tauri::command]
pub async fn ads_monitor_start(app: AppHandle, state: St<'_>, serial: String) -> Result<()> {
    let (tx, rx) = watch::channel(false);
    if let Some(prev) = state.monitor_cancel.lock().unwrap().replace(tx) {
        let _ = prev.send(true);
    }
    let tk = state.tk.clone();
    let app2 = app.clone();
    let _ = app.emit("ads:monitor", monitor_status(&state, true));
    tauri::async_runtime::spawn(async move {
        let app3 = app2.clone();
        let res = adware::monitor(&tk.adb, &serial, move |e| {
            if let Some(s) = app3.try_state::<AppState>() {
                {
                    let mut p = s.popups.lock().unwrap();
                    p.push(e);
                    if p.len() > 3000 {
                        p.drain(..500);
                    }
                }
                let _ = app3.emit("ads:monitor", monitor_status(&s, true));
            }
        }, rx)
        .await;
        if let Some(s) = app2.try_state::<AppState>() {
            let _ = app2.emit("ads:monitor", monitor_status(&s, false));
        }
        if let Err(e) = res {
            let _ = app2.emit("ads:monitor-error", e.to_string());
        }
    });
    Ok(())
}

#[tauri::command]
pub fn ads_monitor_stop(state: St<'_>) {
    if let Some(tx) = state.monitor_cancel.lock().unwrap().take() {
        let _ = tx.send(true);
    }
}

// ---------- platform-tools + firewall ----------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolsStatus {
    managed_path: String,
    installed: bool,
    checked_at: u64,
}

fn tools_status_of(tk: &Toolkit) -> ToolsStatus {
    ToolsStatus {
        managed_path: toolkit_core::platform_tools::managed_dir(&tk.paths.root).display().to_string(),
        installed: toolkit_core::platform_tools::managed_adb(&tk.paths.root).is_file(),
        checked_at: toolkit_core::platform_tools::load_meta(&tk.paths.root).checked_at,
    }
}

#[tauri::command]
pub fn tools_status(state: St<'_>) -> ToolsStatus {
    tools_status_of(&state.tk)
}

/// Downloads the newest platform-tools if Google has a newer one. `force` ignores the 12h throttle.
#[tauri::command]
pub async fn tools_update(state: St<'_>, force: bool) -> Result<toolkit_core::platform_tools::UpdateOutcome> {
    run_tools_update(state.tk.clone(), force).await
}

pub async fn run_tools_update(tk: std::sync::Arc<Toolkit>, force: bool) -> Result<toolkit_core::platform_tools::UpdateOutcome> {
    let root = tk.paths.root.clone();
    let adb = tk.adb.clone();
    tauri::async_runtime::spawn_blocking(move || toolkit_core::platform_tools::update_blocking(&root, force, || adb.kill_server_blocking()))
        .await
        .map_err(|e| Error::other(e.to_string()))?
}

fn firewall_programs(tk: &Toolkit) -> Result<Vec<std::path::PathBuf>> {
    Ok(toolkit_core::firewall::programs(&tk.adb.resolve()?))
}

// ---------- app version / updates ----------

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[tauri::command]
pub fn app_version() -> &'static str {
    APP_VERSION
}

#[tauri::command]
pub async fn update_check() -> Result<toolkit_core::update::UpdateInfo> {
    toolkit_core::update::check(APP_VERSION.to_string()).await
}

/// Downloads the installer from this repo's releases, starts it and closes the app so it can be replaced.
#[tauri::command]
pub async fn update_install(app: AppHandle, asset_url: String) -> Result<()> {
    toolkit_core::update::download_and_run(asset_url).await?;
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    app.exit(0);
    Ok(())
}

/// Opens one of YAAT's own GitHub pages in the default browser (anything else is refused).
#[tauri::command]
pub fn open_url(url: String) -> Result<()> {
    if !toolkit_core::update::valid_page_url(&url) {
        return Err(Error::other("Link không hợp lệ"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer.exe").arg(&url).creation_flags(0x0800_0000).spawn()?;
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
    }
    Ok(())
}

#[tauri::command]
pub async fn firewall_status(state: St<'_>) -> Result<toolkit_core::firewall::FirewallStatus> {
    let progs = firewall_programs(&state.tk)?;
    let root = state.tk.paths.root.clone();
    tauri::async_runtime::spawn_blocking(move || toolkit_core::firewall::status(&root, &progs))
        .await
        .map_err(|e| Error::other(e.to_string()))?
}

/// Shows one UAC prompt, then removes block rules and adds allow rules for the app and adb.
#[tauri::command]
pub async fn firewall_fix(state: St<'_>) -> Result<toolkit_core::firewall::FirewallStatus> {
    let progs = firewall_programs(&state.tk)?;
    let root = state.tk.paths.root.clone();
    tauri::async_runtime::spawn_blocking(move || {
        toolkit_core::firewall::fix(&root, &progs)?;
        toolkit_core::firewall::status(&root, &progs)
    })
    .await
    .map_err(|e| Error::other(e.to_string()))?
}

// ---------- scrcpy ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrcpyStatus {
    installed: bool,
    /// "managed" (downloaded by the app) or "path".
    source: Option<String>,
    path: Option<String>,
    version: Option<String>,
    tag: Option<String>,
    checked_at: u64,
}

#[tauri::command]
pub async fn scrcpy_status(state: St<'_>) -> Result<ScrcpyStatus> {
    let root = state.tk.paths.root.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let found = toolkit_core::scrcpy::resolve(&root);
        ScrcpyStatus {
            installed: found.is_some(),
            source: found.as_ref().map(|f| f.1.to_string()),
            version: found.as_ref().and_then(|f| toolkit_core::scrcpy::version(&f.0)),
            path: found.map(|f| f.0.display().to_string()),
            tag: toolkit_core::scrcpy::installed_tag(&root),
            checked_at: toolkit_core::scrcpy::checked_at(&root),
        }
    })
    .await
    .map_err(|e| Error::other(e.to_string()))
}

pub async fn run_scrcpy_update(tk: std::sync::Arc<Toolkit>, force: bool) -> Result<toolkit_core::scrcpy::UpdateOutcome> {
    let root = tk.paths.root.clone();
    tauri::async_runtime::spawn_blocking(move || toolkit_core::scrcpy::update_blocking(&root, force))
        .await
        .map_err(|e| Error::other(e.to_string()))?
}

#[tauri::command]
pub async fn scrcpy_update(state: St<'_>, force: bool) -> Result<toolkit_core::scrcpy::UpdateOutcome> {
    run_scrcpy_update(state.tk.clone(), force).await
}

#[tauri::command]
pub fn scrcpy_get_options(state: St<'_>) -> toolkit_core::scrcpy::Options {
    toolkit_core::scrcpy::load_options(&state.tk.paths.root)
}

#[tauri::command]
pub fn scrcpy_set_options(state: St<'_>, options: toolkit_core::scrcpy::Options) -> Result<()> {
    toolkit_core::scrcpy::save_options(&state.tk.paths.root, &options)
}

/// The command line that `scrcpy_start` would run, for display.
#[tauri::command]
pub async fn scrcpy_preview(state: St<'_>, serial: String, options: toolkit_core::scrcpy::Options) -> Result<String> {
    let rec = options.record.then(|| std::path::PathBuf::from("<recordings>/scrcpy-….mkv"));
    let screen = screen_of(&state.tk, &serial).await;
    let args = toolkit_core::scrcpy::build_args(&options, &serial, rec.as_deref(), screen)?;
    Ok(format!("scrcpy {}", args.join(" ")))
}

async fn screen_of(tk: &Toolkit, serial: &str) -> Option<(u32, u32)> {
    toolkit_core::scrcpy::device_info(&tk.adb, serial).await.ok().map(|d| (d.width, d.height))
}

#[tauri::command]
pub async fn scrcpy_device_info(state: St<'_>, serial: String) -> Result<toolkit_core::scrcpy::DeviceInfo> {
    toolkit_core::scrcpy::device_info(&state.tk.adb, &serial).await
}

#[tauri::command]
pub fn scrcpy_running(state: St<'_>) -> Vec<String> {
    state.scrcpy.lock().unwrap().keys().cloned().collect()
}

#[tauri::command]
pub fn scrcpy_stop(state: St<'_>, serial: String) {
    if let Some(tx) = state.scrcpy.lock().unwrap().remove(&serial) {
        let _ = tx.send(());
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ScrcpyState {
    serial: String,
    running: bool,
    code: Option<i32>,
}

#[tauri::command]
pub async fn scrcpy_start(
    app: AppHandle,
    state: St<'_>,
    serial: String,
    options: toolkit_core::scrcpy::Options,
) -> Result<()> {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, BufReader};

    if state.scrcpy.lock().unwrap().contains_key(&serial) {
        return Err(Error::other("scrcpy đang chạy cho thiết bị này"));
    }
    let root = state.tk.paths.root.clone();
    let (exe, _) = toolkit_core::scrcpy::resolve(&root)
        .ok_or_else(|| Error::other("Chưa có scrcpy. Bấm Tải scrcpy ở đầu trang."))?;
    let rec = toolkit_core::scrcpy::record_path(&options);
    let screen = screen_of(&state.tk, &serial).await;
    let args = toolkit_core::scrcpy::build_args(&options, &serial, rec.as_deref(), screen)?;
    let _ = toolkit_core::scrcpy::save_options(&root, &options);

    let mut cmd = tokio::process::Command::new(&exe);
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    // Same adb and same private server as the rest of the app, so devices match.
    if let Ok(adb) = state.tk.adb.resolve() {
        cmd.env("ADB", adb);
    }
    let port = state.tk.adb.server_port();
    if port != 0 {
        cmd.env("ANDROID_ADB_SERVER_PORT", port.to_string());
    }
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let mut child = cmd.spawn().map_err(|e| Error::other(format!("Không chạy được scrcpy: {e}")))?;

    let (kill_tx, kill_rx) = tokio::sync::oneshot::channel::<()>();
    state.scrcpy.lock().unwrap().insert(serial.clone(), kill_tx);
    let _ = app.emit("scrcpy:state", ScrcpyState { serial: serial.clone(), running: true, code: None });

    if let Some(out) = child.stdout.take() {
        let (a, s) = (app.clone(), serial.clone());
        tauri::async_runtime::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                let _ = a.emit("scrcpy:log", (s.clone(), l));
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        let (a, s) = (app.clone(), serial.clone());
        tauri::async_runtime::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                let _ = a.emit("scrcpy:log", (s.clone(), l));
            }
        });
    }
    let a = app.clone();
    let s = serial.clone();
    tauri::async_runtime::spawn(async move {
        let code = tokio::select! {
            st = child.wait() => st.ok().and_then(|s| s.code()),
            _ = kill_rx => { let _ = child.kill().await; None }
        };
        if let Some(st) = a.try_state::<AppState>() {
            st.scrcpy.lock().unwrap().remove(&s);
        }
        let _ = a.emit("scrcpy:state", ScrcpyState { serial: s, running: false, code });
    });
    Ok(())
}

// ---------- thông tin máy / fastboot / chế độ USB (chỉ đọc) ----------

#[tauri::command]
pub async fn phone_info(state: St<'_>, serial: String) -> Result<toolkit_core::deviceinfo::PhoneInfo> {
    toolkit_core::deviceinfo::read(&state.tk.adb, &serial).await
}

#[tauri::command]
pub async fn phone_screenshot(state: St<'_>, serial: String) -> Result<String> {
    let png = toolkit_core::deviceinfo::screenshot(&state.tk.adb, &serial).await?;
    Ok(format!("data:image/png;base64,{}", toolkit_core::deviceinfo::base64(&png)))
}

#[tauri::command]
pub async fn phone_reboot(state: St<'_>, serial: String, mode: String) -> Result<()> {
    toolkit_core::deviceinfo::reboot(&state.tk.adb, &serial, &mode).await
}

#[tauri::command]
pub async fn usb_modes(with_storage: Option<bool>) -> Result<Vec<toolkit_core::usbmodes::UsbDevice>> {
    toolkit_core::usbmodes::scan(with_storage.unwrap_or(false)).await
}

#[tauri::command]
pub async fn fastboot_devices(state: St<'_>) -> Result<Vec<String>> {
    // fastboot.exe missing is not an error for the page, it just means nothing to list
    Ok(toolkit_core::fastboot::devices(&state.tk.adb).await.unwrap_or_default())
}

#[tauri::command]
pub async fn fastboot_info(state: St<'_>, serial: String) -> Result<toolkit_core::fastboot::FastbootInfo> {
    toolkit_core::fastboot::info(&state.tk.adb, &serial).await
}

#[tauri::command]
pub async fn fastboot_reboot(state: St<'_>, serial: String, mode: String) -> Result<()> {
    toolkit_core::fastboot::reboot(&state.tk.adb, &serial, &mode).await
}

#[tauri::command]
pub async fn samsung_at_info(port: String) -> Result<toolkit_core::samsung_at::SamsungAt> {
    toolkit_core::samsung_at::query(port).await
}

// ---------- install apk / apkm / xapk ----------

#[tauri::command]
pub async fn pick_install_files() -> Result<Vec<String>> {
    tokio::task::spawn_blocking(toolkit_core::install::pick_files_blocking)
        .await
        .map_err(|e| toolkit_core::Error::other(e.to_string()))?
}

/// Installs the files one after another, emitting `install:stage` ({ file, stage }) while it works.
#[tauri::command]
pub async fn install_packages(app: AppHandle, state: St<'_>, serial: String, paths: Vec<String>) -> Result<Vec<toolkit_core::install::InstallOutcome>> {
    let mut results = Vec::new();
    for p in paths {
        let path = std::path::PathBuf::from(&p);
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let a = app.clone();
        let f2 = file.clone();
        let res = toolkit_core::install::install(&state.tk.adb, &serial, &path, move |stage| {
            let _ = a.emit("install:stage", serde_json::json!({ "file": f2, "stage": stage }));
        })
        .await;
        results.push(match res {
            Ok(o) => o,
            Err(e) => toolkit_core::install::InstallOutcome { ok: false, message: e.to_string(), apks: 0, obb: 0, file },
        });
    }
    Ok(results)
}

// ---------- hardware monitor, optimisation, Shizuku / Scene ----------

#[tauri::command]
pub async fn perf_info(state: St<'_>, serial: String) -> Result<toolkit_core::perf::PerfInfo> {
    toolkit_core::perf::info(&state.tk.adb, &serial).await
}

/// Starts the live sampler; emits `perf:sample` once per `interval_ms` (default 1 s) and `perf:end` when it stops.
#[tauri::command]
pub async fn perf_start(app: AppHandle, state: St<'_>, serial: String, interval_ms: Option<u64>, top: Option<bool>) -> Result<()> {
    let (tx, rx) = watch::channel(false);
    if let Some(prev) = state.perf_cancel.lock().unwrap().replace(tx) {
        let _ = prev.send(true);
    }
    let tk = state.tk.clone();
    let a = app.clone();
    let fix = tk.config.get().battery_fix.get(&serial).copied();
    tauri::async_runtime::spawn(async move {
        let a2 = a.clone();
        let res = toolkit_core::perf::stream(&tk.adb, &serial, toolkit_core::perf::clamp_interval(interval_ms), top.unwrap_or(true), fix, move |s| {
            let _ = a2.emit("perf:sample", s);
        }, rx)
        .await;
        let _ = a.emit("perf:end", res.err().map(|e| e.to_string()));
    });
    Ok(())
}

#[tauri::command]
pub fn perf_stop(state: St<'_>) {
    if let Some(tx) = state.perf_cancel.lock().unwrap().take() {
        let _ = tx.send(true);
    }
}

/// Saves an exported text file (CSV) into the Downloads folder and returns where it went.
#[tauri::command]
pub fn save_download(name: String, content: String) -> Result<String> {
    Ok(toolkit_core::saveas::save_to_downloads(&name, &content)?.display().to_string())
}

/// Starts the game frame-rate reader; emits `fps:sample` once a second and `fps:end` when it stops.
/// `package` pins one app, `None` follows whichever app is in front.
#[tauri::command]
pub async fn fps_start(app: AppHandle, state: St<'_>, serial: String, package: Option<String>) -> Result<()> {
    let (tx, rx) = watch::channel(false);
    if let Some(prev) = state.fps_cancel.lock().unwrap().replace(tx) {
        let _ = prev.send(true);
    }
    let tk = state.tk.clone();
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        let a2 = a.clone();
        let res = toolkit_core::fps::stream(&tk.adb, &serial, package, move |s| {
            let _ = a2.emit("fps:sample", s);
        }, rx)
        .await;
        let _ = a.emit("fps:end", res.err().map(|e| e.to_string()));
    });
    Ok(())
}

#[tauri::command]
pub fn fps_stop(state: St<'_>) {
    if let Some(tx) = state.fps_cancel.lock().unwrap().take() {
        let _ = tx.send(true);
    }
}

/// Works out which way this phone reports battery current and remembers it for this device.
#[tauri::command]
pub async fn perf_calibrate(state: St<'_>, serial: String, charging: bool) -> Result<toolkit_core::perf::Calibration> {
    let c = toolkit_core::perf::calibrate(&state.tk.adb, &serial, charging).await?;
    let mut cfg = state.tk.config.get();
    let mut fix = cfg.battery_fix.get(&serial).copied().unwrap_or_default();
    fix.flip = c.sign < 0;
    cfg.battery_fix.insert(serial, fix);
    state.tk.config.set(cfg)?;
    Ok(c)
}

/// Saves the user's choices (flip sign, /10 or x10, dual cell) for this phone.
#[tauri::command]
pub fn perf_battery_fix(state: St<'_>, serial: String, fix: toolkit_core::perf::BatteryFix) -> Result<()> {
    let mut cfg = state.tk.config.get();
    cfg.battery_fix.insert(serial, fix);
    state.tk.config.set(cfg)?;
    Ok(())
}

#[tauri::command]
pub fn perf_calibration_clear(state: St<'_>, serial: String) -> Result<()> {
    let mut cfg = state.tk.config.get();
    cfg.battery_fix.remove(&serial);
    state.tk.config.set(cfg)?;
    Ok(())
}

#[tauri::command]
pub async fn gpu_apk_status(state: St<'_>, serial: String) -> Result<toolkit_core::gpuapk::Status> {
    toolkit_core::gpuapk::status(&state.tk.adb, &serial).await
}

#[tauri::command]
pub async fn gpu_apk_install(state: St<'_>, serial: String) -> Result<String> {
    toolkit_core::gpuapk::install(&state.tk.adb, &serial).await
}

#[tauri::command]
pub async fn gpu_apk_uninstall(state: St<'_>, serial: String) -> Result<()> {
    toolkit_core::gpuapk::uninstall(&state.tk.adb, &serial).await
}

#[tauri::command]
pub async fn tuning_status(state: St<'_>, serial: String) -> Result<toolkit_core::tuning::HelperStatus> {
    toolkit_core::tuning::status(&state.tk.adb, &serial).await
}

#[tauri::command]
pub async fn shizuku_start(state: St<'_>, serial: String) -> Result<String> {
    toolkit_core::tuning::start_shizuku(&state.tk.adb, &serial).await
}

#[tauri::command]
pub async fn scene_activate(state: St<'_>, serial: String) -> Result<String> {
    toolkit_core::tuning::activate_scene(&state.tk.adb, &serial).await
}

#[tauri::command]
pub async fn trim_caches(state: St<'_>, serial: String) -> Result<String> {
    toolkit_core::tuning::trim_caches(&state.tk.adb, &serial).await
}

/// Runs a dex2oat compile in the background; emits `dexopt:line` and finally `dexopt:done` ({ ok, cancelled, error }).
#[tauri::command]
pub async fn dexopt_start(app: AppHandle, state: St<'_>, serial: String, mode: toolkit_core::tuning::Mode, package: Option<String>) -> Result<()> {
    let (tx, rx) = watch::channel(false);
    {
        let mut slot = state.dexopt_cancel.lock().unwrap();
        if slot.is_some() {
            return Err(toolkit_core::Error::other("Đang có một lượt tối ưu chạy, hãy đợi hoặc huỷ nó"));
        }
        *slot = Some(tx);
    }
    let tk = state.tk.clone();
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        let a2 = a.clone();
        let res = toolkit_core::tuning::compile(&tk.adb, &serial, mode, package.as_deref(), move |l| {
            let _ = a2.emit("dexopt:line", l);
        }, rx)
        .await;
        if let Some(s) = a.try_state::<AppState>() {
            let cancelled = s.dexopt_cancel.lock().unwrap().is_none();
            *s.dexopt_cancel.lock().unwrap() = None;
            let payload = match res {
                Ok(o) => serde_json::json!({ "ok": o.ok && !cancelled, "cancelled": cancelled, "error": null, "skipped": o.skipped.len() }),
                Err(e) => serde_json::json!({ "ok": false, "cancelled": false, "error": e.to_string(), "skipped": 0 }),
            };
            let _ = a.emit("dexopt:done", payload);
        }
    });
    Ok(())
}

#[tauri::command]
pub fn dexopt_cancel(state: St<'_>) {
    if let Some(tx) = state.dexopt_cancel.lock().unwrap().take() {
        let _ = tx.send(true);
    }
}
