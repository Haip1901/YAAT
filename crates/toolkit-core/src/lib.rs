//! YAAT core. UI-agnostic: the Tauri shell only forwards calls here.

pub mod adb;
pub mod adware;
pub mod backup;
pub mod blocklist;
pub mod config;
pub mod device;
pub mod deviceinfo;
pub mod fastboot;
pub mod gpuapk;
pub mod error;
pub mod fps;
pub mod saveas;
pub mod helper;
pub mod install;
pub mod icons;
pub mod packages;
pub mod perf;
pub mod platform_tools;
pub mod samsung_at;
pub mod scrcpy;
pub mod firewall;
pub mod tuning;
pub mod uad;
pub mod update;
pub mod usbmodes;
pub mod wifi;

use std::{path::PathBuf, sync::Arc};

pub use error::{Error, Result};

pub struct Paths {
    pub root: PathBuf,
    pub backups: PathBuf,
    pub icons: PathBuf,
    pub uad: PathBuf,
    pub config: PathBuf,
}

/// Everything the UI layer needs, created once at startup.
pub struct Toolkit {
    pub paths: Paths,
    pub adb: adb::Adb,
    pub config: config::ConfigStore,
    pub uad: Arc<uad::UadStore>,
    pub icons: icons::IconStore,
    pub backups: backup::BackupStore,
    /// Personal ad/toxic-app database (see blocklist.rs).
    pub blocklist: blocklist::Blocklist,
}

impl Toolkit {
    pub fn open(root: PathBuf) -> Result<Self> {
        let paths = Paths {
            backups: root.join("backups"),
            icons: root.join("icons"),
            uad: root.join("uad"),
            config: root.join("config.json"),
            root,
        };
        std::fs::create_dir_all(&paths.root)?;
        let config = config::ConfigStore::load(paths.config.clone());
        let adb = adb::Adb::new(config.get().adb_path.map(PathBuf::from));
        adb.set_server_port(config.get().adb_server_port);
        adb.set_managed_dir(config.get().auto_platform_tools.then(|| platform_tools::managed_dir(&paths.root)));
        Ok(Self {
            adb,
            uad: Arc::new(uad::UadStore::load(paths.uad.clone())),
            icons: icons::IconStore::open(paths.icons.clone()),
            backups: backup::BackupStore::new(paths.backups.clone()),
            blocklist: blocklist::Blocklist::load(paths.root.join(blocklist::DB_FILE)),
            config,
            paths,
        })
    }
}
