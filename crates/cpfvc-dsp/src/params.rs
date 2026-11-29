//! 変換のパラメータ。プリセットのJSONにもこの形で保存する。

use serde::{Deserialize, Serialize};

/// ピッチとフォルマントの範囲（半音）。
pub const SEMITONE_RANGE: f32 = 24.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    pub denoise: DenoiseParams,
    pub pitch: ShiftParams,
    pub formant: ShiftParams,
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
