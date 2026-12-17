use crate::{
    config::write_atomic,
    error::{Error, Result},
    packages::{Action, AppInfo, PkgKind, PkgState},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupMeta {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    pub serial: String,
    pub model: Option<String>,
    pub user_id: u32,
    pub total: usize,
    pub removed: usize,
    pub disabled: usize,
    /// Created automatically before a change.
    pub auto: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupPkg {
    pub name: String,
    pub state: PkgState,
    pub kind: PkgKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFile {
    pub meta: BackupMeta,
    pub packages: Vec<BackupPkg>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RestoreMode {
    /// Only bring back apps that were present in the backup (never removes anything).
    BringBack,
    /// Make the device match the backup exactly, including removing apps.
    Exact,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanItem {
    pub package: String,
    pub action: Action,
}

pub struct BackupStore {
    dir: PathBuf,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl BackupStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self, id: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            return Err(Error::other("Mã backup không hợp lệ"));
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    pub fn dir(&self) -> &PathBuf {
        &self.dir
    }

    pub fn create(
        &self,
        name: &str,
        serial: &str,
        model: Option<String>,
        user_id: u32,
        apps: &[AppInfo],
        auto: bool,
    ) -> Result<BackupMeta> {
        let ts = now();
        let safe_serial: String = serial.chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect();
        let id = format!("{ts}-{safe_serial}{}", if auto { "-auto" } else { "" });
        let meta = BackupMeta {
            id,
            name: name.to_string(),
            created_at: ts,
            serial: serial.to_string(),
            model,
            user_id,
            total: apps.len(),
            removed: apps.iter().filter(|a| a.state == PkgState::Uninstalled).count(),
            disabled: apps.iter().filter(|a| a.state == PkgState::Disabled).count(),
            auto,
        };
        let file = BackupFile {
            meta: meta.clone(),
            packages: apps
                .iter()
                .map(|a| BackupPkg { name: a.package.clone(), state: a.state, kind: a.kind })
                .collect(),
        };
        write_atomic(&self.path(&meta.id)?, &serde_json::to_vec(&file)?)?;
        Ok(meta)
    }

    pub fn list(&self) -> Vec<BackupMeta> {
        let mut out: Vec<BackupMeta> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| fs::read(e.path()).ok())
            .filter_map(|b| serde_json::from_slice::<BackupFile>(&b).ok())
            .map(|f| f.meta)
            .collect();
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        out
    }

    pub fn load(&self, id: &str) -> Result<BackupFile> {
        Ok(serde_json::from_slice(&fs::read(self.path(id)?)?)?)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        fs::remove_file(self.path(id)?)?;
        Ok(())
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<()> {
        let mut f = self.load(id)?;
        f.meta.name = name.to_string();
        write_atomic(&self.path(id)?, &serde_json::to_vec(&f)?)
    }
}

/// Computes the minimal ordered action list to move `current` towards `backup`.
/// Apps absent from the device (other ROM/version) are skipped.
pub fn plan_restore(backup: &BackupFile, current: &[AppInfo], mode: RestoreMode) -> Vec<PlanItem> {
    let cur: HashMap<&str, PkgState> = current.iter().map(|a| (a.package.as_str(), a.state)).collect();
    let mut plan = Vec::new();
    for b in &backup.packages {
        let Some(&now) = cur.get(b.name.as_str()) else { continue };
        let mut push = |action| plan.push(PlanItem { package: b.name.clone(), action });
        match (b.state, now) {
            (PkgState::Enabled, PkgState::Uninstalled) => push(Action::Restore),
            (PkgState::Enabled, PkgState::Disabled) => push(Action::Enable),
            (PkgState::Disabled, PkgState::Uninstalled) => {
                push(Action::Restore);
                push(Action::Disable);
            }
            (PkgState::Disabled, PkgState::Enabled) if mode == RestoreMode::Exact => push(Action::Disable),
            (PkgState::Uninstalled, PkgState::Enabled | PkgState::Disabled) if mode == RestoreMode::Exact => {
                push(Action::Uninstall)
            }
            _ => {}
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uad::Safety;

    fn app(n: &str, s: PkgState) -> AppInfo {
        AppInfo {
            package: n.into(),
            kind: PkgKind::System,
            state: s,
            version_code: 0,
            label: None,
            has_icon: false,
            version_name: None,
            size_bytes: None,
            size_total: false,
            safety: Safety::Unknown,
            uad_list: None,
            description: None,
            dependencies: vec![],
            needed_by: vec![],
        }
    }

    #[test]
    fn plans_restore() {
        let before = vec![
            app("a", PkgState::Enabled),
            app("b", PkgState::Enabled),
            app("c", PkgState::Disabled),
            app("d", PkgState::Uninstalled),
        ];
        let d = tempfile::tempdir().unwrap();
        let st = BackupStore::new(d.path().to_path_buf());
        let m = st.create("t", "SER1", None, 0, &before, false).unwrap();
        assert_eq!((m.removed, m.disabled), (1, 1));
        let file = st.load(&m.id).unwrap();

        let now = vec![
            app("a", PkgState::Uninstalled),
            app("b", PkgState::Disabled),
            app("c", PkgState::Uninstalled),
            app("d", PkgState::Enabled),
            app("zzz", PkgState::Enabled),
        ];
        let p = plan_restore(&file, &now, RestoreMode::BringBack);
        let got: Vec<_> = p.iter().map(|x| (x.package.as_str(), x.action)).collect();
        assert_eq!(
            got,
            vec![("a", Action::Restore), ("b", Action::Enable), ("c", Action::Restore), ("c", Action::Disable)]
        );
        let p = plan_restore(&file, &now, RestoreMode::Exact);
        assert!(p.iter().any(|x| x.package == "d" && x.action == Action::Uninstall));
        assert_eq!(st.list().len(), 1);
        st.delete(&m.id).unwrap();
        assert!(st.load("../x").is_err());
    }
}
