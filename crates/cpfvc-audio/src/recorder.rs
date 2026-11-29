//! 録音のスレッド。変換前の入力を受け取り、変換前と変換後のWAVを書く。
//!
//! 変換後の声は、受け取った変換前の入力を[`cpfvc_dsp::Engine`]で処理して作る。
//! これは[`cpfvc_dsp::convert`]と同じ手順なので、録音中にパラメータを変えなければ、
//! 変換後のWAVは「変換前のWAVをファイル変換した結果」とサンプル単位で一致する。
//! 処理の遅延は差し引き、変換前と変換後の時刻をそろえて保存する。
//!
//! 停止は、音声のスレッドからの[`RecItem::Stop`]か、[`Recorder::finish`]の停止の印で行う。
//! 後者は、入力のデバイスが止まって音声のスレッドが動かなくなっても、録音を確実に終えるため。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use cpfvc_dsp::{BLOCK_SIZE, Engine, SAMPLE_RATE, ShiftConfig};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::pipeline::{Command, RecItem};

/// 録音のキューに保てるブロック数（10秒分）。録音のスレッドが遅れても、この間は欠けない。
const QUEUE_BLOCKS: usize = 1000;
/// 停止の印を受けてから、キューに残ったブロックと[`RecItem::Stop`]を待つ時間。
const STOP_GRACE: Duration = Duration::from_millis(300);
/// WAVのヘッダーを更新する間隔。プロセスが途中で終わっても、直前までの録音が読めるようにする。
const FLUSH_INTERVAL: Duration = Duration::from_secs(2);

/// 保存の形式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SampleFormat {
    /// 32bit浮動小数点（既定。ファイル変換の結果とサンプル単位で一致する）。
    #[default]
    F32,
    /// 24bit整数。
    I24,
}

pub struct RecordingPaths {
    /// 変換後の声。
    pub wet: PathBuf,
    /// 変換前の声（Noneなら保存しない）。
    pub dry: Option<PathBuf>,
    /// 録音を始めたときのパラメータ（プリセットと同じ形式）。
    pub params: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
pub struct RecordingSummary {
    pub samples: u64,
}

pub struct Recorder {
    handle: JoinHandle<Result<RecordingSummary>>,
    stop: Arc<AtomicBool>,
}

impl Recorder {
    /// 録音のスレッドを起動し、音声のスレッドへ渡す指示を返す。指示は[`Command`]のキューに入れる。
    pub fn start(config: ShiftConfig, paths: RecordingPaths) -> (Self, Command) {
        Self::start_with_format(config, paths, SampleFormat::F32)
    }

    pub fn start_with_format(
        config: ShiftConfig,
        paths: RecordingPaths,
        format: SampleFormat,
    ) -> (Self, Command) {
        let (queue, items) = RingBuffer::<RecItem>::new(QUEUE_BLOCKS + 16);
        let (mut pool_tx, pool) = RingBuffer::<Box<[f32; BLOCK_SIZE]>>::new(QUEUE_BLOCKS);
        // 入れ物を先に確保しておく。音声のスレッドではメモリを確保しないため。
        while pool_tx.push(Box::new([0.0; BLOCK_SIZE])).is_ok() {}
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let handle = std::thread::Builder::new()
            .name("cpfvc-recorder".into())
            .spawn(move || run(config, paths, format, items, pool_tx, &stop2))
            .expect("spawn recorder thread");
        (
            Self { handle, stop },
            Command::StartRecording { queue, pool },
        )
    }

    /// 録音のスレッドが（エラー等で）すでに終わっているか。
    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }

    /// 停止の指示（[`Command::StopRecording`]）を送ったあとで呼び、書き終わるのを待つ。
    /// 音声のスレッドが止まっていて[`RecItem::Stop`]が届かなくても、短い時間で終わる。
    pub fn finish(self) -> Result<RecordingSummary> {
        self.stop.store(true, Ordering::Relaxed);
        self.handle
            .join()
            .map_err(|_| anyhow::anyhow!("recorder thread panicked"))?
    }

    /// [`Recorder::finish`]の別名（互換のため）。
    pub fn join(self) -> Result<RecordingSummary> {
        self.finish()
    }
}

enum Writer {
    F32(hound::WavWriter<std::io::BufWriter<std::fs::File>>),
    I24(hound::WavWriter<std::io::BufWriter<std::fs::File>>),
}

impl Writer {
    fn create(path: &PathBuf, format: SampleFormat) -> Result<Self> {
        let (bits, sample_format) = match format {
            SampleFormat::F32 => (32, hound::SampleFormat::Float),
            SampleFormat::I24 => (24, hound::SampleFormat::Int),
        };
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: bits,
            sample_format,
        };
        let w = hound::WavWriter::create(path, spec)
            .with_context(|| format!("creating {}", path.display()))?;
        Ok(match format {
            SampleFormat::F32 => Writer::F32(w),
            SampleFormat::I24 => Writer::I24(w),
        })
    }

    fn write(&mut self, s: f32) -> Result<()> {
        match self {
            Writer::F32(w) => w.write_sample(s)?,
            Writer::I24(w) => w.write_sample((s.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32)?,
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        match self {
            Writer::F32(w) | Writer::I24(w) => w.flush()?,
        }
        Ok(())
    }

    fn finalize(self) -> Result<()> {
        match self {
            Writer::F32(w) | Writer::I24(w) => w.finalize()?,
        }
        Ok(())
    }
}

/// 変換後の声を書く。最初の`latency`サンプルは処理の遅延の分なので捨てる。
fn write_wet(
    w: &mut Writer,
    samples: &[f32],
    skipped: &mut usize,
    wet_written: &mut u64,
    latency: usize,
) -> Result<()> {
    let skip = (latency - *skipped).min(samples.len());
    *skipped += skip;
    for &s in &samples[skip..] {
        w.write(s)?;
        *wet_written += 1;
    }
    Ok(())
}

fn run(
    config: ShiftConfig,
    paths: RecordingPaths,
    format: SampleFormat,
    mut items: Consumer<RecItem>,
    mut pool: Producer<Box<[f32; BLOCK_SIZE]>>,
    stop: &AtomicBool,
) -> Result<RecordingSummary> {
    let mut wet = Writer::create(&paths.wet, format)?;
    let mut dry = paths
        .dry
        .as_ref()
        .map(|p| Writer::create(p, format))
        .transpose()?;
    let mut engine: Option<Engine> = None;
    let mut latency = 0usize;
    let mut skipped = 0usize;
    let mut dry_written = 0u64;
    let mut wet_written = 0u64;
    let mut out = [0.0f32; BLOCK_SIZE];
    let mut last_flush = Instant::now();
    let mut stop_deadline: Option<Instant> = None;

    loop {
        let Ok(item) = items.pop() else {
            // 音声のスレッドがキューを手放した（処理が終わった）なら、残りはもう来ない。
            if items.is_abandoned() {
                break;
            }
            if stop.load(Ordering::Relaxed) {
                let deadline = *stop_deadline.get_or_insert_with(|| Instant::now() + STOP_GRACE);
                if Instant::now() >= deadline {
                    break;
                }
            }
            if last_flush.elapsed() >= FLUSH_INTERVAL {
                wet.flush()?;
                if let Some(d) = dry.as_mut() {
                    d.flush()?;
                }
                last_flush = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        match item {
            RecItem::Start(params) => {
                if let Some(path) = &paths.params {
                    std::fs::write(path, serde_json::to_string_pretty(&params)? + "\n")
                        .with_context(|| format!("writing {}", path.display()))?;
                }
                let e = Engine::new(config, &params);
                latency = e.latency();
                engine = Some(e);
            }
            RecItem::Params(p) => {
                if let Some(e) = engine.as_mut() {
                    e.set_params(&p);
                }
            }
            RecItem::Block(block) => {
                let Some(e) = engine.as_mut() else { continue };
                if let Some(d) = dry.as_mut() {
                    for &s in block.iter() {
                        d.write(s)?;
                    }
                }
                dry_written += BLOCK_SIZE as u64;
                e.process(&block[..], &mut out);
                write_wet(&mut wet, &out, &mut skipped, &mut wet_written, latency)?;
                // 入れ物を音声のスレッドへ返す。
                let _ = pool.push(block);
            }
            RecItem::Stop(returned_pool) => {
                drop(returned_pool);
                break;
            }
        }
    }

    // 処理の遅延の分だけ無音を入れて、変換後の声を最後まで出し切る。
    if let Some(e) = engine.as_mut() {
        let zeros = [0.0f32; BLOCK_SIZE];
        while wet_written < dry_written {
            e.process(&zeros, &mut out);
            let remaining = (dry_written - wet_written) as usize;
            let skip_left = latency - skipped;
            let take = (skip_left + remaining).min(BLOCK_SIZE);
            write_wet(
                &mut wet,
                &out[..take],
                &mut skipped,
                &mut wet_written,
                latency,
            )?;
        }
    }
    wet.finalize()?;
    if let Some(d) = dry {
        d.finalize()?;
    }
    Ok(RecordingSummary {
        samples: dry_written,
    })
}
