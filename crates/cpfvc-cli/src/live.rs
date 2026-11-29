//! Windowsでのリアルタイムの変換（`live`）と、対話形式の試験（`selftest`）。
//!
//! 表示した内容は、すべてログファイルにも書く。

use std::fs::File;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use cpfvc_audio::meters::to_dbfs;
use cpfvc_audio::pipeline::Command;
use cpfvc_audio::wasapi_io::{
    DeviceInfo, InputChannel, Session, SessionConfig, StreamInfo, list_devices,
};
use cpfvc_audio::{Recorder, RecordingPaths};
use cpfvc_dsp::{Params, SAMPLE_RATE, ShiftConfig};
use wasapi::Direction;

use super::{Channel, Options};

/// 画面とログファイルの両方に書く。
struct Log {
    file: Option<File>,
}

impl Log {
    fn none() -> Self {
        Self { file: None }
    }

    fn create(path: &Path) -> Result<Self> {
        let file = File::create(path).with_context(|| format!("creating {}", path.display()))?;
        Ok(Self { file: Some(file) })
    }

    fn line(&mut self, text: &str) {
        println!("{text}");
        if let Some(f) = self.file.as_mut() {
            let _ = writeln!(f, "{} {text}", clock());
            let _ = f.flush();
        }
    }
}

/// 現地時刻（HH:MM:SS）。
fn clock() -> String {
    let t = local_time();
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}

fn local_time() -> windows::Win32::Foundation::SYSTEMTIME {
    // SAFETY: 引数を取らず、構造体を返すだけの関数。
    unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }
}

fn timestamp() -> String {
    let t = local_time();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

/// このプロセスのCPU使用率を測る（論理プロセッサ全体に対する割合）。
struct CpuMeter {
    last_wall: Instant,
    last_cpu: u64,
    cores: f64,
}

impl CpuMeter {
    fn new() -> Self {
        Self {
            last_wall: Instant::now(),
            last_cpu: process_cpu_100ns(),
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()) as f64,
        }
    }

    fn percent(&mut self) -> f64 {
        let now = Instant::now();
        let cpu = process_cpu_100ns();
        let wall = now.duration_since(self.last_wall).as_secs_f64();
        let used = (cpu - self.last_cpu) as f64 / 1e7;
        self.last_wall = now;
        self.last_cpu = cpu;
        if wall <= 0.0 {
            0.0
        } else {
            100.0 * used / wall / self.cores
        }
    }
}

fn process_cpu_100ns() -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut c, mut e, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: 書き込み先はすべて有効な変数。
    if unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) }.is_err() {
        return 0;
    }
    let v = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    v(k) + v(u)
}

fn ms(samples: usize) -> f32 {
    samples as f32 * 1000.0 / SAMPLE_RATE as f32
}

fn describe_stream(label: &str, s: &StreamInfo) -> String {
    format!(
        "{label}: {} ({} ch, period {} frames = {:.1} ms, stream latency {:.1} ms, {})",
        s.name,
        s.channels,
        s.period_frames,
        s.period_frames as f32 * 1000.0 / s.sample_rate.max(1) as f32,
        s.stream_latency_ms,
        if s.low_latency {
            "low-latency shared mode"
        } else if s.autoconvert {
            "shared mode with format conversion"
        } else {
            "shared mode"
        }
    )
}

fn print_list(log: &mut Log, title: &str, list: &[DeviceInfo]) {
    log.line(&format!("{title}:"));
    for (i, d) in list.iter().enumerate() {
        let mark = if d.is_default { " (default)" } else { "" };
        log.line(&format!("  {i}: {}{mark}", d.name));
    }
}

pub fn devices() -> Result<()> {
    let mut log = Log::none();
    print_list(
        &mut log,
        "Input devices",
        &list_devices(Direction::Capture)?,
    );
    print_list(
        &mut log,
        "Output devices",
        &list_devices(Direction::Render)?,
    );
    Ok(())
}

fn pick(list: &[DeviceInfo], n: Option<usize>, what: &str) -> Result<Option<String>> {
    match n {
        None => Ok(None),
        Some(i) => list
            .get(i)
            .map(|d| Some(d.id.clone()))
            .with_context(|| format!("no {what} device number {i} (see `devices`)")),
    }
}

/// 1回の実行の設定。
struct RunSpec {
    config: SessionConfig,
    probe: bool,
    record: Option<PathBuf>,
    /// Noneなら、Enterが押されるまで動かす。
    duration: Option<Duration>,
}

/// 1回の実行の集計。
#[derive(Default)]
struct RunSummary {
    seconds: u32,
    output_dropped: u64,
    record_dropped: u64,
    process_ms_max: f32,
    cpu_max: f64,
    cpu_sum: f64,
    probe_device_ms: Option<f32>,
    probe_total_ms: Option<f32>,
    probe_count: u32,
    probe_failures: u32,
    estimated_ms: f32,
    error: Option<String>,
    /// 録音したときの、ファイルの名前の基部。
    recorded: Option<PathBuf>,
}

/// `wait_stop`は、最大で指定の時間だけ待ち、停止の指示（Enter）があればtrueを返す。
fn run_session(
    log: &mut Log,
    spec: RunSpec,
    wait_stop: &dyn Fn(Duration) -> bool,
) -> Result<RunSummary> {
    let shift = spec.config.shift;
    let mut session = Session::start(spec.config)?;
    let info = session.info().clone();
    log.line(&describe_stream("input", &info.input));
    if let Some(m) = &info.monitor {
        log.line(&describe_stream("monitor", m));
    }
    if let Some(s) = &info.send {
        log.line(&describe_stream("send", s));
    }
    log.line(&format!(
        "processing latency {:.1} ms, output buffer {:.1} ms, estimated round trip {:.1} ms",
        ms(info.processing_latency_samples),
        ms(info.output_buffer_samples),
        info.estimated_latency_ms()
    ));

    let mut recorder = None;
    if let Some(base) = &spec.record {
        let with = |suffix: &str| {
            let mut p = base.clone().into_os_string();
            p.push(suffix);
            PathBuf::from(p)
        };
        let (r, cmd) = Recorder::start(
            shift,
            RecordingPaths {
                wet: with("_wet.wav"),
                dry: Some(with("_dry.wav")),
                params: Some(with(".json")),
            },
        );
        session.send(cmd);
        recorder = Some(r);
        log.line(&format!(
            "recording to {}_wet.wav / _dry.wav / .json",
            base.display()
        ));
    }
    let mut analyzer = None;
    if spec.probe {
        let (tx, rx) = rtrb::RingBuffer::<f32>::new(SAMPLE_RATE as usize * 4);
        // 解析の側を先に作る（測定の信号をこのスレッドで作り、音声のスレッドで確保しないため）。
        analyzer = Some(cpfvc_audio::probe::ProbeAnalyzer::new(rx));
        session.send(Command::Probe(Some(tx)));
    }

    let mut cpu = CpuMeter::new();
    let mut sum = RunSummary {
        estimated_ms: info.estimated_latency_ms(),
        ..Default::default()
    };
    let started = Instant::now();
    loop {
        if wait_stop(Duration::from_secs(1)) {
            break;
        }
        if let Some(e) = session.error() {
            log.line(&format!("STOPPED WITH ERROR: {e}"));
            sum.error = Some(e);
            break;
        }
        if let Some(a) = analyzer.as_mut() {
            let new = a.poll();
            a.publish(&new, session.meters());
        }
        let m = session.meters().take();
        let c = cpu.percent();
        sum.seconds += 1;
        sum.output_dropped = m.output_dropped;
        sum.record_dropped = m.record_dropped;
        sum.process_ms_max = sum.process_ms_max.max(m.process_ms_max);
        sum.cpu_max = sum.cpu_max.max(c);
        sum.cpu_sum += c;
        let mut line = format!(
            "in {:6.1} dBFS | out {:6.1} dBFS | process max {:5.2} ms | cpu {:4.1}% | dropped out {} rec {}",
            to_dbfs(m.input_peak),
            to_dbfs(m.output_peak),
            m.process_ms_max,
            c,
            m.output_dropped,
            m.record_dropped
        );
        if spec.probe {
            if m.probe_count > 0 {
                let device_ms = ms(m.probe_latency_samples as usize);
                let total = device_ms + ms(info.processing_latency_samples);
                sum.probe_device_ms = Some(device_ms);
                sum.probe_total_ms = Some(total);
                line += &format!(
                    " | measured: devices {device_ms:.1} ms, total {total:.1} ms (n={}, failed {})",
                    m.probe_count, m.probe_failures
                );
            } else {
                line += &format!(" | measuring... (failed {})", m.probe_failures);
            }
            sum.probe_count = m.probe_count;
            sum.probe_failures = m.probe_failures;
        }
        log.line(&line);
        if spec.duration.is_some_and(|d| started.elapsed() >= d) {
            break;
        }
    }
    if let Some(r) = recorder {
        session.send(Command::StopRecording);
        let s = r.join()?;
        sum.recorded = spec.record.clone();
        log.line(&format!(
            "recorded {:.1} s",
            s.samples as f64 / SAMPLE_RATE as f64
        ));
    }
    session.stop();
    Ok(sum)
}

fn summary_line(name: &str, s: &RunSummary) -> String {
    let probe = match (s.probe_device_ms, s.probe_total_ms) {
        (Some(d), Some(t)) => format!(
            "measured devices {d:.1} ms, total {t:.1} ms (n={}, failed {})",
            s.probe_count, s.probe_failures
        ),
        _ if s.probe_count == 0 && s.probe_failures > 0 => {
            format!("measurement failed {} times", s.probe_failures)
        }
        _ => "not measured".into(),
    };
    format!(
        "[{name}] {} s, estimated {:.1} ms, {probe}, dropped out {} rec {}, process max {:.2} ms, cpu avg {:.1}% max {:.1}%{}",
        s.seconds,
        s.estimated_ms,
        s.output_dropped,
        s.record_dropped,
        s.process_ms_max,
        if s.seconds > 0 {
            s.cpu_sum / s.seconds as f64
        } else {
            0.0
        },
        s.cpu_max,
        s.error
            .as_ref()
            .map_or(String::new(), |e| format!(", ERROR: {e}"))
    )
}

pub fn run(o: &Options) -> Result<()> {
    let inputs = list_devices(Direction::Capture)?;
    let outputs = list_devices(Direction::Render)?;
    if o.live.send.is_some() && o.live.send == o.live.monitor {
        bail!("--send and --monitor must be different devices");
    }
    let config = SessionConfig {
        input: pick(&inputs, o.live.input, "input")?,
        monitor: pick(&outputs, o.live.monitor, "output")?,
        send: pick(&outputs, o.live.send, "output")?,
        channel: match o.channel {
            Channel::Left => InputChannel::Left,
            Channel::Right => InputChannel::Right,
            Channel::Mix => InputChannel::Mix,
        },
        shift: o.config,
        params: o.params,
        low_latency: o.live.low_latency,
        output_margin_ms: o.live.margin_ms.unwrap_or(5.0),
    };
    let mut log = match &o.live.log {
        Some(p) => Log::create(p)?,
        None => Log::none(),
    };
    log.line(&super::describe(o));
    let stop_rx = spawn_enter_listener();
    log.line("running; press Enter to stop");
    let s = run_session(
        &mut log,
        RunSpec {
            config,
            probe: o.live.probe,
            record: o.live.record.clone(),
            duration: None,
        },
        &|d| stop_rx.recv_timeout(d).is_ok(),
    )?;
    log.line(&summary_line("live", &s));
    Ok(())
}

/// Enterが押されるたびに通知するスレッド。
fn spawn_enter_listener() -> mpsc::Receiver<()> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            if line.is_err() || tx.send(()).is_err() {
                break;
            }
        }
    });
    rx
}

/// 入力を1行読む（Enterの監視とは別に、質問の答えを読む）。
fn ask(log: &mut Log, prompt: &str, answers: &mpsc::Receiver<String>) -> String {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let answer = answers.recv().unwrap_or_default().trim().to_string();
    if let Some(f) = log.file.as_mut() {
        let _ = writeln!(f, "{} {prompt}{answer}", clock());
    }
    answer
}

fn ask_index(
    log: &mut Log,
    prompt: &str,
    list: &[DeviceInfo],
    default: Option<usize>,
    answers: &mpsc::Receiver<String>,
) -> usize {
    let default = default
        .filter(|&i| i < list.len())
        .or_else(|| list.iter().position(|d| d.is_default))
        .unwrap_or(0);
    loop {
        let a = ask(log, &format!("{prompt} [{default}]: "), answers);
        if a.is_empty() {
            return default;
        }
        match a.parse::<usize>() {
            Ok(i) if i < list.len() => return i,
            _ => println!(
                "  0〜{}の番号を入力してください",
                list.len().saturating_sub(1)
            ),
        }
    }
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 前回選んだデバイスの番号（exeと同じフォルダに保存する）。
fn load_last_choice(path: &Path) -> (Option<usize>, Option<usize>) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (None, None);
    };
    let mut it = text.split_whitespace().map(|v| v.parse::<usize>().ok());
    (it.next().flatten(), it.next().flatten())
}

pub fn selftest() -> Result<()> {
    let r = selftest_inner();
    if let Err(e) = &r {
        // ダブルクリックで起動したときに、エラーを読む前にウィンドウが閉じないようにする。
        println!("エラー: {e:#}");
        print!("Enterで終了します: ");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
    }
    r
}

fn selftest_inner() -> Result<()> {
    let dir = exe_dir();
    let log_path = dir.join(format!("cpfvc-test-{}.log", timestamp()));
    let mut log = Log::create(&log_path).or_else(|_| {
        // exeのフォルダに書けない場合は、作業フォルダに書く。
        Log::create(Path::new(&format!("cpfvc-test-{}.log", timestamp())))
    })?;
    log.line(&format!("CPFVC selftest {}", env!("CARGO_PKG_VERSION")));
    if let Ok(out) = std::process::Command::new("cmd")
        .args(["/c", "ver"])
        .output()
    {
        log.line(String::from_utf8_lossy(&out.stdout).trim());
    }
    log.line(&format!("log file: {}", log_path.display()));

    // 標準入力は1つのスレッドで読み、質問の答えとEnterの両方に使う。
    let (line_tx, lines) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(l) = line else { break };
            if line_tx.send(l).is_err() {
                break;
            }
        }
    });

    let inputs = list_devices(Direction::Capture)?;
    let outputs = list_devices(Direction::Render)?;
    print_list(&mut log, "Input devices", &inputs);
    print_list(&mut log, "Output devices", &outputs);
    let choice_path = dir.join("cpfvc-test-devices.txt");
    let (last_in, last_out) = load_last_choice(&choice_path);
    let input = ask_index(&mut log, "マイクの番号", &inputs, last_in, &lines);
    let monitor = ask_index(&mut log, "ヘッドホンの番号", &outputs, last_out, &lines);
    let _ = std::fs::write(&choice_path, format!("{input} {monitor}\n"));
    log.line(&format!(
        "input {input}: {}, monitor {monitor}: {}",
        inputs[input].name, outputs[monitor].name
    ));

    let mut params = Params::default();
    params.pitch.semitones = cpfvc_dsp::params::ratio_to_semitones(1.78);
    params.formant.semitones = cpfvc_dsp::params::ratio_to_semitones(1.20);
    let base = |low_latency: bool| SessionConfig {
        input: Some(inputs[input].id.clone()),
        monitor: Some(outputs[monitor].id.clone()),
        send: None,
        channel: InputChannel::Left,
        shift: ShiftConfig::default(),
        params,
        low_latency,
        output_margin_ms: 5.0,
    };

    let mut results: Vec<(String, RunSummary)> = Vec::new();
    let mut run_step =
        |log: &mut Log, name: &str, spec: RunSpec, lines: &mpsc::Receiver<String>| {
            log.line(&format!("===== {name} ====="));
            // 実行中にEnterが押されたら止める。前に押された分は捨てる。
            while lines.try_recv().is_ok() {}
            match run_session(log, spec, &|d| lines.recv_timeout(d).is_ok()) {
                Ok(s) => {
                    log.line(&summary_line(name, &s));
                    results.push((name.to_string(), s));
                }
                Err(e) => log.line(&format!("[{name}] FAILED TO START: {e:#}")),
            }
        };

    log.line("");
    log.line("手順1: 遅延の測定（通常の共有モード、20秒）");
    log.line("ヘッドホンをマイクに近づけてください。2秒ごとに「ピュイッ」という音が出ます（音量に注意）。");
    ask(&mut log, "準備ができたらEnter: ", &lines);
    run_step(
        &mut log,
        "probe shared",
        RunSpec {
            config: base(false),
            probe: true,
            // 測定に失敗したときに原因を調べられるよう、マイクの入力を録音しておく。
            record: Some(dir.join(format!("cpfvc-test-{}_probe1", timestamp()))),
            duration: Some(Duration::from_secs(20)),
        },
        &lines,
    );

    log.line("");
    log.line("手順2: 遅延の測定（低遅延の共有モード、20秒）");
    ask(&mut log, "準備ができたらEnter: ", &lines);
    run_step(
        &mut log,
        "probe low-latency",
        RunSpec {
            config: base(true),
            probe: true,
            record: Some(dir.join(format!("cpfvc-test-{}_probe2", timestamp()))),
            duration: Some(Duration::from_secs(20)),
        },
        &lines,
    );

    log.line("");
    log.line("手順3: 変換しながらモニター（ピッチ178%、フォルマント120%）");
    let rec = ask(&mut log, "録音もしますか？ (y/N): ", &lines);
    let record = if rec.eq_ignore_ascii_case("y") {
        Some(dir.join(format!("cpfvc-test-{}", timestamp())))
    } else {
        None
    };
    let low = ask(&mut log, "低遅延の共有モードを使いますか？ (y/N): ", &lines);
    log.line("話してみてください。終えるときはEnterを押してください。");
    run_step(
        &mut log,
        "monitor",
        RunSpec {
            config: base(low.eq_ignore_ascii_case("y")),
            probe: false,
            record,
            duration: None,
        },
        &lines,
    );

    for (_, s) in &results {
        if let Some(base) = &s.recorded {
            log.line("");
            log.line("録音の確認: 変換前の録音をファイル変換し、変換後の録音と比べます");
            match super::verify(base) {
                Ok(msg) => log.line(&msg),
                Err(e) => log.line(&format!("録音の確認に失敗しました: {e:#}")),
            }
        }
    }

    log.line("");
    log.line("===== 集計 =====");
    for (name, s) in &results {
        log.line(&summary_line(name, s));
    }
    log.line(&format!("ログは {} に保存しました。", log_path.display()));
    ask(&mut log, "Enterで終了します: ", &lines);
    Ok(())
}
