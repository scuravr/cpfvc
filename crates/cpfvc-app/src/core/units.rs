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
/// スライダーの刻み（%は1%、半音は0.1、キーは1）に乗る値は短く、乗らない値（直接入力した値）は細かく表示する。
pub fn format(semitones: f32, unit: Unit) -> String {
    let on_grid = |v: f32, step: f32| ((v / step).round() * step - v).abs() < 1e-4;
    match unit {
        Unit::Percent => format!("{:.0}", semitones_to_ratio(semitones) * 100.0),
        Unit::Semitone if on_grid(semitones, 0.1) => format!("{semitones:+.1}"),
        Unit::Key if on_grid(semitones, 1.0) => format!("{semitones:+.0}"),
        Unit::Semitone | Unit::Key => format!("{semitones:+.2}"),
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

/// 単位ごとのスライダーの範囲（位置の最大値。最小は0）。
/// %は25%〜400%を1%刻み、半音は−24〜+24を0.1刻み、キーは−24〜+24を1刻み。
pub fn slider_max(unit: Unit) -> u32 {
    match unit {
        Unit::Percent => PERCENT_MAX - PERCENT_MIN,
        Unit::Semitone => (SEMITONE_RANGE * 2.0 * 10.0) as u32,
        Unit::Key => (SEMITONE_RANGE * 2.0) as u32,
    }
}

const PERCENT_MIN: u32 = 25;
const PERCENT_MAX: u32 = 400;

pub fn semitones_to_slider(semitones: f32, unit: Unit) -> u32 {
    let pos = match unit {
        Unit::Percent => semitones_to_ratio(semitones) * 100.0 - PERCENT_MIN as f32,
        Unit::Semitone => (semitones + SEMITONE_RANGE) * 10.0,
        Unit::Key => semitones + SEMITONE_RANGE,
    };
    pos.round().clamp(0.0, slider_max(unit) as f32) as u32
}

pub fn slider_to_semitones(pos: u32, unit: Unit) -> f32 {
    let pos = pos.min(slider_max(unit));
    let v = match unit {
        Unit::Percent => ratio_to_semitones((pos + PERCENT_MIN) as f32 / 100.0),
        Unit::Semitone => pos as f32 / 10.0 - SEMITONE_RANGE,
        Unit::Key => pos as f32 - SEMITONE_RANGE,
    };
    v.clamp(-SEMITONE_RANGE, SEMITONE_RANGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_round_trips() {
        let s = parse("178", Unit::Percent).unwrap();
        assert!((s - 9.9825).abs() < 1e-3);
        assert_eq!(format(s, Unit::Percent), "178");
        assert!((parse("120%", Unit::Percent).unwrap() - 3.1564).abs() < 1e-3);
    }

    #[test]
    fn semitones_and_keys_are_the_same_number() {
        assert_eq!(parse("+10", Unit::Key), Some(10.0));
        assert_eq!(parse("10.25", Unit::Semitone), Some(10.25));
        assert_eq!(format(10.0, Unit::Key), "+10");
        assert_eq!(format(10.25, Unit::Key), "+10.25");
        assert_eq!(format(-3.0, Unit::Semitone), "-3.0");
        assert_eq!(format(9.9, Unit::Semitone), "+9.9");
        assert_eq!(format(10.25, Unit::Semitone), "+10.25");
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
    fn sliders_step_by_unit() {
        // %: 1%刻み
        assert_eq!(slider_max(Unit::Percent), 375);
        let p = semitones_to_slider(ratio_to_semitones(1.78), Unit::Percent);
        assert_eq!(p, 153);
        assert_eq!(
            format(slider_to_semitones(p, Unit::Percent), Unit::Percent),
            "178"
        );
        assert_eq!(
            format(slider_to_semitones(p + 1, Unit::Percent), Unit::Percent),
            "179"
        );
        // 半音: 0.1刻み
        assert_eq!(slider_max(Unit::Semitone), 480);
        assert_eq!(semitones_to_slider(9.98, Unit::Semitone), 340);
        assert_eq!(
            format(slider_to_semitones(340, Unit::Semitone), Unit::Semitone),
            "+10.0"
        );
        // キー: 1刻み
        assert_eq!(slider_max(Unit::Key), 48);
        assert_eq!(slider_to_semitones(34, Unit::Key), 10.0);
        assert_eq!(semitones_to_slider(-30.0, Unit::Key), 0);
    }
}
