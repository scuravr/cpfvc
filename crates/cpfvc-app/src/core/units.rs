//! ピッチとフォルマントの値の単位（半音・パーセント・キー）の表示と入力。
//!
//! 内部の値は常に半音（小数でセント）。キーはカラオケと同じく1キー＝1半音で、数値は半音と同じ。

use cpfvc_dsp::params::{SEMITONE_RANGE, ratio_to_semitones, semitones_to_ratio};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    #[default]
    Semitone,
    Percent,
    Key,
}

impl Unit {
    pub const ALL: [Unit; 3] = [Unit::Semitone, Unit::Percent, Unit::Key];
}

/// 半音の値を、指定の単位の文字列にする（単位の記号は付けない）。
pub fn format(semitones: f32, unit: Unit) -> String {
    match unit {
        Unit::Semitone | Unit::Key => format!("{semitones:+.2}"),
        Unit::Percent => format!("{:.1}", semitones_to_ratio(semitones) * 100.0),
    }
}

/// 利用者が入力した文字列を、半音の値にする。範囲外は範囲に収める。読めなければNone。
pub fn parse(text: &str, unit: Unit) -> Option<f32> {
    let t: String = text
        .trim()
        .trim_end_matches(['%', '％'])
        .replace(['＋'], "+")
        .replace(['−', '－', 'ー'], "-")
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap(),
            '．' => '.',
            c => c,
        })
        .collect();
    let v: f32 = t.trim().parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    let semis = match unit {
        Unit::Semitone | Unit::Key => v,
        Unit::Percent => {
            if v <= 0.0 {
                return None;
            }
            ratio_to_semitones(v / 100.0)
        }
    };
    Some(semis.clamp(-SEMITONE_RANGE, SEMITONE_RANGE))
}

/// トラックバーの位置（0〜4800、1セント刻み）と半音の値の換算。
pub const SLIDER_MAX: u32 = (SEMITONE_RANGE * 2.0 * 100.0) as u32;

pub fn semitones_to_slider(semitones: f32) -> u32 {
    ((semitones + SEMITONE_RANGE) * 100.0)
        .round()
        .clamp(0.0, SLIDER_MAX as f32) as u32
}

pub fn slider_to_semitones(pos: u32) -> f32 {
    pos.min(SLIDER_MAX) as f32 / 100.0 - SEMITONE_RANGE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_round_trips() {
        let s = parse("178", Unit::Percent).unwrap();
        assert!((s - 9.9825).abs() < 1e-3);
        assert_eq!(format(s, Unit::Percent), "178.0");
        assert!((parse("120%", Unit::Percent).unwrap() - 3.1564).abs() < 1e-3);
    }

    #[test]
    fn semitones_and_keys_are_the_same_number() {
        assert_eq!(parse("+10", Unit::Key), Some(10.0));
        assert_eq!(parse("10.25", Unit::Semitone), Some(10.25));
        assert_eq!(format(10.25, Unit::Key), "+10.25");
        assert_eq!(format(-3.0, Unit::Semitone), "-3.00");
    }

    #[test]
    fn accepts_full_width_input_and_clamps() {
        assert_eq!(parse("＋１０", Unit::Key), Some(10.0));
        assert_eq!(parse("－３", Unit::Semitone), Some(-3.0));
        assert_eq!(
            parse("１７８％", Unit::Percent).map(|v| (v * 10.0).round()),
            Some(100.0)
        );
        assert_eq!(parse("99", Unit::Semitone), Some(24.0));
        assert_eq!(parse("abc", Unit::Semitone), None);
        assert_eq!(parse("0", Unit::Percent), None);
    }

    #[test]
    fn slider_positions_are_cents() {
        assert_eq!(semitones_to_slider(0.0), 2400);
        assert_eq!(semitones_to_slider(9.98), 3398);
        assert_eq!(slider_to_semitones(3398), 9.98);
        assert_eq!(semitones_to_slider(-30.0), 0);
        assert_eq!(slider_to_semitones(SLIDER_MAX), 24.0);
    }
}
