#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod state;

use state::AppState;
use std::{sync::Arc, time::Duration};
use tauri::{Emitter, Manager};
use toolkit_core::{device, Toolkit};

fn main() {
    tauri::Builder::default()
        // icon://<package>  ->  PNG straight from the on-disk cache (no base64 over IPC).
        .register_uri_scheme_protocol("icon", |ctx, request| {
            let pkg = request.uri().path().trim_start_matches('/').to_string();
            let png = ctx
                .app_handle()
                .try_state::<AppState>()
                .and_then(|s| s.tk.icons.png(&pkg));
            match png {
                Some(bytes) => tauri::http::Response::builder()
                    .header("Content-Type", "image/png")
                    .header("Cache-Control", "max-age=31536000")
                    .body(bytes)
                    .unwrap(),
                None => tauri::http::Response::builder()
                    .status(404)
                    .header("Cache-Control", "no-store")
                    .body(Vec::new())
                    .unwrap(),
            }
        })
        .setup(|app| {
            let root = app.path().app_data_dir()?;
            migrate_old_data(&root);
            let tk = Arc::new(Toolkit::open(root)?);
            app.manage(AppState::new(tk.clone()));
            spawn_device_poller(app.handle().clone(), tk.clone());
            spawn_tools_update(app.handle().clone(), tk.clone());
            spawn_app_update_check(app.handle().clone(), tk.clone());
            spawn_wifi_reconnect(tk.clone());
            spawn_list_update(app.handle().clone(), tk);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::adb_status,
            commands::list_devices,
            commands::get_config,
            commands::set_config,
            commands::list_apps,
            commands::fetch_icons,
            commands::apply_action,
            commands::list_backups,
            commands::create_backup,
            commands::restore_backup,
            commands::delete_backup,
            commands::rename_backup,
            commands::backups_dir,
            commands::uad_info,
            commands::uad_update,
            commands::clear_icon_cache,
            commands::wifi_qr_start,
            commands::wifi_qr_cancel,
            commands::wifi_scan_start,
            commands::wifi_scan_stop,
            commands::wifi_pair_code,
            commands::wifi_pair_manual,
            commands::wifi_diagnose,
            commands::phone_info,
            commands::phone_screenshot,
            commands::phone_reboot,
            commands::usb_modes,
            commands::samsung_at_info,
            commands::fastboot_devices,
            commands::fastboot_info,
            commands::fastboot_reboot,
            commands::wifi_connect,
            commands::wifi_disconnect,
            commands::wifi_tcpip,
            commands::ads_scan,
            commands::ads_apply,
            commands::ads_ignore,
            commands::ads_db_info,
            commands::ads_db_add,
            commands::pick_install_files,
            commands::install_packages,
            commands::perf_info,
            commands::perf_start,
            commands::perf_stop,
            commands::tuning_status,
            commands::save_download,
            commands::fps_start,
            commands::fps_stop,
            commands::perf_calibrate,
            commands::perf_battery_fix,
            commands::perf_calibration_clear,
            commands::gpu_apk_status,
            commands::gpu_apk_install,
            commands::gpu_apk_uninstall,
            commands::shizuku_start,
            commands::scene_activate,
            commands::trim_caches,
            commands::dexopt_start,
            commands::dexopt_cancel,
            commands::ads_db_export,
            commands::ads_allow_add,
            commands::ads_allow_remove,
            commands::ads_monitor_start,
            commands::ads_monitor_stop,
            commands::tools_status,
            commands::tools_update,
            commands::scrcpy_status,
            commands::scrcpy_update,
            commands::scrcpy_get_options,
            commands::scrcpy_set_options,
            commands::scrcpy_preview,
            commands::scrcpy_running,
            commands::scrcpy_device_info,
            commands::scrcpy_start,
            commands::scrcpy_stop,
            commands::firewall_status,
            commands::firewall_fix,
            commands::app_version,
            commands::update_check,
            commands::update_install,
            commands::open_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running YAAT");
}

/// The app was called "ADB Toolkit" (com.adbtoolkit.app) before 1.0.0: move its data folder over once.
fn migrate_old_data(root: &std::path::Path) {
    let Some(parent) = root.parent() else { return };
    let old = parent.join("com.adbtoolkit.app");
    if old.is_dir() && !root.exists() {
        let _ = std::fs::rename(&old, root);
    }
}

/// Looks for a newer release on GitHub shortly after start and tells the UI.
fn spawn_app_update_check(app: tauri::AppHandle, tk: Arc<Toolkit>) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(4)).await;
        if !tk.config.get().auto_app_update {
            return;
        }
        if let Ok(info) = toolkit_core::update::check(commands::APP_VERSION.to_string()).await {
            if info.available {
                let _ = app.emit("app:update", info);
            }
        }
    });
}

/// Keeps wireless devices connected: every few seconds re-link mDNS devices, and less often the remembered tcpip ones.
fn spawn_wifi_reconnect(tk: Arc<Toolkit>) {
    tauri::async_runtime::spawn(async move {
        let mut tick: u32 = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(6)).await;
            let cfg = tk.config.get();
            if !cfg.auto_wifi_reconnect || tk.adb.resolve().is_err() {
                continue;
            }
            tick = tick.wrapping_add(1);
            let _ = toolkit_core::wifi::auto_reconnect_once(&tk.adb, &cfg.wifi_known, tick % 4 == 0).await;
        }
    });
}

/// Emits `devices:changed` only when the device list actually changes.
fn spawn_device_poller(app: tauri::AppHandle, tk: Arc<Toolkit>) {
    tauri::async_runtime::spawn(async move {
        let mut last: Option<Vec<device::Device>> = None;
        let mut server_started = false;
        loop {
            if !server_started && tk.adb.resolve().is_ok() {
                server_started = tk.adb.start_server().await.is_ok();
            }
            if server_started {
                if let Ok(list) = device::list(&tk.adb).await {
                    if last.as_ref() != Some(&list) {
                        let _ = app.emit("devices:changed", &list);
                        last = Some(list);
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
    });
}

/// Refreshes the UAD-ng package list in the background on every start.
fn spawn_list_update(app: tauri::AppHandle, tk: Arc<Toolkit>) {
    if !tk.config.get().auto_update_lists {
        return;
    }
    tauri::async_runtime::spawn(async move {
        match tk.uad.update().await {
            Ok(o) => {
                let _ = app.emit("uad:updated", &o);
            }
            Err(e) => {
                let _ = app.emit("uad:update-failed", e.to_string());
            }
        }
    });
}

/// On startup (and then roughly daily) keep our private platform-tools current.
fn spawn_tools_update(app: tauri::AppHandle, tk: Arc<Toolkit>) {
    tauri::async_runtime::spawn(async move {
        loop {
            if tk.config.get().auto_platform_tools {
                match commands::run_tools_update(tk.clone(), false).await {
                    Ok(o) if o.updated => {
                        let _ = app.emit("tools:updated", o);
                    }
                    Ok(_) => {}
                    // Offline or blocked network is normal; keep using the current adb.
                    Err(e) => {
                        let _ = app.emit("tools:update-failed", e.to_string());
                    }
                }
            }
            if cfg!(windows) && tk.config.get().auto_scrcpy {
                match commands::run_scrcpy_update(tk.clone(), false).await {
                    Ok(o) if o.updated => {
                        let _ = app.emit("scrcpy:updated", o);
                    }
                    Ok(_) => {}
                    Err(e) => {
                        let _ = app.emit("scrcpy:update-failed", e.to_string());
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
        }
    });
}
