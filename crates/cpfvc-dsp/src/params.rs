//! 変換のパラメータ。プリセットのJSONにもこの形で保存する。

use serde::{Deserialize, Serialize};

/// ピッチとフォルマントの範囲（半音）。
pub const SEMITONE_RANGE: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DenoiseParams {
    pub enabled: bool,
    /// 0（原音）〜1（RNNoiseの出力そのもの）。
    pub strength: f32,
}

impl Default for DenoiseParams {
    fn default() -> Self {
        Self {
            enabled: true,
            strength: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShiftParams {
    pub enabled: bool,
    /// 半音（セントは小数で表す。例: 10.25は10半音と25セント）。
    pub semitones: f32,
}

impl Default for ShiftParams {
    fn default() -> Self {
        Self {
            enabled: true,
            semitones: 0.0,
        }
    }
}

/// 声に合わせた調整。プリセットに保存する。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceParams {
    /// 変換前の声の高さの目安（Hz）。フォルマントの解析に使う。0なら自動で推定する。
    pub f0_hz: f32,
    /// この周波数（Hz）より上の倍音は、ピッチの正確さより自然さを優先して扱う。0なら無効。
    pub tonality_limit_hz: f32,
}

/// 既定は、利用者の声での聴き比べ（2026-11-29）で最もよかった設定（声の高さ160Hzに固定、tonalityなし）。
/// 自動の推定（0）より、固定したほうが「カエルのような声」が軽くなった。
/// tonalityを有効にすると、高音側にビリビリとした違和感が出た。
impl Default for VoiceParams {
    fn default() -> Self {
        Self {
            f0_hz: 160.0,
            tonality_limit_hz: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    pub denoise: DenoiseParams,
    pub pitch: ShiftParams,
    pub formant: ShiftParams,
    pub voice: VoiceParams,
}

impl Params {
    /// 範囲外や非数の値を、使える値に直す。
    pub fn sanitized(&self) -> Self {
        fn semis(x: f32) -> f32 {
            if x.is_finite() {
                x.clamp(-SEMITONE_RANGE, SEMITONE_RANGE)
            } else {
                0.0
            }
        }
        // 0は「自動」または「無効」を表すので残す。それ以外は範囲に収める。
        fn hz(x: f32, lo: f32, hi: f32) -> f32 {
            if !x.is_finite() || x <= 0.0 {
                0.0
            } else {
                x.clamp(lo, hi)
            }
        }
        let strength = if self.denoise.strength.is_finite() {
            self.denoise.strength.clamp(0.0, 1.0)
        } else {
            1.0
        };
        Self {
            denoise: DenoiseParams {
                enabled: self.denoise.enabled,
                strength,
            },
            pitch: ShiftParams {
                enabled: self.pitch.enabled,
                semitones: semis(self.pitch.semitones),
            },
            formant: ShiftParams {
                enabled: self.formant.enabled,
                semitones: semis(self.formant.semitones),
            },
            voice: VoiceParams {
                f0_hz: hz(self.voice.f0_hz, 50.0, 800.0),
                tonality_limit_hz: hz(self.voice.tonality_limit_hz, 500.0, 20000.0),
            },
        }
    }

    /// RNNoiseの出力を混ぜる割合。
    pub(crate) fn denoise_mix(&self) -> f32 {
        if self.denoise.enabled {
            self.denoise.strength
        } else {
            0.0
        }
    }

    /// ピッチ・フォルマントの処理を通すか。両方オフなら原音を遅延線で通す。
    pub(crate) fn shift_active(&self) -> bool {
        self.pitch.enabled || self.formant.enabled
    }

    pub(crate) fn effective_pitch(&self) -> f32 {
        if self.pitch.enabled {
            self.pitch.semitones
        } else {
            0.0
        }
    }

    pub(crate) fn effective_formant(&self) -> f32 {
        if self.formant.enabled {
            self.formant.semitones
        } else {
            0.0
        }
    }
}

/// 周波数の比を半音に換算する（例: 1.78は約+9.98半音）。
pub fn ratio_to_semitones(ratio: f32) -> f32 {
    12.0 * ratio.log2()
}

/// 半音を周波数の比に換算する。
pub fn semitones_to_ratio(semitones: f32) -> f32 {
    (semitones / 12.0).exp2()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_conversions() {
        assert!((ratio_to_semitones(1.78) - 9.9825).abs() < 1e-3);
        assert!((ratio_to_semitones(1.20) - 3.1564).abs() < 1e-3);
        assert!((semitones_to_ratio(12.0) - 2.0).abs() < 1e-6);
        assert!((semitones_to_ratio(ratio_to_semitones(1.5)) - 1.5).abs() < 1e-6);
    }

    #[test]
    fn old_presets_without_voice_section_load_with_defaults() {
        let p: Params =
            serde_json::from_str(r#"{"pitch":{"enabled":true,"semitones":10}}"#).unwrap();
        assert_eq!(p.voice, VoiceParams::default());
        assert_eq!(p.pitch.semitones, 10.0);
    }
}
