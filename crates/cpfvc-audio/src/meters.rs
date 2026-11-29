//! 音声のスレッドと画面のスレッドの間で共有する、レベルと状態の値。ロックを使わない。

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// 0以上のf32を、大小関係を保ったままu32のビットとして扱う。
fn max_f32(cell: &AtomicU32, v: f32) {
    cell.fetch_max(v.max(0.0).to_bits(), Ordering::Relaxed);
}

fn take_f32(cell: &AtomicU32) -> f32 {
    f32::from_bits(cell.swap(0, Ordering::Relaxed))
}

#[derive(Default)]
pub struct Meters {
    input_peak: AtomicU32,
    output_peak: AtomicU32,
    /// 1ブロックの処理にかかった時間の最大（マイクロ秒）。
    process_us_max: AtomicU32,
    pub blocks: AtomicU64,
    /// 出力のリングバッファがあふれて捨てたサンプル数。
    pub output_dropped: AtomicU64,
    /// 録音のリングバッファがあふれて捨てたブロック数。0でなければ録音は欠けている。
    pub record_dropped: AtomicU64,
    /// 遅延の測定の結果（入力のサンプル数）。0は未測定。
    pub probe_latency: AtomicU32,
    pub probe_count: AtomicU32,
    pub probe_failures: AtomicU32,
}

/// 画面に表示するために読み出した値。ピークは前回の読み出しからの最大。
#[derive(Clone, Copy, Debug, Default)]
pub struct MeterSnapshot {
    pub input_peak: f32,
    pub output_peak: f32,
    pub process_ms_max: f32,
    pub blocks: u64,
    pub output_dropped: u64,
    pub record_dropped: u64,
    pub probe_latency_samples: u32,
    pub probe_count: u32,
    pub probe_failures: u32,
}

impl Meters {
    pub(crate) fn input(&self, block: &[f32]) {
        max_f32(&self.input_peak, peak(block));
    }

    pub(crate) fn output(&self, block: &[f32]) {
        max_f32(&self.output_peak, peak(block));
    }

    pub(crate) fn process_time(&self, us: u32) {
        self.process_us_max.fetch_max(us, Ordering::Relaxed);
    }

    /// 遅延の測定の結果を消す（測定をやり直すとき）。
    pub fn reset_probe(&self) {
        self.probe_latency.store(0, Ordering::Relaxed);
        self.probe_count.store(0, Ordering::Relaxed);
        self.probe_failures.store(0, Ordering::Relaxed);
    }

    pub fn take(&self) -> MeterSnapshot {
        MeterSnapshot {
            input_peak: take_f32(&self.input_peak),
            output_peak: take_f32(&self.output_peak),
            process_ms_max: self.process_us_max.swap(0, Ordering::Relaxed) as f32 / 1000.0,
            blocks: self.blocks.load(Ordering::Relaxed),
            output_dropped: self.output_dropped.load(Ordering::Relaxed),
            record_dropped: self.record_dropped.load(Ordering::Relaxed),
            probe_latency_samples: self.probe_latency.load(Ordering::Relaxed),
            probe_count: self.probe_count.load(Ordering::Relaxed),
            probe_failures: self.probe_failures.load(Ordering::Relaxed),
        }
    }
}

fn peak(block: &[f32]) -> f32 {
    block.iter().fold(0.0f32, |m, &v| m.max(v.abs()))
}

/// 振幅をdBFSに換算する（画面の表示用）。
pub fn to_dbfs(amplitude: f32) -> f32 {
    if amplitude <= 1e-6 {
        -120.0
    } else {
        20.0 * amplitude.log10()
    }
}
