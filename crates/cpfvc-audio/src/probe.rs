//! 出力にクリック音を出し、入力でそれを検出するまでの時間を測る（遅延の実測）。
//!
//! 利用者がヘッドホンをマイクに近づけるか、ループバックのケーブルで出力を入力に戻して使う。
//! 測るのは「処理の後の出力 → デバイス → 空気またはケーブル → デバイス → 処理の前の入力」の往復で、
//! 信号処理の遅延は含まない。処理を通した全体の遅延は、これに[`cpfvc_dsp::Processor::latency`]を足した値になる。

use crate::meters::Meters;
use std::sync::atomic::Ordering;

/// クリックの間隔（入力のサンプル数）。
const INTERVAL: u64 = 24_000;
/// これだけ待っても検出できなければ失敗とする。
const TIMEOUT: u64 = 48_000;
const CLICK_LEN: usize = 48;

pub struct LatencyProbe {
    active: bool,
    next_click_at: u64,
    pending: Option<u64>,
    /// クリックを出す前の入力のピーク（検出の閾値に使う）。
    noise_peak: f32,
    results: [u32; 8],
    n_results: usize,
}

impl LatencyProbe {
    pub fn new() -> Self {
        Self {
            active: false,
            next_click_at: 0,
            pending: None,
            noise_peak: 0.0,
            results: [0; 8],
            n_results: 0,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn set_active(&mut self, active: bool, now: u64, meters: &Meters) {
        self.active = active;
        self.pending = None;
        self.next_click_at = now + INTERVAL;
        self.n_results = 0;
        if active {
            meters.probe_latency.store(0, Ordering::Relaxed);
            meters.probe_count.store(0, Ordering::Relaxed);
            meters.probe_failures.store(0, Ordering::Relaxed);
        }
    }

    /// 入力のブロックを調べる。`base`はブロックの先頭の、入力の通し番号。
    pub fn detect(&mut self, input: &[f32], base: u64, meters: &Meters) {
        if !self.active {
            return;
        }
        let block_peak = input.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        let Some(injected) = self.pending else {
            // クリックを待っていない間の入力のピークを、雑音の目安として覚える。
            self.noise_peak = self.noise_peak * 0.9 + block_peak * 0.1;
            self.noise_peak = self.noise_peak.max(block_peak * 0.5);
            return;
        };
        let threshold = (self.noise_peak * 4.0).max(0.02);
        if let Some(j) = input.iter().position(|v| v.abs() > threshold) {
            let at = base + j as u64;
            if at >= injected {
                let latency = (at - injected) as u32;
                self.push_result(latency, meters);
                self.pending = None;
                self.next_click_at = at + INTERVAL;
                return;
            }
        }
        if base + input.len() as u64 > injected + TIMEOUT {
            meters.probe_failures.fetch_add(1, Ordering::Relaxed);
            self.pending = None;
            self.next_click_at = base + INTERVAL;
        }
    }

    /// 出力のブロックを、無音またはクリックで置き換える。`now`はこの時点までに受け取った入力の数。
    pub fn inject(&mut self, output: &mut [f32], now: u64) {
        if !self.active {
            return;
        }
        output.fill(0.0);
        if self.pending.is_none() && now >= self.next_click_at {
            for (i, o) in output.iter_mut().take(CLICK_LEN).enumerate() {
                // 先頭のサンプルから0でない値にし、検出の位置がずれないようにする。
                *o = 0.8 * (std::f32::consts::PI * (i + 1) as f32 / (CLICK_LEN + 1) as f32).sin();
            }
            self.pending = Some(now);
        }
    }

    fn push_result(&mut self, latency: u32, meters: &Meters) {
        if self.n_results == self.results.len() {
            self.results.copy_within(1.., 0);
            self.n_results -= 1;
        }
        self.results[self.n_results] = latency;
        self.n_results += 1;
        let mut sorted = self.results;
        let v = &mut sorted[..self.n_results];
        v.sort_unstable();
        meters
            .probe_latency
            .store(v[v.len() / 2], Ordering::Relaxed);
        meters.probe_count.fetch_add(1, Ordering::Relaxed);
    }
}

impl Default for LatencyProbe {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_a_simulated_loop() {
        // 出力を一定のサンプル数だけ遅らせて入力に戻す、理想的なループ。
        let delay = 3_333usize;
        let meters = Meters::default();
        let mut probe = LatencyProbe::new();
        probe.set_active(true, 0, &meters);
        let mut line = vec![0.0f32; delay];
        let mut now = 0u64;
        let mut out = [0.0f32; 480];
        for _ in 0..1000 {
            // 入力 = 遅延線の先頭（＋小さな雑音）
            let input: Vec<f32> = line[..480]
                .iter()
                .enumerate()
                .map(|(i, v)| v + 0.001 * ((i * 7919 % 13) as f32 - 6.0) / 6.0)
                .collect();
            line.drain(..480);
            probe.detect(&input, now, &meters);
            now += 480;
            probe.inject(&mut out, now);
            line.extend_from_slice(&out);
        }
        let got = meters.probe_latency.load(Ordering::Relaxed) as usize;
        // この模擬では、出力は入力を1ブロック読んだあとで遅延線に入るため、往復はdelay − 480になる。
        assert_eq!(got, delay - 480, "measured {got}");
        assert!(meters.probe_count.load(Ordering::Relaxed) >= 10);
        assert_eq!(meters.probe_failures.load(Ordering::Relaxed), 0);
    }
}
