//! 録音のスレッド。変換前の入力を受け取り、変換前と変換後のWAVを書く。
//!
//! 変換後の声は、受け取った変換前の入力を[`cpfvc_dsp::Engine`]で処理して作る。
//! これは[`cpfvc_dsp::convert`]と同じ手順なので、録音中にパラメータを変えなければ、
//! 変換後のWAVは「変換前のWAVをファイル変換した結果」とサンプル単位で一致する。
//! 処理の遅延は差し引き、変換前と変換後の時刻をそろえて保存する。

use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result};
use cpfvc_dsp::{BLOCK_SIZE, Engine, SAMPLE_RATE, ShiftConfig};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::pipeline::{Command, RecItem};

/// 録音のキューに保てるブロック数（10秒分）。録音のスレッドが遅れても、この間は欠けない。
const QUEUE_BLOCKS: usize = 1000;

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
}

impl Recorder {
    /// 録音のスレッドを起動し、音声のスレッドへ渡す指示を返す。指示は[`Command`]のキューに入れる。
    pub fn start(config: ShiftConfig, paths: RecordingPaths) -> (Self, Command) {
        let (queue, items) = RingBuffer::<RecItem>::new(QUEUE_BLOCKS + 16);
        let (mut pool_tx, pool) = RingBuffer::<Box<[f32; BLOCK_SIZE]>>::new(QUEUE_BLOCKS);
        // 入れ物を先に確保しておく。音声のスレッドではメモリを確保しないため。
        while pool_tx.push(Box::new([0.0; BLOCK_SIZE])).is_ok() {}
        let handle = std::thread::Builder::new()
            .name("cpfvc-recorder".into())
            .spawn(move || run(config, paths, items, pool_tx))
            .expect("spawn recorder thread");
        (Self { handle }, Command::StartRecording { queue, pool })
    }

    /// 停止の指示（[`Command::StopRecording`]）を送ったあとで呼び、書き終わるのを待つ。
    pub fn join(self) -> Result<RecordingSummary> {
        self.handle
            .join()
            .map_err(|_| anyhow::anyhow!("recorder thread panicked"))?
    }
}

fn wav_writer(path: &PathBuf) -> Result<Writer> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    hound::WavWriter::create(path, spec).with_context(|| format!("creating {}", path.display()))
}

type Writer = hound::WavWriter<std::io::BufWriter<std::fs::File>>;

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
        w.write_sample(s)?;
        *wet_written += 1;
    }
    Ok(())
}

fn run(
    config: ShiftConfig,
    paths: RecordingPaths,
    mut items: Consumer<RecItem>,
    mut pool: Producer<Box<[f32; BLOCK_SIZE]>>,
) -> Result<RecordingSummary> {
    let mut wet = wav_writer(&paths.wet)?;
    let mut dry = paths.dry.as_ref().map(wav_writer).transpose()?;
    let mut engine: Option<Engine> = None;
    let mut latency = 0usize;
    let mut skipped = 0usize;
    let mut dry_written = 0u64;
    let mut wet_written = 0u64;
    let mut out = [0.0f32; BLOCK_SIZE];

    loop {
        let Ok(item) = items.pop() else {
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
                        d.write_sample(s)?;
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
