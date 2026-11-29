//! プリセット。`presets/<名前>.json`に、パラメータを1つずつ保存する。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cpfvc_dsp::Params;

/// プリセットの名前として使えるか。Windowsのファイル名に使えない文字と、予約された名前を除く。
pub fn validate_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        bail!("empty name");
    }
    if name.chars().count() > 64 {
        bail!("name too long");
    }
    if name.chars().any(|c| {
        matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control()
    }) {
        bail!("invalid character");
    }
    if name.ends_with('.') {
        bail!("name ends with a dot");
    }
    let upper = name.to_ascii_uppercase();
    let stem = upper.split('.').next().unwrap_or("");
    let reserved = ["CON", "PRN", "AUX", "NUL"];
    let numbered = ["COM", "LPT"];
    if reserved.contains(&stem)
        || numbered
            .iter()
            .any(|p| stem.len() == 4 && stem.starts_with(p) && stem.as_bytes()[3].is_ascii_digit())
    {
        bail!("reserved name");
    }
    Ok(name.to_string())
}

fn path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.json"))
}

/// プリセットの名前の一覧（名前の順）。
pub fn list(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            if p.extension()? != "json" {
                return None;
            }
            Some(p.file_stem()?.to_string_lossy().into_owned())
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

pub fn save(dir: &Path, name: &str, params: &Params) -> Result<()> {
    let name = validate_name(name)?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let p = path(dir, &name);
    std::fs::write(&p, serde_json::to_string_pretty(params)? + "\n")
        .with_context(|| format!("writing {}", p.display()))
}

pub fn load(dir: &Path, name: &str) -> Result<Params> {
    let p = path(dir, name);
    let text = std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
    let params: Params =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", p.display()))?;
    Ok(params.sanitized())
}

pub fn delete(dir: &Path, name: &str) -> Result<()> {
    let p = path(dir, name);
    std::fs::remove_file(&p).with_context(|| format!("deleting {}", p.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_list_load_delete() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("presets");
        let mut p = Params::default();
        p.pitch.semitones = 9.98;
        save(&d, "女声 1", &p).unwrap();
        save(&d, "alpha", &Params::default()).unwrap();
        assert_eq!(list(&d), vec!["alpha".to_string(), "女声 1".to_string()]);
        assert_eq!(load(&d, "女声 1").unwrap(), p);
        delete(&d, "alpha").unwrap();
        assert_eq!(list(&d), vec!["女声 1".to_string()]);
    }

    #[test]
    fn rejects_names_windows_cannot_store() {
        for bad in [
            "",
            "  ",
            "a/b",
            "a:b",
            "what?",
            "CON",
            "com1",
            "lpt9.json",
            "dot.",
            "a\tb",
        ] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(validate_name("  ボイス A  ").unwrap(), "ボイス A");
        assert!(validate_name("COM").is_ok());
        assert!(validate_name("console").is_ok());
    }
}
