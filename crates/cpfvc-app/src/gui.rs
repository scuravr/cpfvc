//! 画面（Win32の標準のコントロール）。処理はcpfvc-dspとcpfvc-audioにあり、ここは操作と表示だけを行う。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Instant;

use cpfvc_audio::meters::to_dbfs;
use cpfvc_audio::pipeline::Command;
use cpfvc_audio::probe::ProbeAnalyzer;
use cpfvc_audio::wasapi_io::{DeviceInfo, InputChannel, Session, SessionConfig, list_devices};
use cpfvc_audio::{Recorder, RecordingPaths, wavfile};
use cpfvc_dsp::{SAMPLE_RATE, ShiftConfig};
use wasapi::Direction;
use winsafe::{self as w, co, gui, prelude::*};

use crate::core::i18n::{Strings, strings};
use crate::core::presets;
use crate::core::settings::{Channel, Language, Settings, Storage};
use crate::core::units::{self, Unit};

const TIMER_ID: usize = 1;
const TIMER_MS: u32 = 50;

const IDM_CONVERT: u16 = 1001;
const IDM_OPEN_RECORDINGS: u16 = 1002;
const IDM_EXIT: u16 = 1003;
const IDM_LOW_LATENCY: u16 = 1101;
const IDM_LANG_AUTO: u16 = 1111;
const IDM_LANG_JA: u16 = 1112;
const IDM_LANG_EN: u16 = 1113;
const IDM_ABOUT: u16 = 1201;

/// 音量のトラックバー（dB）の範囲。
const GAIN_MIN_DB: i32 = -40;
const GAIN_MAX_DB: i32 = 12;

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
    analyzer: Option<ProbeAnalyzer>,
    tick: u32,
    in_peak: f32,
    out_peak: f32,
    dropouts: u64,
    measured_ms: Option<f32>,
    converting: Option<mpsc::Receiver<Result<PathBuf, String>>>,
    error: Option<String>,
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

fn build_menu(s: &Strings, settings: &Settings) -> w::AnyResult<w::HMENU> {
    let file = w::HMENU::CreatePopupMenu()?;
    file.AppendMenu(
        co::MF::STRING,
        w::IdMenu::Id(IDM_CONVERT),
        w::BmpPtrStr::from_str(s.menu_convert),
    )?;
    file.AppendMenu(
        co::MF::STRING,
        w::IdMenu::Id(IDM_OPEN_RECORDINGS),
        w::BmpPtrStr::from_str(s.menu_open_recordings),
    )?;
    file.AppendMenu(co::MF::SEPARATOR, w::IdMenu::None, w::BmpPtrStr::None)?;
    file.AppendMenu(
        co::MF::STRING,
        w::IdMenu::Id(IDM_EXIT),
        w::BmpPtrStr::from_str(s.menu_exit),
    )?;

    let lang = w::HMENU::CreatePopupMenu()?;
    lang.AppendMenu(
        co::MF::STRING,
        w::IdMenu::Id(IDM_LANG_AUTO),
        w::BmpPtrStr::from_str(s.menu_lang_auto),
    )?;
    lang.AppendMenu(
        co::MF::STRING,
        w::IdMenu::Id(IDM_LANG_JA),
        w::BmpPtrStr::from_str("日本語(&J)"),
    )?;
    lang.AppendMenu(
        co::MF::STRING,
        w::IdMenu::Id(IDM_LANG_EN),
        w::BmpPtrStr::from_str("English(&E)"),
    )?;
    let checked = match settings.language {
        Language::Auto => IDM_LANG_AUTO,
        Language::Ja => IDM_LANG_JA,
        Language::En => IDM_LANG_EN,
    };
    lang.CheckMenuRadioItem(
        w::IdPos::Id(IDM_LANG_AUTO),
        w::IdPos::Id(IDM_LANG_EN),
        w::IdPos::Id(checked),
    )?;

    let settings_menu = w::HMENU::CreatePopupMenu()?;
    settings_menu.AppendMenu(
        co::MF::STRING,
        w::IdMenu::Id(IDM_LOW_LATENCY),
        w::BmpPtrStr::from_str(s.menu_low_latency),
    )?;
    settings_menu.CheckMenuItem(w::IdPos::Id(IDM_LOW_LATENCY), settings.low_latency)?;
    settings_menu.AppendMenu(
        co::MF::POPUP,
        w::IdMenu::Menu(&lang),
        w::BmpPtrStr::from_str(s.menu_language),
    )?;

    let help = w::HMENU::CreatePopupMenu()?;
    help.AppendMenu(
        co::MF::STRING,
        w::IdMenu::Id(IDM_ABOUT),
        w::BmpPtrStr::from_str(s.menu_about),
    )?;

    let bar = w::HMENU::CreateMenu()?;
    bar.AppendMenu(
        co::MF::POPUP,
        w::IdMenu::Menu(&file),
        w::BmpPtrStr::from_str(s.menu_file),
    )?;
    bar.AppendMenu(
        co::MF::POPUP,
        w::IdMenu::Menu(&settings_menu),
        w::BmpPtrStr::from_str(s.menu_settings),
    )?;
    bar.AppendMenu(
        co::MF::POPUP,
        w::IdMenu::Menu(&help),
        w::BmpPtrStr::from_str(s.menu_help),
    )?;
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
            lbl_strength: label(&wnd, (160, 226), 40),
            trk_strength: trackbar(&wnd, (200, 220), 280, (0, 100)),
            lbl_strength_val: label(&wnd, (486, 226), 60),
            chk_pitch: check(&wnd, (20, 258), 130),
            trk_pitch: trackbar(&wnd, (160, 252), 300, (0, units::slider_max(Unit::Percent))),
            txt_pitch: edit(&wnd, (466, 254), 76),
            chk_formant: check(&wnd, (20, 292), 130),
            trk_formant: trackbar(&wnd, (160, 286), 300, (0, units::slider_max(Unit::Percent))),
            txt_formant: edit(&wnd, (466, 288), 76),
            lbl_unit: label(&wnd, (20, 324), 60),
            cmb_unit: combo(&wnd, (84, 320), 120),

            grp_output: group(&wnd, (8, 358), (544, 76)),
            chk_monitor: check(&wnd, (20, 378), 110),
            trk_monitor: trackbar(
                &wnd,
                (140, 372),
                320,
                (0, (GAIN_MAX_DB - GAIN_MIN_DB) as u32),
            ),
            lbl_monitor_db: label(&wnd, (466, 378), 80),
            chk_send: check(&wnd, (20, 406), 110),
            trk_send: trackbar(
                &wnd,
                (140, 400),
                320,
                (0, (GAIN_MAX_DB - GAIN_MIN_DB) as u32),
            ),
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
            analyzer: None,
            tick: 0,
            in_peak: 0.0,
            out_peak: 0.0,
            dropouts: 0,
            measured_ms: None,
            converting: None,
            error: None,
        }));
        let app = App { c, st };
        app.events();
        app.c.wnd.run_main(None)
    }

    fn s(&self) -> &'static Strings {
        self.st.borrow().s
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
        let settings = self.st.borrow().settings.clone();
        let mut old = c.wnd.hwnd().GetMenu();
        c.wnd.hwnd().SetMenu(&build_menu(s, &settings)?)?;
        if let Some(m) = old.as_mut() {
            let _ = m.DestroyMenu();
        }
        c.wnd.hwnd().DrawMenuBar()?;
        Ok(())
    }

    fn fill_devices(&self) -> w::AnyResult<()> {
        let s = self.s();
        let (inputs, outputs) = (
            list_devices(Direction::Capture).unwrap_or_default(),
            list_devices(Direction::Render).unwrap_or_default(),
        );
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
            .set_text(&units::format(p.pitch.semitones, st.settings.unit))?;
        c.chk_formant.set_check(p.formant.enabled);
        c.trk_formant
            .set_pos(units::semitones_to_slider(p.formant.semitones, unit));
        c.txt_formant
            .set_text(&units::format(p.formant.semitones, st.settings.unit))?;
        let unit_idx = Unit::ALL
            .iter()
            .position(|u| *u == st.settings.unit)
            .unwrap_or(0);
        c.cmb_unit.items().select(Some(unit_idx as u32));

        c.chk_monitor.set_check(st.settings.monitor.enabled);
        c.trk_monitor
            .set_pos((st.settings.monitor.gain_db.round() as i32 - GAIN_MIN_DB).max(0) as u32);
        c.lbl_monitor_db
            .hwnd()
            .SetWindowText(&format!("{:+.0} dB", st.settings.monitor.gain_db))?;
        c.chk_send.set_check(st.settings.send.enabled);
        c.trk_send
            .set_pos((st.settings.send.gain_db.round() as i32 - GAIN_MIN_DB).max(0) as u32);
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
        let measuring = st.analyzer.is_some();
        self.c
            .btn_start
            .hwnd()
            .SetWindowText(if running { s.btn_stop } else { s.btn_start })?;
        self.c
            .btn_monitor
            .hwnd()
            .SetWindowText(if st.settings.monitor.enabled {
                s.btn_monitor_on
            } else {
                s.btn_monitor_off
            })?;
        self.c.btn_record.hwnd().SetWindowText(if recording {
            s.btn_record_stop
        } else {
            s.btn_record
        })?;
        self.c.btn_measure.hwnd().SetWindowText(if measuring {
            s.btn_measure_stop
        } else {
            s.btn_measure
        })?;
        self.c.btn_record.hwnd().EnableWindow(running && !measuring);
        self.c
            .btn_measure
            .hwnd()
            .EnableWindow(running && !recording);
        self.c.btn_start.hwnd().EnableWindow(!recording);
        for cmb in [&self.c.cmb_input, &self.c.cmb_monitor, &self.c.cmb_send] {
            cmb.hwnd().EnableWindow(!recording);
        }
        self.c.chk_record_dry.hwnd().EnableWindow(!recording);
        self.c.btn_browse.hwnd().EnableWindow(!recording);
        Ok(())
    }

    fn save_settings(&self) {
        let st = self.st.borrow();
        if let Err(e) = st.storage.save(&st.settings) {
            drop(st);
            self.show_error(&format!("{e:#}"));
        }
    }

    fn show_error(&self, text: &str) {
        let title = self.s().msg_error;
        let _ = self.c.wnd.hwnd().MessageBox(text, title, co::MB::ICONERROR);
    }

    /// パラメータが変わったときに、動作中の処理へ伝えて保存する。
    fn params_changed(&self) {
        let mut st = self.st.borrow_mut();
        st.settings.params = st.settings.params.sanitized();
        let p = st.settings.params;
        if let Some(sess) = st.session.as_mut() {
            sess.send(Command::Params(p));
        }
        drop(st);
        self.save_settings();
    }

    fn outputs_changed(&self) {
        let mut st = self.st.borrow_mut();
        let m = st.settings.monitor.clone();
        let snd = st.settings.send.clone();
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
        drop(st);
        self.save_settings();
    }

    fn selected_devices(&self) {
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
    }

    fn start(&self) -> w::AnyResult<()> {
        self.selected_devices();
        let config = {
            let st = self.st.borrow();
            SessionConfig {
                input: st.settings.input_device.clone(),
                monitor: st.settings.monitor_device.clone(),
                send: st.settings.send_device.clone(),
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
        if config.send.is_some() && config.send == config.monitor {
            self.show_error("Monitor and Send must be different devices.");
            return Ok(());
        }
        match Session::start(config) {
            Ok(sess) => {
                let mut st = self.st.borrow_mut();
                st.session = Some(sess);
                st.dropouts = 0;
                st.error = None;
                drop(st);
                self.outputs_changed();
            }
            Err(e) => self.show_error(&format!("{e:#}")),
        }
        self.save_settings();
        self.update_buttons()
    }

    fn stop(&self) -> w::AnyResult<()> {
        self.stop_recording()?;
        let mut st = self.st.borrow_mut();
        st.analyzer = None;
        if let Some(sess) = st.session.take() {
            sess.stop();
        }
        drop(st);
        self.update_buttons()
    }

    fn restart_if_running(&self) -> w::AnyResult<()> {
        let running = self.st.borrow().session.is_some();
        if running {
            self.stop()?;
            self.start()?;
        } else {
            self.selected_devices();
            self.save_settings();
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

    fn start_recording(&self) -> w::AnyResult<()> {
        let dir = self.record_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.show_error(&format!("{}: {e}", dir.display()));
            return Ok(());
        }
        let base = dir.join(format!("cpfvc-{}", local_timestamp()));
        let with = |suffix: &str| {
            let mut p = base.clone().into_os_string();
            p.push(suffix);
            PathBuf::from(p)
        };
        let dry = self.st.borrow().settings.record_dry;
        let (recorder, cmd) = Recorder::start(
            ShiftConfig::default(),
            RecordingPaths {
                wet: with(".wav"),
                dry: dry.then(|| with("_original.wav")),
                params: Some(with(".json")),
            },
        );
        let mut st = self.st.borrow_mut();
        if let Some(sess) = st.session.as_mut() {
            sess.send(cmd);
            st.recorder = Some((recorder, Instant::now()));
        }
        drop(st);
        self.update_buttons()
    }

    fn stop_recording(&self) -> w::AnyResult<()> {
        let mut st = self.st.borrow_mut();
        if let Some((recorder, _)) = st.recorder.take() {
            if let Some(sess) = st.session.as_mut() {
                sess.send(Command::StopRecording);
            }
            drop(st);
            if let Err(e) = recorder.join() {
                self.show_error(&format!("{e:#}"));
            }
            self.c.lbl_record_time.hwnd().SetWindowText("")?;
        } else {
            drop(st);
        }
        self.update_buttons()
    }

    fn toggle_measure(&self) -> w::AnyResult<()> {
        let measuring = self.st.borrow().analyzer.is_some();
        if measuring {
            let mut st = self.st.borrow_mut();
            st.analyzer = None;
            if let Some(sess) = st.session.as_mut() {
                sess.send(Command::Probe(None));
            }
        } else {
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
            let mut st = self.st.borrow_mut();
            if let Some(sess) = st.session.as_mut() {
                sess.send(Command::Probe(Some(tx)));
                st.analyzer = Some(ProbeAnalyzer::new(rx));
                st.measured_ms = None;
            }
        }
        self.update_buttons()
    }

    /// 50msごとの更新（レベル、遅延、状態の表示）。
    fn on_timer(&self) -> w::AnyResult<()> {
        let mut st = self.st.borrow_mut();
        st.tick += 1;
        let s = st.s;
        let Some(sess) = st.session.as_ref() else {
            drop(st);
            self.c.pb_in.set_position(0);
            self.c.pb_out.set_position(0);
            self.c.lbl_in_db.hwnd().SetWindowText("")?;
            self.c.lbl_out_db.hwnd().SetWindowText("")?;
            self.c.lbl_state.hwnd().SetWindowText(s.status_stopped)?;
            self.c.lbl_latency.hwnd().SetWindowText("")?;
            return self.poll_conversion();
        };
        if let Some(e) = sess.error() {
            st.error = Some(e.clone());
            drop(st);
            self.stop()?;
            self.show_error(&e);
            return Ok(());
        }
        let m = sess.meters().take();
        let info = sess.info().clone();
        // ピークは少しずつ下げて表示する（読みやすくするため）。
        st.in_peak = m.input_peak.max(st.in_peak * 0.85);
        st.out_peak = m.output_peak.max(st.out_peak * 0.85);
        st.dropouts = m.output_dropped;
        let (in_peak, out_peak, dropouts) = (st.in_peak, st.out_peak, st.dropouts);
        if st.tick.is_multiple_of(20) {
            let State {
                analyzer,
                session,
                measured_ms,
                ..
            } = &mut *st;
            if let Some(a) = analyzer.as_mut() {
                let new = a.poll();
                if let Some(sess) = session.as_ref() {
                    a.publish(&new, sess.meters());
                }
                if let Some(v) = a.median() {
                    *measured_ms = Some(
                        (v as usize + info.processing_latency_samples) as f32 * 1000.0
                            / SAMPLE_RATE as f32,
                    );
                }
            }
        }
        let measured = match (st.measured_ms, st.analyzer.is_some()) {
            (Some(v), _) => format!("{v:.0} ms"),
            (None, true) => s.latency_measuring.to_string(),
            (None, false) => s.latency_not_measured.to_string(),
        };
        let mut state = if st.analyzer.is_some() {
            s.status_measuring.to_string()
        } else if st.recorder.is_some() {
            s.status_recording.to_string()
        } else {
            s.status_running.to_string()
        };
        if dropouts > 0 {
            state += &format!("（{} {dropouts}）", s.status_dropouts);
        }
        let rec_time = st.recorder.as_ref().map(|(_, t)| t.elapsed().as_secs());
        drop(st);

        let bar = |pb: &gui::ProgressBar, v: f32| {
            // −60dBFS〜0dBFSを0〜600で表す。
            let db = to_dbfs(v).clamp(-60.0, 0.0);
            pb.set_position(((db + 60.0) * 10.0) as u32);
        };
        bar(&self.c.pb_in, in_peak);
        bar(&self.c.pb_out, out_peak);
        self.c
            .lbl_in_db
            .hwnd()
            .SetWindowText(&format!("{:.0} dB", to_dbfs(in_peak).max(-99.0)))?;
        self.c
            .lbl_out_db
            .hwnd()
            .SetWindowText(&format!("{:.0} dB", to_dbfs(out_peak).max(-99.0)))?;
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
        self.poll_conversion()
    }

    fn poll_conversion(&self) -> w::AnyResult<()> {
        let result = {
            let st = self.st.borrow();
            st.converting.as_ref().and_then(|rx| rx.try_recv().ok())
        };
        if let Some(r) = result {
            self.st.borrow_mut().converting = None;
            match r {
                Ok(path) => {
                    let text = format!("{}\n{}", self.s().msg_convert_done, path.display());
                    self.c
                        .wnd
                        .hwnd()
                        .MessageBox(&text, "CPFVC", co::MB::ICONINFORMATION)?;
                }
                Err(e) => self.show_error(&e),
            }
            self.set_status("")?;
        }
        Ok(())
    }

    fn set_status(&self, text: &str) -> w::AnyResult<()> {
        let st = self.st.borrow();
        let t = if !st.storage.writable && text.is_empty() {
            st.s.status_not_writable
        } else {
            text
        };
        self.c.status.parts().get(0).set_text(t)?;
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
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let r = (|| -> anyhow::Result<PathBuf> {
                let samples = wavfile::read_mono_48k(&input, channel)?;
                let out = cpfvc_dsp::convert(ShiftConfig::default(), &params, &samples);
                wavfile::write_mono_48k(&output, &out, wavfile::Format::F32)?;
                // 変換に使った設定も残す（あとで同じ変換をやり直せるように）。
                let json = output.with_extension("json");
                std::fs::write(&json, serde_json::to_string_pretty(&params)? + "\n")?;
                Ok(output)
            })();
            let _ = tx.send(r.map_err(|e| format!("{e:#}")));
        });
        self.st.borrow_mut().converting = Some(rx);
        let text = format!(
            "{} ...",
            self.s()
                .menu_convert
                .trim_end_matches("...")
                .replace("(&C)", "")
                .replace('&', "")
        );
        self.set_status(&text)
    }

    fn open_folder(&self, dir: &Path) -> w::AnyResult<()> {
        let _ = std::fs::create_dir_all(dir);
        self.c.wnd.hwnd().ShellExecute(
            "open",
            &dir.display().to_string(),
            None,
            None,
            co::SW::SHOWNORMAL,
        )?;
        Ok(())
    }

    /// プリセット名を尋ねる小さなダイアログ。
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
                *res.borrow_mut() = Some(txt2.text()?);
                dlg2.hwnd().EndDialog(0)?;
                Ok(())
            });
        }
        {
            let dlg2 = dlg.clone();
            cancel.on().bn_clicked(move || {
                dlg2.hwnd().EndDialog(0)?;
                Ok(())
            });
        }
        {
            let txt2 = txt.clone();
            dlg.on().wm_init_dialog(move |_| {
                txt2.focus()?;
                Ok(true)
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
        let name = match presets::validate_name(&name) {
            Ok(n) => n,
            Err(_) => {
                self.show_error(s.msg_preset_invalid);
                return Ok(());
            }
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
        if let Err(e) = presets::save(&dir, &name, &params) {
            self.show_error(&format!("{e:#}"));
            return Ok(());
        }
        self.st.borrow_mut().settings.preset = Some(name);
        self.save_settings();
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
        if let Err(e) = presets::delete(&dir, &name) {
            self.show_error(&format!("{e:#}"));
        }
        self.st.borrow_mut().settings.preset = None;
        self.save_settings();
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
        match presets::load(&dir, &name) {
            Ok(p) => {
                let mut st = self.st.borrow_mut();
                st.settings.params = p;
                st.settings.preset = Some(name);
                drop(st);
                self.show_settings()?;
                self.params_changed();
            }
            Err(e) => self.show_error(&format!("{e:#}")),
        }
        Ok(())
    }

    /// ピッチ・フォルマントの欄に入力された値を読む。
    fn read_shift_text(&self, formant: bool) -> w::AnyResult<()> {
        let (txt, trk) = if formant {
            (&self.c.txt_formant, &self.c.trk_formant)
        } else {
            (&self.c.txt_pitch, &self.c.trk_pitch)
        };
        let unit = self.st.borrow().settings.unit;
        let text = txt.text()?;
        let mut st = self.st.borrow_mut();
        let target = if formant {
            &mut st.settings.params.formant
        } else {
            &mut st.settings.params.pitch
        };
        if let Some(v) = units::parse(&text, unit) {
            target.semitones = v;
        }
        let v = target.semitones;
        drop(st);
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
        }
        self.save_settings();
        self.apply_texts()?;
        self.show_settings()?;
        self.set_status("")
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
        self.c.wnd.on().wm_timer(TIMER_ID, move || app.on_timer());

        let app = self.clone();
        self.c.wnd.on().wm_close(move || {
            let _ = app.stop();
            app.save_settings();
            app.c.wnd.hwnd().DestroyWindow()?;
            Ok(())
        });

        let app = self.clone();
        self.c.btn_start.on().bn_clicked(move || {
            let running = app.st.borrow().session.is_some();
            if running { app.stop() } else { app.start() }
        });

        for cmb in [&self.c.cmb_input, &self.c.cmb_monitor, &self.c.cmb_send] {
            let app = self.clone();
            cmb.on().cbn_sel_change(move || app.restart_if_running());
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
            let c = &app.c;
            let unit = app.st.borrow().settings.unit;
            if h == *c.trk_strength.hwnd() {
                let v = c.trk_strength.pos() as f32 / 100.0;
                app.st.borrow_mut().settings.params.denoise.strength = v;
                c.lbl_strength_val
                    .hwnd()
                    .SetWindowText(&format!("{:.0}%", v * 100.0))?;
                app.params_changed();
            } else if h == *c.trk_pitch.hwnd() {
                let v = units::slider_to_semitones(c.trk_pitch.pos(), unit);
                app.st.borrow_mut().settings.params.pitch.semitones = v;
                c.txt_pitch.set_text(&units::format(v, unit))?;
                app.params_changed();
            } else if h == *c.trk_formant.hwnd() {
                let v = units::slider_to_semitones(c.trk_formant.pos(), unit);
                app.st.borrow_mut().settings.params.formant.semitones = v;
                c.txt_formant.set_text(&units::format(v, unit))?;
                app.params_changed();
            } else if h == *c.trk_monitor.hwnd() {
                let db = (c.trk_monitor.pos() as i32 + GAIN_MIN_DB) as f32;
                app.st.borrow_mut().settings.monitor.gain_db = db;
                c.lbl_monitor_db
                    .hwnd()
                    .SetWindowText(&format!("{db:+.0} dB"))?;
                app.outputs_changed();
            } else if h == *c.trk_send.hwnd() {
                let db = (c.trk_send.pos() as i32 + GAIN_MIN_DB) as f32;
                app.st.borrow_mut().settings.send.gain_db = db;
                c.lbl_send_db
                    .hwnd()
                    .SetWindowText(&format!("{db:+.0} dB"))?;
                app.outputs_changed();
            }
            Ok(())
        });

        let app = self.clone();
        self.c
            .txt_pitch
            .on()
            .en_kill_focus(move || app.read_shift_text(false));
        let app = self.clone();
        self.c
            .txt_formant
            .on()
            .en_kill_focus(move || app.read_shift_text(true));

        let app = self.clone();
        self.c.cmb_unit.on().cbn_sel_change(move || {
            let i = app.c.cmb_unit.items().selected_index().unwrap_or(0) as usize;
            app.st.borrow_mut().settings.unit = Unit::ALL[i.min(Unit::ALL.len() - 1)];
            app.save_settings();
            app.show_settings()
        });

        let app = self.clone();
        self.c.chk_monitor.on().bn_clicked(move || {
            app.st.borrow_mut().settings.monitor.enabled = app.c.chk_monitor.is_checked();
            app.outputs_changed();
            app.update_buttons()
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
            app.update_buttons()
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
            if recording {
                app.stop_recording()
            } else {
                app.start_recording()
            }
        });
        let app = self.clone();
        self.c.chk_record_dry.on().bn_clicked(move || {
            app.st.borrow_mut().settings.record_dry = app.c.chk_record_dry.is_checked();
            app.save_settings();
            Ok(())
        });
        let app = self.clone();
        self.c.btn_browse.on().bn_clicked(move || {
            if let Some(dir) = app.folder_dialog()? {
                app.st.borrow_mut().settings.record_dir = Some(dir);
                app.save_settings();
                app.show_settings()?;
            }
            Ok(())
        });

        let app = self.clone();
        self.c
            .cmb_preset
            .on()
            .cbn_sel_change(move || app.load_preset());
        let app = self.clone();
        self.c
            .btn_preset_save
            .on()
            .bn_clicked(move || app.save_preset());
        let app = self.clone();
        self.c
            .btn_preset_delete
            .on()
            .bn_clicked(move || app.delete_preset());

        let app = self.clone();
        self.c
            .btn_measure
            .on()
            .bn_clicked(move || app.toggle_measure());

        // メニュー。
        let app = self.clone();
        self.c
            .wnd
            .on()
            .wm_command_acc_menu(IDM_CONVERT, move || app.convert_file());
        let app = self.clone();
        self.c
            .wnd
            .on()
            .wm_command_acc_menu(IDM_OPEN_RECORDINGS, move || {
                let dir = app.record_dir();
                app.open_folder(&dir)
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
            .wm_command_acc_menu(IDM_LOW_LATENCY, move || {
                {
                    let mut st = app.st.borrow_mut();
                    st.settings.low_latency = !st.settings.low_latency;
                }
                let settings = app.st.borrow().settings.clone();
                if let Some(m) = app.c.wnd.hwnd().GetMenu() {
                    let _ = m.CheckMenuItem(w::IdPos::Id(IDM_LOW_LATENCY), settings.low_latency);
                }
                app.restart_if_running()
            });
        for (id, lang) in [
            (IDM_LANG_AUTO, Language::Auto),
            (IDM_LANG_JA, Language::Ja),
            (IDM_LANG_EN, Language::En),
        ] {
            let app = self.clone();
            self.c
                .wnd
                .on()
                .wm_command_acc_menu(id, move || app.set_language(lang));
        }
        let app = self.clone();
        self.c.wnd.on().wm_command_acc_menu(IDM_ABOUT, move || {
            let s = app.s();
            let text = s.msg_about.replace("{version}", env!("CARGO_PKG_VERSION"));
            app.c.wnd.hwnd().MessageBox(
                &text,
                s.menu_about.replace("(&A)", "").replace('&', "").as_str(),
                co::MB::ICONINFORMATION,
            )?;
            Ok(())
        });
    }
}
