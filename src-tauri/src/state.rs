use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use tokio::sync::watch;
use toolkit_core::{adware::{PopupEvent, Suspect}, Toolkit};

pub struct AppState {
    pub tk: Arc<Toolkit>,
    /// Cancels the running QR pairing, if any.
    pub qr_cancel: Mutex<Option<watch::Sender<bool>>>,
    pub scan_cancel: Mutex<Option<watch::Sender<bool>>>,
    /// Serials with an icon fetch in flight (one at a time per device).
    pub icon_jobs: Mutex<HashSet<String>>,
    /// Last loaded (package, versionCode, is_user, state_rank) per serial, used to decide what icons to fetch.
    pub last_apps: Mutex<HashMap<String, Vec<(String, u64, u8)>>>,
    /// Activity starts recorded live by the popup monitor.
    pub popups: Mutex<Vec<PopupEvent>>,
    pub monitor_cancel: Mutex<Option<watch::Sender<bool>>>,
    pub perf_cancel: Mutex<Option<watch::Sender<bool>>>,
    pub fps_cancel: Mutex<Option<watch::Sender<bool>>>,
    pub dexopt_cancel: Mutex<Option<watch::Sender<bool>>>,
    /// Suspects of the last scan per device (used to describe DB entries on removal).
    pub last_suspects: Mutex<HashMap<String, Vec<Suspect>>>,
    /// Running scrcpy sessions by device serial; sending on the channel kills the process.
    pub scrcpy: Mutex<HashMap<String, tokio::sync::oneshot::Sender<()>>>,
}

impl AppState {
    pub fn new(tk: Arc<Toolkit>) -> Self {
        Self {
            tk,
            qr_cancel: Mutex::new(None),
            scan_cancel: Mutex::new(None),
            icon_jobs: Mutex::new(HashSet::new()),
            last_apps: Mutex::new(HashMap::new()),
            popups: Mutex::new(Vec::new()),
            monitor_cancel: Mutex::new(None),
            perf_cancel: Mutex::new(None),
            fps_cancel: Mutex::new(None),
            dexopt_cancel: Mutex::new(None),
            last_suspects: Mutex::new(HashMap::new()),
            scrcpy: Mutex::new(HashMap::new()),
        }
    }
}
