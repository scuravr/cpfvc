//! 遅延の実測。出力に既知の信号（上昇するスイープ音）を出し、入力との相互相関でその位置を探す。
//!
//! 信号に雑音（疑似乱数）を使うと、ヘッドセットのマイクの雑音抑制で消されることがあった
//! （Windowsの試験機での2回目の試験、無線のヘッドセット）。そのため、声に近い帯域のスイープ音を使う。
//!
//! 利用者がヘッドホンをマイクに近づけるか、ループバックのケーブルで出力を入力に戻して使う。
//! 測るのは「処理の後の出力 → デバイス → 空気またはケーブル → デバイス → 処理の前の入力」の往復で、
//! 信号処理の遅延は含まない。全体の遅延は、これに[`cpfvc_dsp::Processor::latency`]を足した値になる。
//!
//! 音声のスレッドでは、バーストを出すことと入力をキューに写すことだけを行う（[`ProbeEmitter`]）。
//! 相互相関の計算は重いので、別のスレッドの[`ProbeAnalyzer`]で行う。閾値で検出する方式と違い、
//! 周りの音や声が大きくても測れる。

use std::sync::atomic::Ordering;

use rtrb::{Consumer, Producer};

use crate::meters::Meters;

/// 信号の間隔（入力のサンプル数、2秒）。探す遅延の上限より長くする。
pub const INTERVAL: usize = 96_000;
/// 信号の長さ（約85ms）。
pub const BURST_LEN: usize = 4096;
/// 探す遅延の上限（1.5秒）。無線のヘッドセットでは往復が0.5秒を超えることがある。
pub const MAX_LAG: usize = 72_000;
const AMPLITUDE: f32 = 0.5;
const SWEEP_FROM_HZ: f32 = 300.0;
const SWEEP_TO_HZ: f32 = 4000.0;

/// 300Hzから4kHzへ直線的に上がるスイープ音（両端をハン窓の半分でフェードする）。
/// 最初の呼び出しで一度だけ作る。音声のスレッドでメモリを確保しないよう、
/// [`ProbeAnalyzer::new`]（画面などのスレッド）で先に作られる。
pub fn burst() -> &'static [f32] {
    static BURST: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    BURST.get_or_init(make_burst)
}

fn make_burst() -> Vec<f32> {
    let sr = cpfvc_dsp::SAMPLE_RATE as f32;
    let dur = BURST_LEN as f32 / sr;
    let k = (SWEEP_TO_HZ - SWEEP_FROM_HZ) / dur;
    let fade = 256;
    (0..BURST_LEN)
        .map(|i| {
            let t = i as f32 / sr;
            let phase = 2.0 * std::f32::consts::PI * (SWEEP_FROM_HZ * t + 0.5 * k * t * t);
            let edge = i.min(BURST_LEN - 1 - i);
            let w = if edge < fade {
                0.5 - 0.5 * (std::f32::consts::PI * edge as f32 / fade as f32).cos()
            } else {
                1.0
            };
            phase.sin() * w * AMPLITUDE
        })
        .collect()
}

/// 音声のスレッドの側。出力をバーストと無音で置き換え、入力を解析のスレッドへ写す。
pub struct ProbeEmitter {
    queue: Producer<f32>,
    burst: &'static [f32],
    /// 測定を始めてから受け取った入力の数。
    t: usize,
    /// 出しているバーストの位置（Noneなら出していない）。
    playing: Option<usize>,
}

impl ProbeEmitter {
    pub fn new(queue: Producer<f32>) -> Self {
        Self {
            queue,
            burst: burst(),
            t: 0,
            playing: None,
        }
    }

    /// 1ブロックの入力を解析のスレッドへ写す。キューが満杯なら捨てる（測定の精度が落ちるだけ）。
    pub fn forward_input(&mut self, input: &[f32], meters: &Meters) {
        let n = self.queue.slots().min(input.len());
        if n < input.len() {
            meters.probe_failures.fetch_add(1, Ordering::Relaxed);
        }
        if let Ok(mut chunk) = self.queue.write_chunk_uninit(n) {
            let (a, b) = chunk.as_mut_slices();
            for (d, &s) in a.iter_mut().chain(b.iter_mut()).zip(&input[..n]) {
                d.write(s);
            }
            // SAFETY: n個すべての要素を上で書いた。
            unsafe { chunk.commit_all() };
        }
        self.t += input.len();
    }

    /// 出力のブロックを置き換える。入力をforward_inputで渡したあとに呼ぶ。
    /// バーストは、入力の通し番号がINTERVALの倍数になった直後の出力の先頭から出す。
    pub fn replace_output(&mut self, output: &mut [f32]) {
        output.fill(0.0);
        if self.playing.is_none() && self.t.is_multiple_of(INTERVAL) && self.t > 0 {
            self.playing = Some(0);
        }
        if let Some(pos) = self.playing {
            let n = (BURST_LEN - pos).min(output.len());
            output[..n].copy_from_slice(&self.burst[pos..pos + n]);
            self.playing = if pos + n >= BURST_LEN {
                None
            } else {
                Some(pos + n)
            };
        }
    }
}

/// 解析のスレッドの側。入力の列を受け取り、各バーストの往復の遅延を求める。
pub struct ProbeAnalyzer {
    queue: Consumer<f32>,
    burst: &'static [f32],
    buf: Vec<f32>,
    /// buf[0]の、入力の通し番号。
    buf_start: usize,
    next: usize,
    results: Vec<u32>,
}

/// 1回の測定の結果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProbeResult {
    /// 往復の遅延（サンプル）。
    Found(u32),
    /// 相関の山がはっきりしなかった（音が小さい、周りがうるさい等）。
    NotFound,
}

impl ProbeAnalyzer {
    pub fn new(queue: Consumer<f32>) -> Self {
        Self {
            queue,
            burst: burst(),
            buf: Vec::with_capacity(INTERVAL * 3),
            buf_start: 0,
            next: INTERVAL,
            results: Vec::new(),
        }
    }

    /// キューにたまった入力を読み、測定できたぶんの結果を返す。
    pub fn poll(&mut self) -> Vec<ProbeResult> {
        while let Ok(v) = self.queue.pop() {
            self.buf.push(v);
        }
        let mut out = Vec::new();
        while self.buf_start + self.buf.len() >= self.next + MAX_LAG + BURST_LEN {
            let from = self.next - self.buf_start;
            let segment = &self.buf[from..from + MAX_LAG + BURST_LEN];
            out.push(self.locate(segment));
            self.next += INTERVAL;
            // 次のバーストより前の分は要らない。まだ届いていない分は、届いてから捨てる。
            let drop = (self.next - self.buf_start).min(self.buf.len());
            self.buf.drain(..drop);
            self.buf_start += drop;
        }
        for r in &out {
            if let ProbeResult::Found(v) = r {
                self.results.push(*v);
            }
        }
        out
    }

    /// これまでに見つかった遅延の中央値。
    pub fn median(&self) -> Option<u32> {
        if self.results.is_empty() {
            return None;
        }
        let mut v = self.results.clone();
        v.sort_unstable();
        Some(v[v.len() / 2])
    }

    fn locate(&self, segment: &[f32]) -> ProbeResult {
        let energy: f32 = self.burst.iter().map(|v| v * v).sum();
        let mut scores = Vec::with_capacity(MAX_LAG);
        for lag in 0..MAX_LAG {
            let w = &segment[lag..lag + BURST_LEN];
            let c: f32 = w.iter().zip(self.burst).map(|(a, b)| a * b).sum();
            scores.push((c / energy).abs());
        }
        let (best, &peak) = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        // 山の周り（±200サンプル）を除いた中での最大と比べ、はっきり突き出ているときだけ採る。
        let others = scores
            .iter()
            .enumerate()
            .filter(|(i, _)| i.abs_diff(best) > 200)
            .map(|(_, &v)| v)
            .fold(0.0f32, f32::max);
        if peak > 3.0 * others && peak > 1e-4 {
            ProbeResult::Found(best as u32)
        } else {
            ProbeResult::NotFound
        }
    }

    /// 別のスレッドで解析を続ける。音声のスレッドが測定をやめてキューを手放すと終わる。
    /// 相互相関の計算は重い（1回あたり数千万回の積和）ので、画面のスレッドでは行わない。
    pub fn spawn(mut self, meters: std::sync::Arc<Meters>) -> std::thread::JoinHandle<()> {
        std::thread::Builder::new()
            .name("cpfvc-probe".into())
            .spawn(move || {
                loop {
                    let abandoned = self.queue.is_abandoned();
                    let new = self.poll();
                    self.publish(&new, &meters);
                    if abandoned {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            })
            .expect("spawn probe thread")
    }

    /// 結果をレベルの共有の値へ書く（画面に表示するため）。
    pub fn publish(&self, new: &[ProbeResult], meters: &Meters) {
        for r in new {
            match r {
                ProbeResult::Found(_) => {
                    meters.probe_count.fetch_add(1, Ordering::Relaxed);
                }
                ProbeResult::NotFound => {
                    meters.probe_failures.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        if let Some(m) = self.median() {
            meters.probe_latency.store(m, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::RingBuffer;

    /// 出力を一定の遅延と減衰で入力に戻し、大きな雑音を足したループを模擬する。
    fn simulate(delay: usize, gain: f32, noise: f32, seconds: usize) -> (ProbeAnalyzer, Meters) {
        let meters = Meters::default();
        let (tx, rx) = RingBuffer::<f32>::new(INTERVAL * 4);
        let mut emitter = ProbeEmitter::new(tx);
        let mut analyzer = ProbeAnalyzer::new(rx);
        let mut line = vec![0.0f32; delay];
        let mut out = [0.0f32; 480];
        let mut rng = 1u32;
        for _ in 0..seconds * 100 {
            let input: Vec<f32> = line[..480]
                .iter()
                .map(|v| {
                    rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    v * gain + noise * ((rng >> 8) as f32 / (1u32 << 24) as f32 - 0.5)
                })
                .collect();
            line.drain(..480);
            emitter.forward_input(&input, &meters);
            emitter.replace_output(&mut out);
            line.extend_from_slice(&out);
            let new = analyzer.poll();
            analyzer.publish(&new, &meters);
        }
        (analyzer, meters)
    }

    #[test]
    fn measures_through_loud_noise() {
        // 帰ってくる信号は出力の−26dB（ピークで約−32dBFS）、雑音はピークで約−26dBFSと、信号より大きい。
        // Windowsの試験機での1回目の試験では、話していないときの入力のピークが−24〜−30dBFSだった。
        let delay = 9_999;
        let (analyzer, meters) = simulate(delay, 0.05, 0.1, 24);
        // この模擬では、出力は入力を1ブロック読んだあとで遅延線に入るため、往復はdelay − 480になる。
        assert_eq!(analyzer.median(), Some((delay - 480) as u32));
        let found = meters.probe_count.load(Ordering::Relaxed);
        let missed = meters.probe_failures.load(Ordering::Relaxed);
        assert!(found >= 9, "found {found}, missed {missed}");
    }

    #[test]
    fn measures_a_long_wireless_like_delay() {
        // 無線のヘッドセットを想定した、約700msの往復。
        let delay = 34_080;
        let (analyzer, _) = simulate(delay, 0.05, 0.1, 24);
        assert_eq!(analyzer.median(), Some((delay - 480) as u32));
    }

    #[test]
    fn reports_not_found_when_nothing_comes_back() {
        let (analyzer, meters) = simulate(5_000, 0.0, 0.5, 10);
        assert_eq!(analyzer.median(), None);
        assert!(meters.probe_failures.load(Ordering::Relaxed) >= 3);
    }
}
