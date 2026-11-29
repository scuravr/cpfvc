//! WASAPI（共有モード）でデバイスを開き、[`Pipeline`]と[`DriftCompensator`]につなぐ。Windows専用。
//!
//! - 入力のスレッド: マイクから読み、48kHz・モノラルにして[`Pipeline::push_input`]へ渡す
//! - 出力のスレッド（モニター用と送出用）: リングバッファから[`DriftCompensator`]で読み、デバイスへ書く
//!
//! 形式は、デバイスの共有の形式（ミックスフォーマット）が48kHzのfloatならそのまま使い、
//! IAudioClient3で短い周期（低遅延の共有モード）を試す。それ以外はWASAPIの自動の変換
//! （AUTOCONVERTPCM）で48kHzのfloatにする。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow, bail};
use cpfvc_dsp::{Params, SAMPLE_RATE, ShiftConfig};
use rtrb::{Producer, RingBuffer};
use wasapi::{
    AudioClient, Device, DeviceEnumerator, Direction, SampleType, StreamMode, TimingMode,
    WaveFormat,
};

use crate::drift::DriftCompensator;
use crate::meters::Meters;
use crate::pipeline::{Command, Pipeline};

/// 出力のデバイスのバッファに保つ周期の数。バッファの全長まで書くと、その分だけ遅延が増える。
const OUTPUT_PERIODS: usize = 2;
/// イベントがこの回数続けて来なければ（200ms×15＝3秒）、デバイスが止まったとみなす。
const MAX_TIMEOUTS: u32 = 15;

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// 入力が複数のチャンネルを持つときに使うチャンネル。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputChannel {
    Left,
    Right,
    Mix,
}

#[derive(Clone, Debug)]
pub struct SessionConfig {
    /// Noneなら既定のデバイス。
    pub input: Option<String>,
    pub monitor: Option<String>,
    /// 送出用の出力先。Noneなら使わない。
    pub send: Option<String>,
    pub channel: InputChannel,
    pub shift: ShiftConfig,
    pub params: Params,
    /// IAudioClient3による低遅延の共有モードを試す。
    pub low_latency: bool,
    /// 出力のリングバッファに保つ余裕（ミリ秒）。小さいほど遅延が短く、途切れやすい。
    pub output_margin_ms: f32,
}

/// 開いたデバイスの情報（画面の表示と遅延の計算用）。
#[derive(Clone, Debug, Default)]
pub struct StreamInfo {
    pub name: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub period_frames: u32,
    pub stream_latency_ms: f32,
    pub low_latency: bool,
    pub autoconvert: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SessionInfo {
    pub input: StreamInfo,
    pub monitor: Option<StreamInfo>,
    pub send: Option<StreamInfo>,
    pub processing_latency_samples: usize,
    /// 出力のリングバッファに保つサンプル数。
    pub output_buffer_samples: usize,
}

impl SessionInfo {
    /// 計算上の往復の遅延（ミリ秒）。デバイスが報告する遅延、処理の遅延、出力のリングバッファの分の和。
    pub fn estimated_latency_ms(&self) -> f32 {
        let ms = |samples: usize| samples as f32 * 1000.0 / SAMPLE_RATE as f32;
        // 出力のデバイスのバッファには、最大で2周期分を保つ（render_loop）。
        let out = self.monitor.as_ref().map_or(0.0, |m| {
            m.stream_latency_ms
                + OUTPUT_PERIODS as f32 * m.period_frames as f32 * 1000.0
                    / m.sample_rate.max(1) as f32
        });
        self.input.stream_latency_ms
            + self.input.period_frames as f32 * 1000.0 / self.input.sample_rate.max(1) as f32
            + ms(self.processing_latency_samples)
            + ms(self.output_buffer_samples)
            + out
    }
}

pub fn list_devices(direction: Direction) -> Result<Vec<DeviceInfo>> {
    let _ = wasapi::initialize_mta();
    let enumerator = DeviceEnumerator::new()?;
    let default_id = enumerator
        .get_default_device(direction)
        .and_then(|d| d.get_id())
        .ok();
    let collection = enumerator.get_device_collection(direction)?;
    let mut out = Vec::new();
    for device in &collection {
        let device = device?;
        let id = device.get_id()?;
        out.push(DeviceInfo {
            is_default: default_id.as_deref() == Some(id.as_str()),
            name: device.get_friendlyname().unwrap_or_else(|_| id.clone()),
            id,
        });
    }
    Ok(out)
}

fn find_device(direction: Direction, id: Option<&str>) -> Result<Device> {
    let enumerator = DeviceEnumerator::new()?;
    let Some(id) = id else {
        return Ok(enumerator.get_default_device(direction)?);
    };
    let collection = enumerator.get_device_collection(direction)?;
    for device in &collection {
        let device = device?;
        if device.get_id()? == id {
            return Ok(device);
        }
    }
    bail!("device not found: {id}")
}

/// 音声のスレッドを、MMCSSの「Pro Audio」として登録する（途切れにくくするため）。
fn boost_thread_priority() {
    use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
    use windows::core::w;
    let mut index = 0u32;
    // SAFETY: 引数は静的な文字列と、書き込み先の変数。
    let _ = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index) };
}

/// 共有モードのクライアントを初期化する。戻り値は、使った形式と情報。
fn open_shared(
    device: &Device,
    direction: Direction,
    low_latency: bool,
) -> Result<(AudioClient, WaveFormat, StreamInfo)> {
    let name = device.get_friendlyname().unwrap_or_default();
    let mut client = device.get_iaudioclient()?;
    let mix = client.get_mixformat()?;
    let mix_is_48k_float = mix.get_samplespersec() == SAMPLE_RATE
        && matches!(mix.get_subformat(), Ok(SampleType::Float))
        && mix.get_bitspersample() == 32;

    if low_latency && mix_is_48k_float {
        if let Ok(periods) = client.get_shared_mode_engine_period(&mix) {
            if periods.min < periods.default
                && client
                    .initialize_shared_audio_stream(&mix, TimingMode::Events, periods.min)
                    .is_ok()
            {
                let info = StreamInfo {
                    name,
                    sample_rate: SAMPLE_RATE,
                    channels: mix.get_nchannels(),
                    period_frames: periods.min,
                    stream_latency_ms: client.get_stream_latency().unwrap_or(0) as f32 / 10_000.0,
                    low_latency: true,
                    autoconvert: false,
                };
                return Ok((client, mix, info));
            }
            // 失敗したクライアントは使えないので作り直す。
            client = device.get_iaudioclient()?;
        }
    }

    let channels = mix.get_nchannels().max(1) as usize;
    let format = WaveFormat::new(
        32,
        32,
        SampleType::Float,
        SAMPLE_RATE as usize,
        channels,
        None,
    );
    let (default_period, _) = client.get_device_period()?;
    client
        .initialize_client(
            &format,
            direction,
            StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns: default_period,
            },
            None,
        )
        .with_context(|| format!("initializing {name}"))?;
    let period_frames = (default_period as f64 * SAMPLE_RATE as f64 / 10_000_000.0).round() as u32;
    let info = StreamInfo {
        name,
        sample_rate: SAMPLE_RATE,
        channels: channels as u16,
        period_frames,
        stream_latency_ms: client.get_stream_latency().unwrap_or(0) as f32 / 10_000.0,
        low_latency: false,
        autoconvert: !mix_is_48k_float,
    };
    Ok((client, format, info))
}

pub struct Session {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    commands: Producer<Command>,
    meters: Arc<Meters>,
    error: Arc<Mutex<Option<String>>>,
    info: SessionInfo,
}

impl Session {
    pub fn start(config: SessionConfig) -> Result<Session> {
        let _ = wasapi::initialize_mta();
        let stop = Arc::new(AtomicBool::new(false));
        let meters = Arc::new(Meters::default());
        let error = Arc::new(Mutex::new(None));
        let (commands, command_rx) = RingBuffer::<Command>::new(256);

        // デバイスはここで一度開いて情報を得て、各スレッドで開き直す（COMの物は別のスレッドへ渡さない）。
        let input_info = {
            let device = find_device(Direction::Capture, config.input.as_deref())?;
            open_shared(&device, Direction::Capture, config.low_latency)?.2
        };
        let mut monitor_info = None;
        let mut send_info = None;
        let mut output_target = 0;
        let mut rings = Vec::new();
        for (role, id) in [
            ("monitor", config.monitor.clone()),
            ("send", config.send.clone()),
        ] {
            if role == "send" && id.is_none() {
                continue;
            }
            let device = find_device(Direction::Render, id.as_deref())?;
            let info = open_shared(&device, Direction::Render, config.low_latency)?.2;
            let margin = (config.output_margin_ms.max(0.0) * SAMPLE_RATE as f32 / 1000.0) as usize;
            // 入力は480サンプルずつ届くので、出力の1周期分と480サンプルの大きいほうに余裕を足す。
            let target = (info.period_frames as usize).max(480) + margin;
            output_target = output_target.max(target);
            let (tx, rx) = RingBuffer::<f32>::new(SAMPLE_RATE as usize);
            rings.push((role, id, tx, rx, target));
            if role == "monitor" {
                monitor_info = Some(info);
            } else {
                send_info = Some(info);
            }
        }

        let mut threads = Vec::new();
        let mut monitor_tx = None;
        let mut send_tx = None;
        for (role, id, tx, rx, target) in rings {
            if role == "monitor" {
                monitor_tx = Some(tx);
            } else {
                send_tx = Some(tx);
            }
            let thread_stop = stop.clone();
            let error = error.clone();
            let low_latency = config.low_latency;
            let spawned = std::thread::Builder::new()
                .name(format!("cpfvc-{role}"))
                .spawn(move || {
                    if let Err(e) = render_loop(id, low_latency, rx, target, &thread_stop) {
                        *error.lock().unwrap() = Some(format!("{role}: {e:#}"));
                        thread_stop.store(true, Ordering::Relaxed);
                    }
                });
            match spawned {
                Ok(t) => threads.push(t),
                Err(e) => {
                    // 先に起動したスレッドを止めてから戻る。
                    stop.store(true, Ordering::Relaxed);
                    threads.into_iter().for_each(|t| drop(t.join()));
                    return Err(e.into());
                }
            }
        }

        let pipeline = Pipeline::new(
            config.shift,
            config.params,
            command_rx,
            meters.clone(),
            monitor_tx,
            send_tx,
        );
        let processing_latency_samples = pipeline.processing_latency();
        {
            let thread_stop = stop.clone();
            let error = error.clone();
            let id = config.input.clone();
            let channel = config.channel;
            let low_latency = config.low_latency;
            let spawned = std::thread::Builder::new()
                .name("cpfvc-input".into())
                .spawn(move || {
                    if let Err(e) = capture_loop(id, low_latency, channel, pipeline, &thread_stop) {
                        *error.lock().unwrap() = Some(format!("input: {e:#}"));
                        thread_stop.store(true, Ordering::Relaxed);
                    }
                });
            match spawned {
                Ok(t) => threads.push(t),
                Err(e) => {
                    stop.store(true, Ordering::Relaxed);
                    threads.into_iter().for_each(|t| drop(t.join()));
                    return Err(e.into());
                }
            }
        }

        Ok(Session {
            stop,
            threads,
            commands,
            meters,
            error,
            info: SessionInfo {
                input: input_info,
                monitor: monitor_info,
                send: send_info,
                processing_latency_samples,
                output_buffer_samples: output_target,
            },
        })
    }

    pub fn info(&self) -> &SessionInfo {
        &self.info
    }

    pub fn meters(&self) -> &Arc<Meters> {
        &self.meters
    }

    /// 音声のスレッドへ指示を送る。キューが満杯ならfalse。
    pub fn send(&mut self, command: Command) -> bool {
        self.commands.push(command).is_ok()
    }

    /// いずれかのスレッドが止まった理由（デバイスが外れた等）。
    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    pub fn is_running(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn capture_loop(
    id: Option<String>,
    low_latency: bool,
    channel: InputChannel,
    mut pipeline: Pipeline,
    stop: &AtomicBool,
) -> Result<()> {
    let _ = wasapi::initialize_mta();
    boost_thread_priority();
    let device = find_device(Direction::Capture, id.as_deref())?;
    let (client, format, _) = open_shared(&device, Direction::Capture, low_latency)?;
    let channels = format.get_nchannels().max(1) as usize;
    let block_align = format.get_blockalign() as usize;
    let event = client.set_get_eventhandle()?;
    let capture = client.get_audiocaptureclient()?;
    // 1回に届く量の上限より十分大きく確保しておく（ループの中では確保しない）。
    let max_frames = (client.get_buffer_size()? as usize).max(4800) * 2;
    let mut bytes = vec![0u8; max_frames * block_align];
    let mut mono = vec![0.0f32; max_frames];
    client.start_stream()?;

    let mut timeouts = 0u32;
    while !stop.load(Ordering::Relaxed) {
        if event.wait_for_event(200).is_err() {
            // イベントが来なくても、デバイスが外れていればここでエラーになる。
            timeouts += 1;
            if timeouts >= MAX_TIMEOUTS {
                return Err(anyhow!("the input device stopped sending audio"));
            }
        } else {
            timeouts = 0;
        }
        while let Some(frames) = capture.get_next_packet_size()? {
            if frames == 0 {
                break;
            }
            let frames = frames as usize;
            if frames > max_frames {
                return Err(anyhow!("capture packet too large: {frames} frames"));
            }
            let (got, info) = capture.read_from_device(&mut bytes[..frames * block_align])?;
            let got = got as usize;
            if info.flags.silent {
                mono[..got].fill(0.0);
            } else {
                for (f, m) in bytes[..got * block_align]
                    .chunks_exact(block_align)
                    .zip(mono.iter_mut())
                {
                    let sample = |c: usize| {
                        let o = c * 4;
                        f32::from_le_bytes([f[o], f[o + 1], f[o + 2], f[o + 3]])
                    };
                    *m = match (channel, channels) {
                        (_, 1) | (InputChannel::Left, _) => sample(0),
                        (InputChannel::Right, _) => sample(1),
                        (InputChannel::Mix, n) => (0..n).map(sample).sum::<f32>() / n as f32,
                    };
                }
            }
            pipeline.push_input(&mono[..got]);
        }
    }
    client.stop_stream()?;
    Ok(())
}

fn render_loop(
    id: Option<String>,
    low_latency: bool,
    mut ring: rtrb::Consumer<f32>,
    target: usize,
    stop: &AtomicBool,
) -> Result<()> {
    let _ = wasapi::initialize_mta();
    boost_thread_priority();
    let device = find_device(Direction::Render, id.as_deref())?;
    let (client, format, info) = open_shared(&device, Direction::Render, low_latency)?;
    let channels = format.get_nchannels().max(1) as usize;
    let block_align = format.get_blockalign() as usize;
    let event = client.set_get_eventhandle()?;
    let render = client.get_audiorenderclient()?;
    let buffer_frames = client.get_buffer_size()? as usize;
    let mut drift = DriftCompensator::new(target);
    let mut mono = vec![0.0f32; buffer_frames];
    let mut bytes = vec![0u8; buffer_frames * block_align];

    // デバイスのバッファには最大で2周期分だけを保つ。全長まで書くと、その分だけ遅延が増える。
    let period = (info.period_frames as usize).clamp(1, buffer_frames);
    let keep = (period * OUTPUT_PERIODS).min(buffer_frames);
    // 最初は1周期分の無音を書いてから始める。
    render.write_to_device(&bytes[..period * block_align], None)?;
    client.start_stream()?;
    let mut timeouts = 0u32;
    while !stop.load(Ordering::Relaxed) {
        if event.wait_for_event(200).is_err() {
            timeouts += 1;
            if timeouts >= MAX_TIMEOUTS {
                return Err(anyhow!("the output device stopped requesting audio"));
            }
        } else {
            timeouts = 0;
        }
        let padding = client.get_current_padding()? as usize;
        let frames = keep.saturating_sub(padding);
        if frames == 0 {
            continue;
        }
        drift.fill(&mut ring, &mut mono[..frames]);
        for (f, &m) in bytes[..frames * block_align]
            .chunks_exact_mut(block_align)
            .zip(&mono[..frames])
        {
            let b = m.to_le_bytes();
            for c in 0..channels {
                f[c * 4..c * 4 + 4].copy_from_slice(&b);
            }
        }
        render.write_to_device(&bytes[..frames * block_align], None)?;
    }
    client.stop_stream()?;
    Ok(())
}
