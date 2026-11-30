//! 設定の保存。設定は`settings.json`、プリセットは`presets/`として、exeと同じフォルダに置く。
//!
//! exeのフォルダに書き込めない場合（Program Files等）は、設定を保存せずに動き、画面で知らせる。
//! %APPDATA%等へは退避しない。撤去がフォルダの削除だけで済むようにするため（計画書の5.3）。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use cpfvc_dsp::Params;
use cpfvc_dsp::params::ratio_to_semitones;
use serde::{Deserialize, Serialize};

use super::units::Unit;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// Windowsの表示言語に合わせる。
    #[default]
    Auto,
    Ja,
    En,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Left,
    Right,
    Mix,
}

/// 録音とファイル変換の保存の形式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SaveFormat {
    /// 32bit浮動小数点（既定）。ファイル変換の結果と録音が、サンプル単位で一致する。
    #[default]
    F32,
    /// 24bit整数。
    I24,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputSettings {
    pub enabled: bool,
    /// 音量（dB）。
    pub gain_db: f32,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            gain_db: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: Language,
    /// デバイスのID（Noneは既定のデバイス）。
    pub input_device: Option<String>,
    pub monitor_device: Option<String>,
    /// 送出用の出力先（Noneは使わない）。
    pub send_device: Option<String>,
    pub input_channel: Channel,
    pub low_latency: bool,
    pub monitor: OutputSettings,
    pub send: OutputSettings,
    pub unit: Unit,
    /// 録音の保存先（Noneはexeと同じフォルダの`recordings`）。
    pub record_dir: Option<PathBuf>,
    pub save_format: SaveFormat,
    pub params: Params,
    /// 最後に読み込んだ、または保存したプリセットの名前。
    pub preset: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let mut params = Params::default();
        // 同梱のプリセットと同じ値（Gachikoe! Coreで使っていた178%・120%）。
        params.pitch.semitones = ratio_to_semitones(1.78);
        params.formant.semitones = ratio_to_semitones(1.20);
        Self {
            language: Language::Auto,
            input_device: None,
            monitor_device: None,
            send_device: None,
            input_channel: Channel::Left,
            low_latency: false,
            monitor: OutputSettings::default(),
            send: OutputSettings::default(),
            unit: Unit::Percent,
            record_dir: None,
            save_format: SaveFormat::F32,
            params,
            preset: None,
        }
    }
}

/// exeのフォルダと、そこに書き込めるかどうか。
#[derive(Clone, Debug)]
pub struct Storage {
    pub dir: PathBuf,
    pub writable: bool,
}

impl Storage {
    pub fn new(dir: PathBuf) -> Self {
        let writable = is_writable(&dir);
        Self { dir, writable }
    }

    /// 実行中のexeのフォルダ。
    pub fn beside_exe() -> Self {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        Self::new(dir)
    }

    pub fn settings_path(&self) -> PathBuf {
        self.dir.join("settings.json")
    }

    pub fn presets_dir(&self) -> PathBuf {
        self.dir.join("presets")
    }

    pub fn default_record_dir(&self) -> PathBuf {
        self.dir.join("recordings")
    }

    /// 設定を読む。ないか読めなければ既定の設定。
    pub fn load(&self) -> Settings {
        std::fs::read_to_string(self.settings_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .map(|s: Settings| Settings {
                params: s.params.sanitized(),
                ..s
            })
            .unwrap_or_default()
    }

    /// 設定を書く。書き込めないフォルダでは何もしない。
    pub fn save(&self, settings: &Settings) -> Result<()> {
        if !self.writable {
            return Ok(());
        }
        let path = self.settings_path();
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(settings)? + "\n")
            .with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, &path).with_context(|| format!("writing {}", path.display()))?;
        Ok(())
    }
}

/// 一時ファイルを作って消せるかで、書き込めるかを判定する。
pub fn is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".cpfvc-write-test-{}", std::process::id()));
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_beside_the_exe() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(dir.path().to_path_buf());
        assert!(storage.writable);
        let mut s = Settings {
            language: Language::En,
            input_device: Some("{dev-id}".into()),
            ..Default::default()
        };
        s.params.pitch.semitones = 7.5;
        storage.save(&s).unwrap();
        assert_eq!(storage.load(), s);
        // 一時ファイルが残らない。
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("settings.json")]);
    }

    #[test]
    fn missing_or_broken_settings_fall_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(dir.path().to_path_buf());
        assert_eq!(storage.load(), Settings::default());
        std::fs::write(storage.settings_path(), "{ broken").unwrap();
        assert_eq!(storage.load(), Settings::default());
    }

    #[test]
    fn settings_from_older_versions_still_load() {
        // 以前の版にあった項目（record_dry）は、読み飛ばす。
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(dir.path().to_path_buf());
        std::fs::write(
            storage.settings_path(),
            r#"{"record_dry": true, "low_latency": true, "language": "en"}"#,
        )
        .unwrap();
        let s = storage.load();
        assert!(s.low_latency);
        assert_eq!(s.language, Language::En);
    }

    #[test]
    fn unwritable_folder_is_detected_and_nothing_is_written() {
        let storage = Storage::new(PathBuf::from("/nonexistent-cpfvc-dir"));
        assert!(!storage.writable);
        storage.save(&Settings::default()).unwrap();
    }
}
