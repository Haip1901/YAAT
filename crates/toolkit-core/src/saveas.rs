//! Saves a text export (CSV of a recorded session) into the user's Downloads folder.

use crate::{Error, Result};
use std::path::{Path, PathBuf};

/// Keeps letters, digits, space and `. _ -`; everything else becomes `_`. Never empty, never a path.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-') { c } else { '_' })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == ' ').to_string();
    if cleaned.is_empty() {
        "export.txt".into()
    } else {
        cleaned
    }
}

pub fn downloads_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join("Downloads"))
}

/// Writes `content` as `dir/name`; if that exists, `name-2`, `name-3`... so nothing is overwritten.
pub fn save_in(dir: &Path, name: &str, content: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let name = safe_name(name);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    let mut path = dir.join(&name);
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{n}{ext}"));
        n += 1;
        if n > 999 {
            return Err(Error::other("Quá nhiều file trùng tên trong thư mục Tải về"));
        }
    }
    std::fs::write(&path, content)?;
    Ok(path)
}

pub fn save_to_downloads(name: &str, content: &str) -> Result<PathBuf> {
    let dir = downloads_dir().ok_or_else(|| Error::other("Không tìm thấy thư mục Tải về"))?;
    save_in(&dir, name, content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_escape_the_folder() {
        let n = safe_name("../../evil.csv");
        assert!(!n.contains('/') && !n.contains('\\'));
        assert_eq!(safe_name("..."), "export.txt");
        assert_eq!(safe_name("phiên PUBG 12-19.csv"), "phiên PUBG 12-19.csv");
        assert_eq!(safe_name("a:b*c?.csv"), "a_b_c_.csv");
    }

    #[test]
    fn existing_files_are_never_overwritten() {
        let d = tempfile::tempdir().unwrap();
        let a = save_in(d.path(), "run.csv", "one").unwrap();
        let b = save_in(d.path(), "run.csv", "two").unwrap();
        assert_ne!(a, b);
        assert_eq!(b.file_name().unwrap(), "run-2.csv");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "two");
    }
}
