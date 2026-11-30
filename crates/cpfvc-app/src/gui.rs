//! 画面（Win32の標準のコントロール）。処理はcpfvc-dspとcpfvc-audioにあり、ここは操作と表示だけを行う。
//!
//! winsafeは、イベントの処理がErrを返すとアプリを終了させる。そのため、利用者の操作から始まる処理は
//! [`App::guard`]を通し、エラーを表示して処理を続ける。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpfvc_audio::meters::to_dbfs;
use cpfvc_audio::pipeline::Command;
use cpfvc_audio::probe::ProbeAnalyzer;
use cpfvc_audio::recorder::SampleFormat;
use cpfvc_audio::wasapi_io::{DeviceInfo, InputChannel, Session, SessionConfig, list_devices};
use cpfvc_audio::{Recorder, RecordingPaths, wavfile};
use cpfvc_dsp::{SAMPLE_RATE, ShiftConfig};
use wasapi::Direction;
use winsafe::{self as w, co, gui, prelude::*};

use crate::core::i18n::{Strings, strings};
use crate::core::presets;
use crate::core::settings::{Channel, Language, SaveFormat, Settings, Storage};
use crate::core::units::{self, Unit};

const TIMER_ID: usize = 1;
const TIMER_MS: u32 = 50;
/// 設定の保存の間隔（タイマーの回数）。スライダーを動かすたびには書かない。
const SAVE_EVERY_TICKS: u32 = 20;

const IDM_CONVERT: u16 = 1001;
const IDM_OPEN_RECORDINGS: u16 = 1002;
const IDM_EXIT: u16 = 1003;
const IDM_LOW_LATENCY: u16 = 1101;
const IDM_LANG_AUTO: u16 = 1111;
const IDM_LANG_JA: u16 = 1112;
const IDM_LANG_EN: u16 = 1113;
const IDM_CH_LEFT: u16 = 1121;
const IDM_CH_RIGHT: u16 = 1122;
const IDM_CH_MIX: u16 = 1123;
const IDM_FMT_F32: u16 = 1131;
const IDM_FMT_I24: u16 = 1132;
const IDM_ABOUT: u16 = 1201;

/// 音量のトラックバー（dB）の範囲。
const GAIN_MIN_DB: i32 = -40;
const GAIN_MAX_DB: i32 = 12;
/// この振幅以上をクリップとして表示する。
const CLIP_LEVEL: f32 = 0.999;

pub fn run() {
    // ファイルの選択のダイアログのため、画面のスレッドはシングルスレッドのCOMにする。
    // WASAPIのデバイスの列挙もこのスレッドで動く（wasapi::initialize_mtaは失敗しても無視している）。
    let _com = w::CoInitializeEx(co::COINIT::APARTMENTTHREADED | co::COINIT::DISABLE_OLE1DDE);
    if let Err(e) = App::create_and_run() {
        let _ = w::HWND::NULL.MessageBox(&format!("{e}"), "CPFVC", co::MB::ICONERROR);
    }
}

fn windows_is_japanese() -> bool {
    // SAFETY: 引数を取らない関数。
    let lang = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    lang & 0x3ff == 0x11 // LANG_JAPANESE
}

fn local_timestamp() -> String {
    // SAFETY: 引数を取らず、構造体を返すだけの関数。
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// 既存のファイルと重ならない、録音のファイル名の基部（同じ秒に2回録音したとき等）。
fn unique_base(dir: &Path, stem: &str) -> PathBuf {
    let exists = |base: &Path| {
        [".wav", "_original.wav", ".json"].iter().any(|suffix| {
            let mut p = base.as_os_str().to_owned();
            p.push(suffix);
            Path::new(&p).exists()
        })
    };
    let first = dir.join(stem);
    if !exists(&first) {
        return first;
    }
    (2..)
        .map(|i| dir.join(format!("{stem}-{i}")))
        .find(|b| !exists(b))
        .unwrap()
}

/// メニューの文言から、アクセスキーの表記（「(&A)」や「&」）と末尾の「...」を除く（題名に使う）。
fn plain(text: &str) -> String {
    let mut t = text.to_string();
    if let Some(i) = t.find("(&") {
        if let Some(j) = t[i..].find(')') {
            t.replace_range(i..i + j + 1, "");
        }
    }
    t.replace('&', "")
        .trim_end_matches("...")
        .trim()
        .to_string()
}

/// 画面の部品。
#[derive(Clone)]
struct Controls {
    wnd: gui::WindowMain,
    grp_devices: gui::Button,
    lbl_input: gui::Label,
    lbl_monitor: gui::Label,
    lbl_send: gui::Label,
    cmb_input: gui::ComboBox,
    cmb_monitor: gui::ComboBox,
    cmb_send: gui::ComboBox,
    btn_start: gui::Button,
    /// モニターのオン・オフを切り替えるボタン（出力の欄のチェックボックスと連動する）。
    btn_monitor: gui::Button,
    lbl_state: gui::Label,

    lbl_in_level: gui::Label,
    lbl_out_level: gui::Label,
    pb_in: gui::ProgressBar,
    pb_out: gui::ProgressBar,
    lbl_in_db: gui::Label,
    lbl_out_db: gui::Label,

    grp_voice: gui::Button,
    chk_denoise: gui::CheckBox,
    lbl_strength: gui::Label,
    trk_strength: gui::Trackbar,
    lbl_strength_val: gui::Label,
    chk_pitch: gui::CheckBox,
    trk_pitch: gui::Trackbar,
    txt_pitch: gui::Edit,
    chk_formant: gui::CheckBox,
    trk_formant: gui::Trackbar,
    txt_formant: gui::Edit,
    lbl_unit: gui::Label,
    cmb_unit: gui::ComboBox,

    grp_output: gui::Button,
    chk_monitor: gui::CheckBox,
    trk_monitor: gui::Trackbar,
    lbl_monitor_db: gui::Label,
    chk_send: gui::CheckBox,
    trk_send: gui::Trackbar,
    lbl_send_db: gui::Label,

    grp_record: gui::Button,
    btn_record: gui::Button,
    chk_record_dry: gui::CheckBox,
    lbl_record_time: gui::Label,
    lbl_record_dir: gui::Label,
    lbl_record_path: gui::Label,
    btn_browse: gui::Button,

    grp_preset: gui::Button,
    cmb_preset: gui::ComboBox,
    btn_preset_save: gui::Button,
    btn_preset_delete: gui::Button,

    lbl_latency: gui::Label,
    btn_measure: gui::Button,
    status: gui::StatusBar,
}

/// 動作の状態。画面のスレッドだけで使う。
struct State {
    storage: Storage,
    settings: Settings,
    s: &'static Strings,
    inputs: Vec<DeviceInfo>,
    outputs: Vec<DeviceInfo>,
    presets: Vec<String>,
    session: Option<Session>,
    recorder: Option<(Recorder, Instant)>,
    /// 遅延の測定の解析を行うスレッド（測定中だけ動く）。
    probe: Option<JoinHandle<()>>,
    tick: u32,
    in_peak: f32,
    out_peak: f32,
    in_clip_until: Option<Instant>,
    out_clip_until: Option<Instant>,
    converting: Option<mpsc::Receiver<Result<PathBuf, String>>>,
    /// まだ保存していない変更があるか。
    dirty: bool,
    /// 最後の保存の失敗（ステータスバーに表示する）。
    save_error: Option<String>,
}

#[derive(Clone)]
struct App {
    c: Controls,
    st: Rc<RefCell<State>>,
}

fn group(wnd: &gui::WindowMain, pos: (i32, i32), size: (i32, i32)) -> gui::Button {
    gui::Button::new(
        wnd,
        gui::ButtonOpts {
            text: "",
            position: gui::dpi(pos.0, pos.1),
            width: gui::dpi_x(size.0),
            height: gui::dpi_y(size.1),
            control_style: co::BS::GROUPBOX,
            window_style: co::WS::CHILD | co::WS::VISIBLE,
            ..Default::default()
        },
    )
}

fn label(wnd: &gui::WindowMain, pos: (i32, i32), width: i32) -> gui::Label {
    gui::Label::new(
        wnd,
        gui::LabelOpts {
            text: "",
            position: gui::dpi(pos.0, pos.1),
            size: gui::dpi(width, 18),
            ..Default::default()
        },
    )
}

fn button(wnd: &gui::WindowMain, pos: (i32, i32), width: i32) -> gui::Button {
    gui::Button::new(
        wnd,
        gui::ButtonOpts {
            text: "",
            position: gui::dpi(pos.0, pos.1),
            width: gui::dpi_x(width),
            height: gui::dpi_y(26),
            ..Default::default()
        },
    )
}

fn check(wnd: &gui::WindowMain, pos: (i32, i32), width: i32) -> gui::CheckBox {
    gui::CheckBox::new(
        wnd,
        gui::CheckBoxOpts {
            text: "",
            position: gui::dpi(pos.0, pos.1),
            size: gui::dpi(width, 20),
            ..Default::default()
        },
    )
}

fn combo(wnd: &gui::WindowMain, pos: (i32, i32), width: i32) -> gui::ComboBox {
    gui::ComboBox::new(
        wnd,
        gui::ComboBoxOpts {
            position: gui::dpi(pos.0, pos.1),
            width: gui::dpi_x(width),
            ..Default::default()
        },
    )
}

fn trackbar(
    wnd: &gui::WindowMain,
    pos: (i32, i32),
    width: i32,
    range: (u32, u32),
) -> gui::Trackbar {
    gui::Trackbar::new(
        wnd,
        gui::TrackbarOpts {
            position: gui::dpi(pos.0, pos.1),
            size: gui::dpi(width, 28),
            range,
            ..Default::default()
        },
    )
}

fn progress(wnd: &gui::WindowMain, pos: (i32, i32), width: i32) -> gui::ProgressBar {
    gui::ProgressBar::new(
        wnd,
        gui::ProgressBarOpts {
            position: gui::dpi(pos.0, pos.1),
            size: gui::dpi(width, 16),
            range: (0, 600),
            ..Default::default()
        },
    )
}

fn edit(wnd: &gui::WindowMain, pos: (i32, i32), width: i32) -> gui::Edit {
    gui::Edit::new(
        wnd,
        gui::EditOpts {
            position: gui::dpi(pos.0, pos.1),
            width: gui::dpi_x(width),
            ..Default::default()
        },
    )
}

fn append(menu: &w::HMENU, id: u16, text: &str) -> w::AnyResult<()> {
    menu.AppendMenu(
        co::MF::STRING,
        w::IdMenu::Id(id),
        w::BmpPtrStr::from_str(text),
    )?;
    Ok(())
}

fn popup(parent: &w::HMENU, child: &w::HMENU, text: &str) -> w::AnyResult<()> {
    parent.AppendMenu(
        co::MF::POPUP,
        w::IdMenu::Menu(child),
        w::BmpPtrStr::from_str(text),
    )?;
    Ok(())
}

fn radio(menu: &w::HMENU, first: u16, last: u16, checked: u16) -> w::AnyResult<()> {
    menu.CheckMenuRadioItem(
        w::IdPos::Id(first),
        w::IdPos::Id(last),
        w::IdPos::Id(checked),
    )?;
    Ok(())
}

fn build_menu(s: &Strings, settings: &Settings) -> w::AnyResult<w::HMENU> {
    let file = w::HMENU::CreatePopupMenu()?;
    append(&file, IDM_CONVERT, s.menu_convert)?;
    append(&file, IDM_OPEN_RECORDINGS, s.menu_open_recordings)?;
    file.AppendMenu(co::MF::SEPARATOR, w::IdMenu::None, w::BmpPtrStr::None)?;
    append(&file, IDM_EXIT, s.menu_exit)?;

    let channel = w::HMENU::CreatePopupMenu()?;
    append(&channel, IDM_CH_LEFT, s.menu_channel_left)?;
    append(&channel, IDM_CH_RIGHT, s.menu_channel_right)?;
    append(&channel, IDM_CH_MIX, s.menu_channel_mix)?;
    let checked = match settings.input_channel {
        Channel::Left => IDM_CH_LEFT,
        Channel::Right => IDM_CH_RIGHT,
        Channel::Mix => IDM_CH_MIX,
    };
    radio(&channel, IDM_CH_LEFT, IDM_CH_MIX, checked)?;

    let format = w::HMENU::CreatePopupMenu()?;
    append(&format, IDM_FMT_F32, s.menu_format_f32)?;
    append(&format, IDM_FMT_I24, s.menu_format_i24)?;
    let checked = match settings.save_format {
        SaveFormat::F32 => IDM_FMT_F32,
        SaveFormat::I24 => IDM_FMT_I24,
    };
    radio(&format, IDM_FMT_F32, IDM_FMT_I24, checked)?;

    let lang = w::HMENU::CreatePopupMenu()?;
    append(&lang, IDM_LANG_AUTO, s.menu_lang_auto)?;
    append(&lang, IDM_LANG_JA, "日本語(&J)")?;
    append(&lang, IDM_LANG_EN, "English(&E)")?;
    let checked = match settings.language {
        Language::Auto => IDM_LANG_AUTO,
        Language::Ja => IDM_LANG_JA,
        Language::En => IDM_LANG_EN,
    };
    radio(&lang, IDM_LANG_AUTO, IDM_LANG_EN, checked)?;

    let settings_menu = w::HMENU::CreatePopupMenu()?;
    append(&settings_menu, IDM_LOW_LATENCY, s.menu_low_latency)?;
    settings_menu.CheckMenuItem(w::IdPos::Id(IDM_LOW_LATENCY), settings.low_latency)?;
    popup(&settings_menu, &channel, s.menu_channel)?;
    popup(&settings_menu, &format, s.menu_format)?;
    popup(&settings_menu, &lang, s.menu_language)?;

    let help = w::HMENU::CreatePopupMenu()?;
    append(&help, IDM_ABOUT, s.menu_about)?;

    let bar = w::HMENU::CreateMenu()?;
    popup(&bar, &file, s.menu_file)?;
    popup(&bar, &settings_menu, s.menu_settings)?;
    popup(&bar, &help, s.menu_help)?;
    Ok(bar)
}

impl App {
    fn create_and_run() -> w::AnyResult<i32> {
        let storage = Storage::beside_exe();
        let settings = storage.load();
        let s = strings(settings.language, windows_is_japanese());
        let menu = build_menu(s, &settings)?;

        let wnd = gui::WindowMain::new(gui::WindowMainOpts {
            title: "CPFVC",
            size: gui::dpi(560, 680),
            menu,
            style: co::WS::CAPTION
                | co::WS::SYSMENU
                | co::WS::MINIMIZEBOX
                | co::WS::CLIPCHILDREN
                | co::WS::BORDER
                | co::WS::VISIBLE,
            ..Default::default()
        });

        let pct_max = units::slider_max(Unit::Percent);
        let gain_max = (GAIN_MAX_DB - GAIN_MIN_DB) as u32;
        let c = Controls {
            grp_devices: group(&wnd, (8, 4), (544, 108)),
            lbl_input: label(&wnd, (20, 26), 80),
            cmb_input: combo(&wnd, (100, 22), 440),
            lbl_monitor: label(&wnd, (20, 54), 80),
            cmb_monitor: combo(&wnd, (100, 50), 440),
            lbl_send: label(&wnd, (20, 82), 80),
            cmb_send: combo(&wnd, (100, 78), 440),
            btn_start: button(&wnd, (8, 118), 110),
            btn_monitor: button(&wnd, (124, 118), 140),
            lbl_state: label(&wnd, (276, 124), 276),

            lbl_in_level: label(&wnd, (12, 156), 60),
            pb_in: progress(&wnd, (76, 156), 400),
            lbl_in_db: label(&wnd, (484, 156), 70),
            lbl_out_level: label(&wnd, (12, 178), 60),
            pb_out: progress(&wnd, (76, 178), 400),
            lbl_out_db: label(&wnd, (484, 178), 70),

            grp_voice: group(&wnd, (8, 202), (544, 150)),
            chk_denoise: check(&wnd, (20, 224), 130),
            lbl_strength: label(&wnd, (160, 226), 64),
            trk_strength: trackbar(&wnd, (226, 220), 254, (0, 100)),
            lbl_strength_val: label(&wnd, (486, 226), 60),
            chk_pitch: check(&wnd, (20, 258), 130),
            trk_pitch: trackbar(&wnd, (160, 252), 300, (0, pct_max)),
            txt_pitch: edit(&wnd, (466, 254), 76),
            chk_formant: check(&wnd, (20, 292), 130),
            trk_formant: trackbar(&wnd, (160, 286), 300, (0, pct_max)),
            txt_formant: edit(&wnd, (466, 288), 76),
            lbl_unit: label(&wnd, (20, 324), 60),
            cmb_unit: combo(&wnd, (84, 320), 120),

            grp_output: group(&wnd, (8, 358), (544, 76)),
            chk_monitor: check(&wnd, (20, 378), 110),
            trk_monitor: trackbar(&wnd, (140, 372), 320, (0, gain_max)),
            lbl_monitor_db: label(&wnd, (466, 378), 80),
            chk_send: check(&wnd, (20, 406), 110),
            trk_send: trackbar(&wnd, (140, 400), 320, (0, gain_max)),
            lbl_send_db: label(&wnd, (466, 406), 80),

            grp_record: group(&wnd, (8, 440), (544, 84)),
            btn_record: button(&wnd, (20, 460), 120),
            chk_record_dry: check(&wnd, (150, 464), 220),
            lbl_record_time: label(&wnd, (380, 466), 160),
            lbl_record_dir: label(&wnd, (20, 496), 60),
            lbl_record_path: label(&wnd, (84, 496), 370),
            btn_browse: button(&wnd, (460, 490), 82),

            grp_preset: group(&wnd, (8, 530), (544, 56)),
            cmb_preset: combo(&wnd, (20, 552), 300),
            btn_preset_save: button(&wnd, (330, 550), 100),
            btn_preset_delete: button(&wnd, (440, 550), 100),

            lbl_latency: label(&wnd, (12, 600), 420),
            btn_measure: button(&wnd, (440, 594), 112),
            status: gui::StatusBar::new(&wnd, &[gui::SbPart::Proportional(1)]),
            wnd,
        };

        let st = Rc::new(RefCell::new(State {
            storage,
            settings,
            s,
            inputs: Vec::new(),
            outputs: Vec::new(),
            presets: Vec::new(),
            session: None,
            recorder: None,
            probe: None,
            tick: 0,
            in_peak: 0.0,
            out_peak: 0.0,
            in_clip_until: None,
            out_clip_until: None,
            converting: None,
            dirty: false,
            save_error: None,
        }));
        let app = App { c, st };
        app.events();
        app.c.wnd.run_main(None)
    }

    fn s(&self) -> &'static Strings {
        self.st.borrow().s
    }

    /// 利用者の操作から始まる処理の結果を受け取り、エラーなら表示して処理を続ける。
    /// winsafeはイベントの処理がErrを返すとアプリを終了させるため。
    fn guard(&self, r: w::AnyResult<()>) -> w::AnyResult<()> {
        if let Err(e) = r {
            self.show_error(&format!("{e}"));
        }
        Ok(())
    }

    /// 画面の文言を、現在の言語で設定し直す。
    fn apply_texts(&self) -> w::AnyResult<()> {
        let s = self.s();
        let c = &self.c;
        for (h, t) in [
            (c.grp_devices.hwnd(), s.grp_devices),
            (c.lbl_input.hwnd(), s.lbl_input),
            (c.lbl_monitor.hwnd(), s.lbl_monitor),
            (c.lbl_send.hwnd(), s.lbl_send),
            (c.lbl_in_level.hwnd(), s.lbl_in_level),
            (c.lbl_out_level.hwnd(), s.lbl_out_level),
            (c.grp_voice.hwnd(), s.grp_voice),
            (c.chk_denoise.hwnd(), s.chk_denoise),
            (c.lbl_strength.hwnd(), s.lbl_strength),
            (c.chk_pitch.hwnd(), s.chk_pitch),
            (c.chk_formant.hwnd(), s.chk_formant),
            (c.lbl_unit.hwnd(), s.lbl_unit),
            (c.grp_output.hwnd(), s.grp_output),
            (c.chk_monitor.hwnd(), s.chk_monitor),
            (c.chk_send.hwnd(), s.chk_send),
            (c.grp_record.hwnd(), s.grp_record),
            (c.chk_record_dry.hwnd(), s.chk_record_dry),
            (c.lbl_record_dir.hwnd(), s.lbl_record_dir),
            (c.btn_browse.hwnd(), s.btn_browse),
            (c.grp_preset.hwnd(), s.grp_preset),
            (c.btn_preset_save.hwnd(), s.btn_preset_save),
            (c.btn_preset_delete.hwnd(), s.btn_preset_delete),
        ] {
            h.SetWindowText(t)?;
        }
        let sel = c.cmb_unit.items().selected_index();
        c.cmb_unit.items().delete_all();
        c.cmb_unit
            .items()
            .add(&[s.unit_semitone, s.unit_percent, s.unit_key])?;
        c.cmb_unit.items().select(sel.or(Some(0)));
        self.fill_devices()?;
        self.update_buttons()?;
        self.rebuild_menu()
    }

    fn rebuild_menu(&self) -> w::AnyResult<()> {
        let s = self.s();
        let settings = self.st.borrow().settings.clone();
        let mut old = self.c.wnd.hwnd().GetMenu();
        self.c.wnd.hwnd().SetMenu(&build_menu(s, &settings)?)?;
        if let Some(m) = old.as_mut() {
            let _ = m.DestroyMenu();
        }
        self.c.wnd.hwnd().DrawMenuBar()?;
        Ok(())
    }

    /// デバイスの一覧を取り直す。選択は、設定に保存したデバイスのIDで決める
    /// （接続されていないデバイスは「既定」と表示するが、設定は書き換えない）。
    fn fill_devices(&self) -> w::AnyResult<()> {
        let s = self.s();
        let inputs = list_devices(Direction::Capture).unwrap_or_default();
        let outputs = list_devices(Direction::Render).unwrap_or_default();
        let settings = self.st.borrow().settings.clone();
        let fill = |cmb: &gui::ComboBox,
                    first: &str,
                    list: &[DeviceInfo],
                    selected: &Option<String>|
         -> w::AnyResult<()> {
            cmb.items().delete_all();
            let mut items = vec![first.to_string()];
            items.extend(list.iter().map(|d| d.name.clone()));
            cmb.items().add(&items)?;
            let idx = selected
                .as_ref()
                .and_then(|id| list.iter().position(|d| &d.id == id))
                .map_or(0, |i| i + 1);
            cmb.items().select(Some(idx as u32));
            Ok(())
        };
        fill(
            &self.c.cmb_input,
            s.item_default_device,
            &inputs,
            &settings.input_device,
        )?;
        fill(
            &self.c.cmb_monitor,
            s.item_default_device,
            &outputs,
            &settings.monitor_device,
        )?;
        fill(
            &self.c.cmb_send,
            s.item_none,
            &outputs,
            &settings.send_device,
        )?;
        let mut st = self.st.borrow_mut();
        st.inputs = inputs;
        st.outputs = outputs;
        Ok(())
    }

    fn fill_presets(&self) -> w::AnyResult<()> {
        let dir = self.st.borrow().storage.presets_dir();
        let names = presets::list(&dir);
        let current = self.st.borrow().settings.preset.clone();
        self.c.cmb_preset.items().delete_all();
        if !names.is_empty() {
            self.c.cmb_preset.items().add(&names)?;
        }
        let idx = current.and_then(|n| names.iter().position(|x| *x == n));
        self.c.cmb_preset.items().select(idx.map(|i| i as u32));
        self.st.borrow_mut().presets = names;
        Ok(())
    }

    /// 設定の値を、画面の部品に反映する。
    fn show_settings(&self) -> w::AnyResult<()> {
        let st = self.st.borrow();
        let p = st.settings.params;
        let c = &self.c;
        c.chk_denoise.set_check(p.denoise.enabled);
        c.trk_strength
            .set_pos((p.denoise.strength * 100.0).round() as u32);
        c.lbl_strength_val
            .hwnd()
            .SetWindowText(&format!("{:.0}%", p.denoise.strength * 100.0))?;
        let unit = st.settings.unit;
        for trk in [&c.trk_pitch, &c.trk_formant] {
            trk.set_range(0, units::slider_max(unit));
        }
        c.chk_pitch.set_check(p.pitch.enabled);
        c.trk_pitch
            .set_pos(units::semitones_to_slider(p.pitch.semitones, unit));
        c.txt_pitch
            .set_text(&units::format(p.pitch.semitones, unit))?;
        c.chk_formant.set_check(p.formant.enabled);
        c.trk_formant
            .set_pos(units::semitones_to_slider(p.formant.semitones, unit));
        c.txt_formant
            .set_text(&units::format(p.formant.semitones, unit))?;
        let unit_idx = Unit::ALL.iter().position(|u| *u == unit).unwrap_or(0);
        c.cmb_unit.items().select(Some(unit_idx as u32));

        let gain_pos = |db: f32| (db.round() as i32 - GAIN_MIN_DB).max(0) as u32;
        c.chk_monitor.set_check(st.settings.monitor.enabled);
        c.trk_monitor.set_pos(gain_pos(st.settings.monitor.gain_db));
        c.lbl_monitor_db
            .hwnd()
            .SetWindowText(&format!("{:+.0} dB", st.settings.monitor.gain_db))?;
        c.chk_send.set_check(st.settings.send.enabled);
        c.trk_send.set_pos(gain_pos(st.settings.send.gain_db));
        c.lbl_send_db
            .hwnd()
            .SetWindowText(&format!("{:+.0} dB", st.settings.send.gain_db))?;

        c.chk_record_dry.set_check(st.settings.record_dry);
        let dir = st
            .settings
            .record_dir
            .clone()
            .unwrap_or_else(|| st.storage.default_record_dir());
        c.lbl_record_path
            .hwnd()
            .SetWindowText(&dir.display().to_string())?;
        Ok(())
    }

    fn update_buttons(&self) -> w::AnyResult<()> {
        let st = self.st.borrow();
        let s = st.s;
        let running = st.session.is_some();
        let recording = st.recorder.is_some();
        let measuring = st.probe.is_some();
        let c = &self.c;
        c.btn_start
            .hwnd()
            .SetWindowText(if running { s.btn_stop } else { s.btn_start })?;
        c.btn_monitor
            .hwnd()
            .SetWindowText(if st.settings.monitor.enabled {
                s.btn_monitor_on
            } else {
                s.btn_monitor_off
            })?;
        c.btn_record.hwnd().SetWindowText(if recording {
            s.btn_record_stop
        } else {
            s.btn_record
        })?;
        c.btn_measure.hwnd().SetWindowText(if measuring {
            s.btn_measure_stop
        } else {
            s.btn_measure
        })?;
        c.btn_record.hwnd().EnableWindow(running && !measuring);
        c.btn_measure.hwnd().EnableWindow(running && !recording);
        c.btn_start.hwnd().EnableWindow(!recording);
        for cmb in [&c.cmb_input, &c.cmb_monitor, &c.cmb_send] {
            cmb.hwnd().EnableWindow(!recording);
        }
        c.chk_record_dry.hwnd().EnableWindow(!recording);
        c.btn_browse.hwnd().EnableWindow(!recording);
        Ok(())
    }

    /// 変更の印を付ける。保存はタイマーと終了時にまとめて行う。
    fn mark_dirty(&self) {
        self.st.borrow_mut().dirty = true;
    }

    /// 設定を保存する。失敗は、ダイアログではなくステータスバーに表示する（繰り返し出さないため）。
    fn save_settings_now(&self) {
        let result = {
            let mut st = self.st.borrow_mut();
            st.dirty = false;
            st.storage.save(&st.settings)
        };
        let message = result.err().map(|e| format!("{e:#}"));
        let changed = {
            let mut st = self.st.borrow_mut();
            let changed = st.save_error != message;
            st.save_error = message;
            changed
        };
        if changed {
            let _ = self.set_status("");
        }
    }

    fn show_error(&self, text: &str) {
        let title = self.s().msg_error;
        let _ = self.c.wnd.hwnd().MessageBox(text, title, co::MB::ICONERROR);
    }

    /// パラメータが変わったときに、動作中の処理へ伝える。
    fn params_changed(&self) {
        let mut st = self.st.borrow_mut();
        st.settings.params = st.settings.params.sanitized();
        let p = st.settings.params;
        st.dirty = true;
        if let Some(sess) = st.session.as_mut() {
            sess.send(Command::Params(p));
        }
    }

    fn outputs_changed(&self) {
        let mut st = self.st.borrow_mut();
        let m = st.settings.monitor.clone();
        let snd = st.settings.send.clone();
        st.dirty = true;
        if let Some(sess) = st.session.as_mut() {
            sess.send(Command::Monitor {
                enabled: m.enabled,
                gain: db_to_gain(m.gain_db),
            });
            sess.send(Command::Send {
                enabled: snd.enabled,
                gain: db_to_gain(snd.gain_db),
            });
        }
    }

    /// デバイスの選択（コンボボックス）を、設定に写す。利用者が選んだときだけ呼ぶ。
    fn take_selected_devices(&self) {
        let mut st = self.st.borrow_mut();
        let pick = |cmb: &gui::ComboBox, list: &[DeviceInfo]| -> Option<String> {
            let i = cmb.items().selected_index()? as usize;
            if i == 0 {
                None
            } else {
                list.get(i - 1).map(|d| d.id.clone())
            }
        };
        st.settings.input_device = pick(&self.c.cmb_input, &st.inputs);
        st.settings.monitor_device = pick(&self.c.cmb_monitor, &st.outputs);
        st.settings.send_device = pick(&self.c.cmb_send, &st.outputs);
        st.dirty = true;
    }

    fn start(&self) -> w::AnyResult<()> {
        let s = self.s();
        let config = {
            let st = self.st.borrow();
            // 設定に残っているが一覧にないデバイス（接続されていない）は、画面の表示と同じく
            // 「既定」（送出用は「なし」）として扱う。
            let shown = |id: &Option<String>, list: &[DeviceInfo]| {
                id.clone().filter(|id| list.iter().any(|d| &d.id == id))
            };
            SessionConfig {
                input: shown(&st.settings.input_device, &st.inputs),
                monitor: shown(&st.settings.monitor_device, &st.outputs),
                send: shown(&st.settings.send_device, &st.outputs),
                channel: match st.settings.input_channel {
                    Channel::Left => InputChannel::Left,
                    Channel::Right => InputChannel::Right,
                    Channel::Mix => InputChannel::Mix,
                },
                shift: ShiftConfig::default(),
                params: st.settings.params,
                low_latency: st.settings.low_latency,
                output_margin_ms: 5.0,
            }
        };
        // 「既定のデバイス」を、実際のデバイスに置き換えて比べる。
        let same = {
            let st = self.st.borrow();
            let default_out = st
                .outputs
                .iter()
                .find(|d| d.is_default)
                .map(|d| d.id.clone());
            let monitor = config.monitor.clone().or(default_out);
            config.send.is_some() && config.send == monitor
        };
        if same {
            self.show_error(s.msg_same_device);
            return Ok(());
        }
        match Session::start(config) {
            Ok(sess) => {
                self.st.borrow_mut().session = Some(sess);
                self.outputs_changed();
            }
            Err(e) => self.show_error(&format!("{e:#}")),
        }
        self.update_buttons()
    }

    fn stop(&self) -> w::AnyResult<()> {
        // 先に音声の処理を止める。音声のスレッドが終わると、録音には停止が伝わり、測定のキューは
        // 手放される。音声のスレッドが指示を受け取れない状態（デバイスが止まった等）でも、
        // 録音と解析のスレッドを待ち続けることがない。
        let sess = self.st.borrow_mut().session.take();
        if let Some(sess) = sess {
            sess.stop();
        }
        self.stop_measure();
        self.stop_recording()
    }

    fn restart_if_running(&self) -> w::AnyResult<()> {
        let running = self.st.borrow().session.is_some();
        if running {
            self.stop()?;
            self.start()?;
        }
        Ok(())
    }

    fn record_dir(&self) -> PathBuf {
        let st = self.st.borrow();
        st.settings
            .record_dir
            .clone()
            .unwrap_or_else(|| st.storage.default_record_dir())
    }

    fn sample_format(&self) -> SampleFormat {
        match self.st.borrow().settings.save_format {
            SaveFormat::F32 => SampleFormat::F32,
            SaveFormat::I24 => SampleFormat::I24,
        }
    }

    fn start_recording(&self) -> w::AnyResult<()> {
        let dir = self.record_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let base = unique_base(&dir, &format!("cpfvc-{}", local_timestamp()));
        let with = |suffix: &str| {
            let mut p = base.clone().into_os_string();
            p.push(suffix);
            PathBuf::from(p)
        };
        let dry = self.st.borrow().settings.record_dry;
        let (recorder, cmd) = Recorder::start_with_format(
            ShiftConfig::default(),
            RecordingPaths {
                wet: with(".wav"),
                dry: dry.then(|| with("_original.wav")),
                params: Some(with(".json")),
            },
            self.sample_format(),
        );
        let sent = {
            let mut st = self.st.borrow_mut();
            match st.session.as_mut() {
                Some(sess) => sess.send(cmd),
                None => false,
            }
        };
        if sent {
            self.st.borrow_mut().recorder = Some((recorder, Instant::now()));
        } else {
            // 音声の処理へ伝えられなかった。録音のスレッドは、停止の印ですぐに終わる。
            let _ = recorder.finish();
        }
        self.update_buttons()
    }

    fn stop_recording(&self) -> w::AnyResult<()> {
        let recorder = self.st.borrow_mut().recorder.take();
        if let Some((recorder, _)) = recorder {
            if let Some(sess) = self.st.borrow_mut().session.as_mut() {
                sess.send(Command::StopRecording);
            }
            // 音声の処理が止まっていても、録音のスレッドは停止の印で終わる。
            let result = recorder.finish();
            self.c.lbl_record_time.hwnd().SetWindowText("")?;
            self.update_buttons()?;
            if let Err(e) = result {
                self.show_error(&format!("{}\n{e:#}", self.s().msg_record_failed));
            }
            return Ok(());
        }
        self.update_buttons()
    }

    fn stop_measure(&self) {
        let handle = {
            let mut st = self.st.borrow_mut();
            let handle = st.probe.take();
            if handle.is_some() {
                if let Some(sess) = st.session.as_mut() {
                    // 音声のスレッドが測定をやめると、解析のスレッドはキューが手放されたのを見て終わる。
                    sess.send(Command::Probe(None));
                }
            }
            handle
        };
        if let Some(h) = handle {
            // 解析のスレッドは、音声のスレッドがキューを手放すと終わる。音声のスレッドが指示を
            // 受け取れないときに画面が固まらないよう、待つ時間に上限を置く（あとは自分で終わる）。
            let deadline = Instant::now() + Duration::from_secs(2);
            while !h.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    fn toggle_measure(&self) -> w::AnyResult<()> {
        let measuring = self.st.borrow().probe.is_some();
        if measuring {
            self.stop_measure();
            return self.update_buttons();
        }
        let hint = self.s().msg_measure_hint;
        let ok = self.c.wnd.hwnd().MessageBox(
            hint,
            "CPFVC",
            co::MB::OKCANCEL | co::MB::ICONINFORMATION,
        )?;
        if ok != co::DLGID::OK {
            return Ok(());
        }
        let (tx, rx) = rtrb::RingBuffer::<f32>::new(SAMPLE_RATE as usize * 4);
        // 解析の側を先に作る（測定の信号をこのスレッドで作り、音声のスレッドで確保しないため）。
        let analyzer = ProbeAnalyzer::new(rx);
        {
            let mut st = self.st.borrow_mut();
            if let Some(sess) = st.session.as_mut() {
                let meters = sess.meters().clone();
                meters.reset_probe();
                if sess.send(Command::Probe(Some(tx))) {
                    st.probe = Some(analyzer.spawn(meters));
                }
            }
        }
        self.update_buttons()
    }

    /// 50msごとの更新（レベル、遅延、状態の表示、設定の保存）。
    fn on_timer(&self) -> w::AnyResult<()> {
        let (tick, dirty) = {
            let mut st = self.st.borrow_mut();
            st.tick = st.tick.wrapping_add(1);
            (st.tick, st.dirty)
        };
        if dirty && tick.is_multiple_of(SAVE_EVERY_TICKS) {
            self.save_settings_now();
        }
        self.check_recorder()?;
        self.poll_conversion()?;

        let mut st = self.st.borrow_mut();
        let s = st.s;
        let Some(sess) = st.session.as_ref() else {
            drop(st);
            self.c.pb_in.set_position(0);
            self.c.pb_out.set_position(0);
            self.c.lbl_in_db.hwnd().SetWindowText("")?;
            self.c.lbl_out_db.hwnd().SetWindowText("")?;
            self.c.lbl_state.hwnd().SetWindowText(s.status_stopped)?;
            self.c.lbl_latency.hwnd().SetWindowText("")?;
            return Ok(());
        };
        if let Some(e) = sess.error() {
            drop(st);
            self.stop()?;
            self.show_error(&e);
            return Ok(());
        }
        let m = sess.meters().take();
        let info = sess.info().clone();
        let now = Instant::now();
        // ピークは少しずつ下げて表示する（読みやすくするため）。
        st.in_peak = m.input_peak.max(st.in_peak * 0.85);
        st.out_peak = m.output_peak.max(st.out_peak * 0.85);
        if m.input_peak >= CLIP_LEVEL {
            st.in_clip_until = Some(now + Duration::from_secs(1));
        }
        if m.output_peak >= CLIP_LEVEL {
            st.out_clip_until = Some(now + Duration::from_secs(1));
        }
        let in_clip = st.in_clip_until.is_some_and(|t| t > now);
        let out_clip = st.out_clip_until.is_some_and(|t| t > now);
        let (in_peak, out_peak) = (st.in_peak, st.out_peak);
        let measuring = st.probe.is_some();
        let recording = st.recorder.is_some();
        let rec_time = st.recorder.as_ref().map(|(_, t)| t.elapsed().as_secs());
        drop(st);

        let ms = |samples: usize| samples as f32 * 1000.0 / SAMPLE_RATE as f32;
        let measured = if m.probe_latency_samples > 0 {
            let devices = ms(m.probe_latency_samples as usize);
            format!(
                "{:.0} ms（{} {devices:.0} ms）",
                devices + ms(info.processing_latency_samples),
                s.lbl_latency_devices
            )
        } else if measuring {
            s.latency_measuring.to_string()
        } else {
            s.latency_not_measured.to_string()
        };
        let mut state = if measuring {
            s.status_measuring.to_string()
        } else if recording {
            s.status_recording.to_string()
        } else {
            s.status_running.to_string()
        };
        if m.output_dropped > 0 {
            state += &format!("（{} {}）", s.status_dropouts, m.output_dropped);
        }
        if m.record_dropped > 0 && recording {
            state += &format!("（{} {}）", s.msg_record_dropped, m.record_dropped);
        }

        let bar = |pb: &gui::ProgressBar, v: f32| {
            // −60dBFS〜0dBFSを0〜600で表す。
            let db = to_dbfs(v).clamp(-60.0, 0.0);
            pb.set_position(((db + 60.0) * 10.0) as u32);
        };
        bar(&self.c.pb_in, in_peak);
        bar(&self.c.pb_out, out_peak);
        let level = |peak: f32, clip: bool| {
            let mut t = format!("{:.0} dB", to_dbfs(peak).max(-99.0));
            if clip {
                t += " ";
                t += s.lbl_clip;
            }
            t
        };
        self.c
            .lbl_in_db
            .hwnd()
            .SetWindowText(&level(in_peak, in_clip))?;
        self.c
            .lbl_out_db
            .hwnd()
            .SetWindowText(&level(out_peak, out_clip))?;
        self.c.lbl_state.hwnd().SetWindowText(&state)?;
        self.c.lbl_latency.hwnd().SetWindowText(&format!(
            "{}: {:.0} ms ／ {}: {measured}",
            s.lbl_latency_estimated,
            info.estimated_latency_ms(),
            s.lbl_latency_measured
        ))?;
        if let Some(sec) = rec_time {
            self.c.lbl_record_time.hwnd().SetWindowText(&format!(
                "{:02}:{:02}:{:02}",
                sec / 3600,
                sec / 60 % 60,
                sec % 60
            ))?;
        }
        Ok(())
    }

    /// 録音のスレッドが（ディスクの空き不足等で）途中で終わっていないかを見る。
    fn check_recorder(&self) -> w::AnyResult<()> {
        let finished = self
            .st
            .borrow()
            .recorder
            .as_ref()
            .is_some_and(|(r, _)| r.is_finished());
        if finished {
            self.stop_recording()?;
        }
        Ok(())
    }

    fn poll_conversion(&self) -> w::AnyResult<()> {
        let result = {
            let st = self.st.borrow();
            st.converting.as_ref().and_then(|rx| rx.try_recv().ok())
        };
        if let Some(r) = result {
            self.st.borrow_mut().converting = None;
            self.set_status("")?;
            match r {
                Ok(path) => {
                    let text = format!("{}\n{}", self.s().msg_convert_done, path.display());
                    let _ = self
                        .c
                        .wnd
                        .hwnd()
                        .MessageBox(&text, "CPFVC", co::MB::ICONINFORMATION);
                }
                Err(e) => self.show_error(&e),
            }
        }
        Ok(())
    }

    fn set_status(&self, text: &str) -> w::AnyResult<()> {
        let t = {
            let st = self.st.borrow();
            if !text.is_empty() {
                text.to_string()
            } else if !st.storage.writable {
                st.s.status_not_writable.to_string()
            } else if let Some(e) = &st.save_error {
                format!("{}: {e}", st.s.msg_save_failed)
            } else {
                String::new()
            }
        };
        self.c.status.parts().get(0).set_text(&t)?;
        Ok(())
    }

    fn open_dialog(&self) -> w::AnyResult<Option<PathBuf>> {
        let s = self.s();
        let d = w::CoCreateInstance::<w::IFileOpenDialog>(
            &co::CLSID::FileOpenDialog,
            None::<&w::IUnknown>,
            co::CLSCTX::INPROC_SERVER,
        )?;
        d.SetOptions(d.GetOptions()? | co::FOS::FORCEFILESYSTEM | co::FOS::FILEMUSTEXIST)?;
        d.SetFileTypes(&[(s.filter_wav, "*.wav")])?;
        if d.Show(self.c.wnd.hwnd())? {
            Ok(Some(PathBuf::from(
                d.GetResult()?.GetDisplayName(co::SIGDN::FILESYSPATH)?,
            )))
        } else {
            Ok(None)
        }
    }

    fn save_dialog(&self, suggested: &str) -> w::AnyResult<Option<PathBuf>> {
        let s = self.s();
        let d = w::CoCreateInstance::<w::IFileSaveDialog>(
            &co::CLSID::FileSaveDialog,
            None::<&w::IUnknown>,
            co::CLSCTX::INPROC_SERVER,
        )?;
        d.SetOptions(d.GetOptions()? | co::FOS::FORCEFILESYSTEM | co::FOS::OVERWRITEPROMPT)?;
        d.SetFileTypes(&[(s.filter_wav, "*.wav")])?;
        d.SetDefaultExtension("wav")?;
        d.SetFileName(suggested)?;
        if d.Show(self.c.wnd.hwnd())? {
            Ok(Some(PathBuf::from(
                d.GetResult()?.GetDisplayName(co::SIGDN::FILESYSPATH)?,
            )))
        } else {
            Ok(None)
        }
    }

    fn folder_dialog(&self) -> w::AnyResult<Option<PathBuf>> {
        let d = w::CoCreateInstance::<w::IFileOpenDialog>(
            &co::CLSID::FileOpenDialog,
            None::<&w::IUnknown>,
            co::CLSCTX::INPROC_SERVER,
        )?;
        d.SetOptions(d.GetOptions()? | co::FOS::FORCEFILESYSTEM | co::FOS::PICKFOLDERS)?;
        if d.Show(self.c.wnd.hwnd())? {
            Ok(Some(PathBuf::from(
                d.GetResult()?.GetDisplayName(co::SIGDN::FILESYSPATH)?,
            )))
        } else {
            Ok(None)
        }
    }

    fn convert_file(&self) -> w::AnyResult<()> {
        if self.st.borrow().converting.is_some() {
            return Ok(());
        }
        let Some(input) = self.open_dialog()? else {
            return Ok(());
        };
        let stem = input
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(output) = self.save_dialog(&format!("{stem}_cpfvc.wav"))? else {
            return Ok(());
        };
        let (params, channel) = {
            let st = self.st.borrow();
            let ch = match st.settings.input_channel {
                Channel::Left => wavfile::Channel::Left,
                Channel::Right => wavfile::Channel::Right,
                Channel::Mix => wavfile::Channel::Mix,
            };
            (st.settings.params, ch)
        };
        let format = match self.sample_format() {
            SampleFormat::F32 => wavfile::Format::F32,
            SampleFormat::I24 => wavfile::Format::I24,
        };
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let r = (|| -> anyhow::Result<PathBuf> {
                let samples = wavfile::read_mono_48k(&input, channel)?;
                let out = cpfvc_dsp::convert(ShiftConfig::default(), &params, &samples);
                wavfile::write_mono_48k(&output, &out, format)?;
                // 変換に使った設定も残す（あとで同じ変換をやり直せるように）。
                let json = output.with_extension("json");
                std::fs::write(&json, serde_json::to_string_pretty(&params)? + "\n")?;
                Ok(output)
            })();
            let _ = tx.send(r.map_err(|e| format!("{e:#}")));
        });
        self.st.borrow_mut().converting = Some(rx);
        self.set_status(self.s().msg_converting)
    }

    fn open_folder(&self, dir: &Path) -> w::AnyResult<()> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        self.c.wnd.hwnd().ShellExecute(
            "open",
            &dir.display().to_string(),
            None,
            None,
            co::SW::SHOWNORMAL,
        )?;
        Ok(())
    }

    /// プリセット名を尋ねる小さなウィンドウ。winsafeのWindowModalは通常のウィンドウなので、
    /// 閉じるときはEndDialogではなくclose（WM_CLOSE）を使う。
    fn ask_preset_name(&self, initial: &str) -> w::AnyResult<Option<String>> {
        let s = self.s();
        let dlg = gui::WindowModal::new(gui::WindowModalOpts {
            title: s.dlg_preset_name_title,
            size: gui::dpi(320, 110),
            ..Default::default()
        });
        let _lbl = gui::Label::new(
            &dlg,
            gui::LabelOpts {
                text: s.dlg_preset_name,
                position: gui::dpi(12, 14),
                size: gui::dpi(296, 18),
                ..Default::default()
            },
        );
        let txt = gui::Edit::new(
            &dlg,
            gui::EditOpts {
                text: initial,
                position: gui::dpi(12, 36),
                width: gui::dpi_x(296),
                ..Default::default()
            },
        );
        let ok = gui::Button::new(
            &dlg,
            gui::ButtonOpts {
                text: s.dlg_ok,
                position: gui::dpi(132, 72),
                width: gui::dpi_x(84),
                height: gui::dpi_y(26),
                control_style: co::BS::DEFPUSHBUTTON,
                ..Default::default()
            },
        );
        let cancel = gui::Button::new(
            &dlg,
            gui::ButtonOpts {
                text: s.dlg_cancel,
                position: gui::dpi(224, 72),
                width: gui::dpi_x(84),
                height: gui::dpi_y(26),
                ..Default::default()
            },
        );
        let result: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        {
            let (dlg2, txt2, res) = (dlg.clone(), txt.clone(), result.clone());
            ok.on().bn_clicked(move || {
                *res.borrow_mut() = Some(txt2.text().unwrap_or_default());
                dlg2.close();
                Ok(())
            });
        }
        {
            let dlg2 = dlg.clone();
            cancel.on().bn_clicked(move || {
                dlg2.close();
                Ok(())
            });
        }
        {
            let txt2 = txt.clone();
            dlg.on().wm_create(move |_| {
                let _ = txt2.focus();
                txt2.set_selection(0, -1);
                Ok(0)
            });
        }
        dlg.show_modal(&self.c.wnd)?;
        let r = result.borrow().clone();
        Ok(r)
    }

    fn save_preset(&self) -> w::AnyResult<()> {
        let s = self.s();
        let initial = self.st.borrow().settings.preset.clone().unwrap_or_default();
        let Some(name) = self.ask_preset_name(&initial)? else {
            return Ok(());
        };
        let Ok(name) = presets::validate_name(&name) else {
            self.show_error(s.msg_preset_invalid);
            return Ok(());
        };
        if self.st.borrow().presets.contains(&name) {
            let r = self.c.wnd.hwnd().MessageBox(
                s.msg_preset_overwrite,
                s.dlg_preset_name_title,
                co::MB::YESNO | co::MB::ICONQUESTION,
            )?;
            if r != co::DLGID::YES {
                return Ok(());
            }
        }
        let (dir, params) = {
            let st = self.st.borrow();
            (st.storage.presets_dir(), st.settings.params)
        };
        presets::save(&dir, &name, &params).map_err(|e| format!("{e:#}"))?;
        self.st.borrow_mut().settings.preset = Some(name);
        self.mark_dirty();
        self.fill_presets()
    }

    fn delete_preset(&self) -> w::AnyResult<()> {
        let s = self.s();
        let Some(i) = self.c.cmb_preset.items().selected_index() else {
            return Ok(());
        };
        let Some(name) = self.st.borrow().presets.get(i as usize).cloned() else {
            return Ok(());
        };
        let r = self.c.wnd.hwnd().MessageBox(
            &format!("{}\n{name}", s.msg_preset_delete),
            s.grp_preset,
            co::MB::YESNO | co::MB::ICONQUESTION,
        )?;
        if r != co::DLGID::YES {
            return Ok(());
        }
        let dir = self.st.borrow().storage.presets_dir();
        presets::delete(&dir, &name).map_err(|e| format!("{e:#}"))?;
        self.st.borrow_mut().settings.preset = None;
        self.mark_dirty();
        self.fill_presets()
    }

    fn load_preset(&self) -> w::AnyResult<()> {
        let Some(i) = self.c.cmb_preset.items().selected_index() else {
            return Ok(());
        };
        let (dir, name) = {
            let st = self.st.borrow();
            (
                st.storage.presets_dir(),
                st.presets.get(i as usize).cloned(),
            )
        };
        let Some(name) = name else { return Ok(()) };
        let p = presets::load(&dir, &name).map_err(|e| format!("{e:#}"))?;
        {
            let mut st = self.st.borrow_mut();
            st.settings.params = p;
            st.settings.preset = Some(name);
        }
        self.show_settings()?;
        self.params_changed();
        Ok(())
    }

    /// ピッチ・フォルマントの欄に入力された値を読む。表示のままなら何もしない
    /// （表示の桁に丸めた値で上書きしないため）。
    fn read_shift_text(&self, formant: bool) -> w::AnyResult<()> {
        let (txt, trk) = if formant {
            (&self.c.txt_formant, &self.c.trk_formant)
        } else {
            (&self.c.txt_pitch, &self.c.trk_pitch)
        };
        let (unit, current) = {
            let st = self.st.borrow();
            let p = &st.settings.params;
            let v = if formant {
                p.formant.semitones
            } else {
                p.pitch.semitones
            };
            (st.settings.unit, v)
        };
        let text = txt.text()?;
        if text.trim() == units::format(current, unit) {
            return Ok(());
        }
        let v = units::parse(&text, unit).unwrap_or(current);
        {
            let mut st = self.st.borrow_mut();
            if formant {
                st.settings.params.formant.semitones = v;
            } else {
                st.settings.params.pitch.semitones = v;
            }
        }
        trk.set_pos(units::semitones_to_slider(v, unit));
        txt.set_text(&units::format(v, unit))?;
        self.params_changed();
        Ok(())
    }

    fn set_language(&self, lang: Language) -> w::AnyResult<()> {
        {
            let mut st = self.st.borrow_mut();
            st.settings.language = lang;
            st.s = strings(lang, windows_is_japanese());
            st.dirty = true;
        }
        self.apply_texts()?;
        self.show_settings()?;
        self.set_status("")
    }

    fn set_channel(&self, channel: Channel) -> w::AnyResult<()> {
        // 録音中に切り替えると録音が止まるため、録音中は受け付けない。
        if self.st.borrow().recorder.is_some() {
            return Ok(());
        }
        {
            let mut st = self.st.borrow_mut();
            st.settings.input_channel = channel;
            st.dirty = true;
        }
        self.rebuild_menu()?;
        self.restart_if_running()
    }

    fn set_format(&self, format: SaveFormat) -> w::AnyResult<()> {
        {
            let mut st = self.st.borrow_mut();
            st.settings.save_format = format;
            st.dirty = true;
        }
        self.rebuild_menu()
    }

    fn toggle_low_latency(&self) -> w::AnyResult<()> {
        // 録音中に切り替えると録音が止まるため、録音中は受け付けない。
        if self.st.borrow().recorder.is_some() {
            return Ok(());
        }
        {
            let mut st = self.st.borrow_mut();
            st.settings.low_latency = !st.settings.low_latency;
            st.dirty = true;
        }
        self.rebuild_menu()?;
        self.restart_if_running()
    }

    fn events(&self) {
        let app = self.clone();
        self.c.wnd.on().wm_create(move |_| {
            app.apply_texts()?;
            app.fill_presets()?;
            app.show_settings()?;
            app.set_status("")?;
            app.c.wnd.hwnd().SetTimer(TIMER_ID, TIMER_MS, None)?;
            Ok(0)
        });

        let app = self.clone();
        self.c
            .wnd
            .on()
            .wm_timer(TIMER_ID, move || app.guard(app.on_timer()));

        // グループボックス（ボタンのクラス）は、親が背景の色を返さないと内側を白で塗る。
        // ほかのコントロールとウィンドウに合わせて、ボタンの面の色（システムのブラシ）を返す。
        self.c
            .wnd
            .on()
            .wm_ctl_color_btn(|_| Ok(w::HBRUSH::GetSysColorBrush(co::COLOR::BTNFACE)?));
        // ビジュアルスタイルが有効なときは、グループボックスと静的コントロールはこちらで色を求める。
        self.c.wnd.on().wm_ctl_color_static(|p| {
            p.hdc.SetBkMode(co::BKMODE::TRANSPARENT)?;
            Ok(w::HBRUSH::GetSysColorBrush(co::COLOR::BTNFACE)?)
        });

        let app = self.clone();
        self.c.wnd.on().wm_close(move || {
            let _ = app.stop();
            // 欄に入力したまま閉じたときも、その値を保存する（フォーカスが外れるのは保存のあとになるため）。
            let _ = app.read_shift_text(false);
            let _ = app.read_shift_text(true);
            app.save_settings_now();
            app.c.wnd.hwnd().DestroyWindow()?;
            Ok(())
        });

        let app = self.clone();
        self.c.btn_start.on().bn_clicked(move || {
            let running = app.st.borrow().session.is_some();
            app.guard(if running { app.stop() } else { app.start() })
        });

        for cmb in [&self.c.cmb_input, &self.c.cmb_monitor, &self.c.cmb_send] {
            let app = self.clone();
            cmb.on().cbn_sel_change(move || {
                app.take_selected_devices();
                app.guard(app.restart_if_running())
            });
            // 開いたときに一覧を取り直す（あとから接続したデバイスを選べるように）。
            let app = self.clone();
            cmb.on()
                .cbn_drop_down(move || app.guard(app.fill_devices()));
        }

        // ノイズ除去・ピッチ・フォルマントのオン・オフ。
        let app = self.clone();
        self.c.chk_denoise.on().bn_clicked(move || {
            app.st.borrow_mut().settings.params.denoise.enabled = app.c.chk_denoise.is_checked();
            app.params_changed();
            Ok(())
        });
        let app = self.clone();
        self.c.chk_pitch.on().bn_clicked(move || {
            app.st.borrow_mut().settings.params.pitch.enabled = app.c.chk_pitch.is_checked();
            app.params_changed();
            Ok(())
        });
        let app = self.clone();
        self.c.chk_formant.on().bn_clicked(move || {
            app.st.borrow_mut().settings.params.formant.enabled = app.c.chk_formant.is_checked();
            app.params_changed();
            Ok(())
        });

        // トラックバーは、親のWM_HSCROLLで受け取る。
        let app = self.clone();
        self.c.wnd.on().wm_h_scroll(move |p| {
            let Some(h) = p.hcontrol else { return Ok(()) };
            let r = app.on_slider(&h);
            app.guard(r)
        });

        let app = self.clone();
        self.c
            .txt_pitch
            .on()
            .en_kill_focus(move || app.guard(app.read_shift_text(false)));
        let app = self.clone();
        self.c
            .txt_formant
            .on()
            .en_kill_focus(move || app.guard(app.read_shift_text(true)));

        let app = self.clone();
        self.c.cmb_unit.on().cbn_sel_change(move || {
            let i = app.c.cmb_unit.items().selected_index().unwrap_or(0) as usize;
            {
                let mut st = app.st.borrow_mut();
                st.settings.unit = Unit::ALL[i.min(Unit::ALL.len() - 1)];
                st.dirty = true;
            }
            app.guard(app.show_settings())
        });

        let app = self.clone();
        self.c.chk_monitor.on().bn_clicked(move || {
            app.st.borrow_mut().settings.monitor.enabled = app.c.chk_monitor.is_checked();
            app.outputs_changed();
            app.guard(app.update_buttons())
        });
        let app = self.clone();
        self.c.btn_monitor.on().bn_clicked(move || {
            let enabled = {
                let mut st = app.st.borrow_mut();
                st.settings.monitor.enabled = !st.settings.monitor.enabled;
                st.settings.monitor.enabled
            };
            app.c.chk_monitor.set_check(enabled);
            app.outputs_changed();
            app.guard(app.update_buttons())
        });
        let app = self.clone();
        self.c.chk_send.on().bn_clicked(move || {
            app.st.borrow_mut().settings.send.enabled = app.c.chk_send.is_checked();
            app.outputs_changed();
            Ok(())
        });

        let app = self.clone();
        self.c.btn_record.on().bn_clicked(move || {
            let recording = app.st.borrow().recorder.is_some();
            app.guard(if recording {
                app.stop_recording()
            } else {
                app.start_recording()
            })
        });
        let app = self.clone();
        self.c.chk_record_dry.on().bn_clicked(move || {
            let mut st = app.st.borrow_mut();
            st.settings.record_dry = app.c.chk_record_dry.is_checked();
            st.dirty = true;
            Ok(())
        });
        let app = self.clone();
        self.c
            .btn_browse
            .on()
            .bn_clicked(move || app.guard(app.browse_record_dir()));

        let app = self.clone();
        self.c
            .cmb_preset
            .on()
            .cbn_sel_change(move || app.guard(app.load_preset()));
        let app = self.clone();
        self.c
            .btn_preset_save
            .on()
            .bn_clicked(move || app.guard(app.save_preset()));
        let app = self.clone();
        self.c
            .btn_preset_delete
            .on()
            .bn_clicked(move || app.guard(app.delete_preset()));

        let app = self.clone();
        self.c
            .btn_measure
            .on()
            .bn_clicked(move || app.guard(app.toggle_measure()));

        // メニュー。
        let app = self.clone();
        self.c
            .wnd
            .on()
            .wm_command_acc_menu(IDM_CONVERT, move || app.guard(app.convert_file()));
        let app = self.clone();
        self.c
            .wnd
            .on()
            .wm_command_acc_menu(IDM_OPEN_RECORDINGS, move || {
                let dir = app.record_dir();
                app.guard(app.open_folder(&dir))
            });
        let app = self.clone();
        self.c.wnd.on().wm_command_acc_menu(IDM_EXIT, move || {
            app.c.wnd.close();
            Ok(())
        });
        let app = self.clone();
        self.c
            .wnd
            .on()
            .wm_command_acc_menu(IDM_LOW_LATENCY, move || app.guard(app.toggle_low_latency()));
        for (id, lang) in [
            (IDM_LANG_AUTO, Language::Auto),
            (IDM_LANG_JA, Language::Ja),
            (IDM_LANG_EN, Language::En),
        ] {
            let app = self.clone();
            self.c
                .wnd
                .on()
                .wm_command_acc_menu(id, move || app.guard(app.set_language(lang)));
        }
        for (id, ch) in [
            (IDM_CH_LEFT, Channel::Left),
            (IDM_CH_RIGHT, Channel::Right),
            (IDM_CH_MIX, Channel::Mix),
        ] {
            let app = self.clone();
            self.c
                .wnd
                .on()
                .wm_command_acc_menu(id, move || app.guard(app.set_channel(ch)));
        }
        for (id, fmt) in [
            (IDM_FMT_F32, SaveFormat::F32),
            (IDM_FMT_I24, SaveFormat::I24),
        ] {
            let app = self.clone();
            self.c
                .wnd
                .on()
                .wm_command_acc_menu(id, move || app.guard(app.set_format(fmt)));
        }
        let app = self.clone();
        self.c.wnd.on().wm_command_acc_menu(IDM_ABOUT, move || {
            let s = app.s();
            let text = s.msg_about.replace("{version}", env!("CARGO_PKG_VERSION"));
            let title = plain(s.menu_about);
            let _ = app
                .c
                .wnd
                .hwnd()
                .MessageBox(&text, &title, co::MB::ICONINFORMATION);
            Ok(())
        });
    }

    fn browse_record_dir(&self) -> w::AnyResult<()> {
        if let Some(dir) = self.folder_dialog()? {
            {
                let mut st = self.st.borrow_mut();
                st.settings.record_dir = Some(dir);
                st.dirty = true;
            }
            self.show_settings()?;
        }
        Ok(())
    }

    /// スライダーが動いたとき。
    fn on_slider(&self, h: &w::HWND) -> w::AnyResult<()> {
        let c = &self.c;
        let unit = self.st.borrow().settings.unit;
        if *h == *c.trk_strength.hwnd() {
            let v = c.trk_strength.pos() as f32 / 100.0;
            self.st.borrow_mut().settings.params.denoise.strength = v;
            c.lbl_strength_val
                .hwnd()
                .SetWindowText(&format!("{:.0}%", v * 100.0))?;
            self.params_changed();
        } else if *h == *c.trk_pitch.hwnd() {
            let v = units::slider_to_semitones(c.trk_pitch.pos(), unit);
            self.st.borrow_mut().settings.params.pitch.semitones = v;
            c.txt_pitch.set_text(&units::format(v, unit))?;
            self.params_changed();
        } else if *h == *c.trk_formant.hwnd() {
            let v = units::slider_to_semitones(c.trk_formant.pos(), unit);
            self.st.borrow_mut().settings.params.formant.semitones = v;
            c.txt_formant.set_text(&units::format(v, unit))?;
            self.params_changed();
        } else if *h == *c.trk_monitor.hwnd() {
            let db = (c.trk_monitor.pos() as i32 + GAIN_MIN_DB) as f32;
            self.st.borrow_mut().settings.monitor.gain_db = db;
            c.lbl_monitor_db
                .hwnd()
                .SetWindowText(&format!("{db:+.0} dB"))?;
            self.outputs_changed();
        } else if *h == *c.trk_send.hwnd() {
            let db = (c.trk_send.pos() as i32 + GAIN_MIN_DB) as f32;
            self.st.borrow_mut().settings.send.gain_db = db;
            c.lbl_send_db
                .hwnd()
                .SetWindowText(&format!("{db:+.0} dB"))?;
            self.outputs_changed();
        }
        Ok(())
    }
}
