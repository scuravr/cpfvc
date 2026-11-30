//! 画面の文言（日本語・英語）。メニューの文言は、Windowsのアプリで標準的に使われる語にする。

use super::settings::Language;

pub struct Strings {
    pub menu_file: &'static str,
    pub menu_convert: &'static str,
    pub menu_open_recordings: &'static str,
    pub menu_exit: &'static str,
    pub menu_settings: &'static str,
    pub menu_low_latency: &'static str,
    pub menu_language: &'static str,
    pub menu_channel: &'static str,
    pub menu_channel_left: &'static str,
    pub menu_channel_right: &'static str,
    pub menu_channel_mix: &'static str,
    pub menu_format: &'static str,
    pub menu_format_f32: &'static str,
    pub menu_format_i24: &'static str,
    pub menu_lang_auto: &'static str,
    pub menu_help: &'static str,
    pub menu_about: &'static str,

    pub grp_devices: &'static str,
    pub lbl_input: &'static str,
    pub lbl_monitor: &'static str,
    pub lbl_send: &'static str,
    pub item_default_device: &'static str,
    pub item_none: &'static str,
    pub btn_start: &'static str,
    pub btn_stop: &'static str,

    pub lbl_in_level: &'static str,
    pub lbl_out_level: &'static str,

    pub grp_voice: &'static str,
    pub chk_denoise: &'static str,
    pub lbl_strength: &'static str,
    pub chk_pitch: &'static str,
    pub chk_formant: &'static str,
    pub lbl_unit: &'static str,
    pub unit_semitone: &'static str,
    pub unit_percent: &'static str,
    pub unit_key: &'static str,

    pub grp_output: &'static str,
    pub chk_monitor: &'static str,
    pub btn_monitor_on: &'static str,
    pub btn_monitor_off: &'static str,
    pub chk_send: &'static str,

    pub grp_record: &'static str,
    pub btn_record: &'static str,
    pub btn_record_stop: &'static str,
    pub lbl_record_dir: &'static str,
    pub btn_browse: &'static str,

    pub grp_preset: &'static str,
    pub btn_preset_save: &'static str,
    pub btn_preset_delete: &'static str,

    pub lbl_latency_estimated: &'static str,

    pub status_stopped: &'static str,
    pub status_running: &'static str,
    pub status_recording: &'static str,
    pub status_not_writable: &'static str,
    pub status_dropouts: &'static str,

    pub dlg_ok: &'static str,
    pub dlg_cancel: &'static str,
    pub dlg_preset_name_title: &'static str,
    pub dlg_preset_name: &'static str,
    pub msg_preset_invalid: &'static str,
    pub msg_preset_overwrite: &'static str,
    pub msg_preset_delete: &'static str,
    pub msg_convert_done: &'static str,
    pub msg_error: &'static str,
    pub msg_same_device: &'static str,
    pub msg_record_failed: &'static str,
    pub msg_record_dropped: &'static str,
    pub msg_save_failed: &'static str,
    pub msg_converting: &'static str,
    pub lbl_clip: &'static str,
    pub msg_about: &'static str,
    pub filter_wav: &'static str,
}

pub const JA: Strings = Strings {
    menu_file: "ファイル(&F)",
    menu_convert: "ファイルを変換(&C)...",
    menu_open_recordings: "録音フォルダーを開く(&O)",
    menu_exit: "終了(&X)",
    menu_settings: "設定(&S)",
    menu_low_latency: "低遅延モード(&L)",
    menu_language: "表示言語(&G)",
    menu_channel: "入力のチャンネル(&C)",
    menu_channel_left: "左(&L)",
    menu_channel_right: "右(&R)",
    menu_channel_mix: "左右の平均(&M)",
    menu_format: "保存の形式(&F)",
    menu_format_f32: "32bit浮動小数点(&3)",
    menu_format_i24: "24bit整数(&2)",
    menu_lang_auto: "Windowsの設定に合わせる(&W)",
    menu_help: "ヘルプ(&H)",
    menu_about: "バージョン情報(&A)",

    grp_devices: "デバイス",
    lbl_input: "入力:",
    lbl_monitor: "モニター:",
    lbl_send: "送出:",
    item_default_device: "既定のデバイス",
    item_none: "(なし)",
    btn_start: "開始(&S)",
    btn_stop: "停止(&S)",

    lbl_in_level: "入力",
    lbl_out_level: "出力",

    grp_voice: "声",
    chk_denoise: "ノイズ除去(&N)",
    lbl_strength: "強さ",
    chk_pitch: "ピッチ(&P)",
    chk_formant: "フォルマント(&M)",
    lbl_unit: "単位:",
    unit_semitone: "半音",
    unit_percent: "%",
    unit_key: "キー",

    grp_output: "出力",
    chk_monitor: "モニターで聞く",
    btn_monitor_on: "モニター: オン(&O)",
    btn_monitor_off: "モニター: オフ(&O)",
    chk_send: "送出",

    grp_record: "録音",
    btn_record: "録音開始(&R)",
    btn_record_stop: "録音停止(&R)",
    lbl_record_dir: "保存先:",
    btn_browse: "参照(&B)...",

    grp_preset: "プリセット",
    btn_preset_save: "保存(&V)...",
    btn_preset_delete: "削除(&D)",

    lbl_latency_estimated: "遅延（計算値）",

    status_stopped: "停止中",
    status_running: "動作中",
    status_recording: "録音中",
    status_not_writable: "このフォルダーには設定を保存できません。書き込めるフォルダーに移してください。",
    status_dropouts: "音の途切れ",

    dlg_ok: "OK",
    dlg_cancel: "キャンセル",
    dlg_preset_name_title: "プリセットの保存",
    dlg_preset_name: "プリセット名:",
    msg_preset_invalid: "この名前は使えません。",
    msg_preset_overwrite: "同じ名前のプリセットがあります。上書きしますか？",
    msg_preset_delete: "このプリセットを削除しますか？",
    msg_convert_done: "変換が終わりました。",
    msg_error: "エラー",
    msg_same_device: "モニターと送出には、別のデバイスを選んでください。",
    msg_record_failed: "録音が止まりました。",
    msg_record_dropped: "録音の欠け",
    msg_save_failed: "設定を保存できませんでした",
    msg_converting: "ファイルを変換しています...",
    lbl_clip: "クリップ",
    msg_about: "CPFVC - Classic Pitch-Formant Voice Changer\nバージョン {version}\n\n作者: スクラ / scura\nライセンス: MIT\n\n第三者のソフトウェアのライセンスは THIRD_PARTY_LICENSES.txt を参照してください。",
    filter_wav: "WAVファイル (*.wav)",
};

pub const EN: Strings = Strings {
    menu_file: "&File",
    menu_convert: "&Convert File...",
    menu_open_recordings: "&Open Recordings Folder",
    menu_exit: "E&xit",
    menu_settings: "&Settings",
    menu_low_latency: "&Low-Latency Mode",
    menu_language: "Lan&guage",
    menu_channel: "Input &Channel",
    menu_channel_left: "&Left",
    menu_channel_right: "&Right",
    menu_channel_mix: "&Mix (average)",
    menu_format: "Save &Format",
    menu_format_f32: "32-bit &float",
    menu_format_i24: "24-bit &integer",
    menu_lang_auto: "Same as &Windows",
    menu_help: "&Help",
    menu_about: "&About CPFVC",

    grp_devices: "Devices",
    lbl_input: "Input:",
    lbl_monitor: "Monitor:",
    lbl_send: "Send:",
    item_default_device: "Default device",
    item_none: "(None)",
    btn_start: "&Start",
    btn_stop: "&Stop",

    lbl_in_level: "Input",
    lbl_out_level: "Output",

    grp_voice: "Voice",
    chk_denoise: "&Noise suppression",
    lbl_strength: "Strength",
    chk_pitch: "&Pitch",
    chk_formant: "For&mant",
    lbl_unit: "Unit:",
    unit_semitone: "Semitones",
    unit_percent: "%",
    unit_key: "Keys",

    grp_output: "Output",
    chk_monitor: "Listen (monitor)",
    btn_monitor_on: "M&onitor: On",
    btn_monitor_off: "M&onitor: Off",
    chk_send: "Send",

    grp_record: "Recording",
    btn_record: "&Record",
    btn_record_stop: "Stop &Recording",
    lbl_record_dir: "Save to:",
    btn_browse: "&Browse...",

    grp_preset: "Preset",
    btn_preset_save: "Sa&ve...",
    btn_preset_delete: "&Delete",

    lbl_latency_estimated: "Latency (estimated)",

    status_stopped: "Stopped",
    status_running: "Running",
    status_recording: "Recording",
    status_not_writable: "Settings cannot be saved in this folder. Move CPFVC to a folder you can write to.",
    status_dropouts: "dropouts",

    dlg_ok: "OK",
    dlg_cancel: "Cancel",
    dlg_preset_name_title: "Save Preset",
    dlg_preset_name: "Preset name:",
    msg_preset_invalid: "This name cannot be used.",
    msg_preset_overwrite: "A preset with this name already exists. Overwrite it?",
    msg_preset_delete: "Delete this preset?",
    msg_convert_done: "Conversion finished.",
    msg_error: "Error",
    msg_same_device: "Choose different devices for Monitor and Send.",
    msg_record_failed: "Recording stopped.",
    msg_record_dropped: "recording gaps",
    msg_save_failed: "Settings could not be saved",
    msg_converting: "Converting the file...",
    lbl_clip: "clip",
    msg_about: "CPFVC - Classic Pitch-Formant Voice Changer\nVersion {version}\n\nAuthor: scura\nLicense: MIT\n\nSee THIRD_PARTY_LICENSES.txt for the licenses of third-party software.",
    filter_wav: "WAV files (*.wav)",
};

/// 使う言語の文言。Autoのときは、`windows_is_japanese`で決める。
pub fn strings(lang: Language, windows_is_japanese: bool) -> &'static Strings {
    match lang {
        Language::Ja => &JA,
        Language::En => &EN,
        Language::Auto if windows_is_japanese => &JA,
        Language::Auto => &EN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_follows_windows() {
        assert_eq!(strings(Language::Auto, true).menu_file, "ファイル(&F)");
        assert_eq!(strings(Language::Auto, false).menu_file, "&File");
        assert_eq!(strings(Language::En, true).menu_exit, "E&xit");
    }
}
