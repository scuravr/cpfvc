//! 入力と出力のデバイスのクロックのずれを吸収する、可変速の読み出し。
//!
//! マイクとヘッドホンは別のデバイスで、サンプルレートが名目上同じでもわずかにずれる。
//! 出力側のリングバッファの残量を目標に保つように、読み出しの速さを0.5%の範囲で連続的に変える。
//! 補間はエルミートの3次補間で、モニター用として十分な品質を持つ。

use rtrb::Consumer;

/// 読み出しの速さを変えられる範囲（±0.5%）。
const MAX_DEVIATION: f64 = 0.005;

pub struct DriftCompensator {
    /// 補間に使う直近の4サンプル。
    hist: [f32; 4],
    /// hist[1]からhist[2]までの間の位置（0以上1未満）。
    frac: f64,
    ratio: f64,
    integral: f64,
    /// 残量を平滑化した値。書き込みと読み出しの周期の違いで残量が細かく揺れるため。
    smoothed_level: f64,
    target: usize,
    running: bool,
    underruns: u64,
    overruns: u64,
}

impl DriftCompensator {
    /// `target`は、リングバッファに保つサンプル数（遅延と途切れにくさの釣り合い）。
    pub fn new(target: usize) -> Self {
        Self {
            hist: [0.0; 4],
            frac: 0.0,
            ratio: 1.0,
            integral: 0.0,
            smoothed_level: target as f64,
            target: target.max(1),
            running: false,
            underruns: 0,
            overruns: 0,
        }
    }

    pub fn target(&self) -> usize {
        self.target
    }

    /// 現在の読み出しの速さ（1.0が等速）。
    pub fn ratio(&self) -> f64 {
        self.ratio
    }

    pub fn underruns(&self) -> u64 {
        self.underruns
    }

    pub fn overruns(&self) -> u64 {
        self.overruns
    }

    /// 出力を`out`の長さだけ作る。音声のスレッドから呼んでよい（メモリを確保しない）。
    pub fn fill(&mut self, ring: &mut Consumer<f32>, out: &mut [f32]) {
        let level = ring.slots();
        if !self.running {
            // 目標の量がたまるまでは無音を出す（開始時と、途切れたあと）。
            if level >= self.target {
                self.running = true;
                self.integral = 0.0;
                self.ratio = 1.0;
                self.smoothed_level = level as f64;
            } else {
                out.fill(0.0);
                return;
            }
        }
        if level > self.target * 4 {
            // 出力が長く止まっていた等で大きくたまったときは、目標まで捨てる。
            let excess = level - self.target;
            if let Ok(chunk) = ring.read_chunk(excess) {
                chunk.commit_all();
            }
            self.overruns += 1;
        }
        self.update_ratio(ring.slots(), out.len());

        for i in 0..out.len() {
            self.frac += self.ratio;
            while self.frac >= 1.0 {
                let Ok(next) = ring.pop() else {
                    // 途切れた。目標の量がたまるまで無音にする。
                    self.underruns += 1;
                    self.running = false;
                    self.hist = [0.0; 4];
                    self.frac = 0.0;
                    out[i..].fill(0.0);
                    return;
                };
                self.hist = [self.hist[1], self.hist[2], self.hist[3], next];
                self.frac -= 1.0;
            }
            out[i] = hermite(self.hist, self.frac as f32);
        }
    }

    /// `frames`は、今回読み出す量。係数は480サンプルごとに呼ぶ場合の値で、呼び出しの間隔に比例させる
    /// （デバイスの周期が短くても、時間あたりの効き方を同じにするため）。
    fn update_ratio(&mut self, level: usize, frames: usize) {
        let k = (frames as f64 / 480.0).clamp(0.01, 4.0);
        // 比例・積分の制御。誤差は目標に対する比。数秒かけて目標に寄せる程度の弱い制御にする。
        self.smoothed_level += (level as f64 - self.smoothed_level) * (0.02 * k).min(1.0);
        let err = (self.smoothed_level - self.target as f64) / self.target as f64;
        // 残量は読み出しの速さの積分で動くため、比例と積分の係数は減衰比が0.7前後になるように選んでいる
        // （480サンプルずつ読む場合、ずれを約30秒の時定数で吸収する）。積分を強くすると発振する。
        self.integral = (self.integral + err * 1e-5 * k).clamp(-MAX_DEVIATION, MAX_DEVIATION);
        let want = 1.0 + 6e-3 * err + self.integral;
        // 急に変えると音の高さが揺れるので、少しずつ近づける。
        self.ratio += (want - self.ratio) * (0.05 * k).min(1.0);
        self.ratio = self.ratio.clamp(1.0 - MAX_DEVIATION, 1.0 + MAX_DEVIATION);
    }
}

/// hist[1]とhist[2]の間を、t（0〜1）でエルミート補間する。
fn hermite(h: [f32; 4], t: f32) -> f32 {
    let c0 = h[1];
    let c1 = 0.5 * (h[2] - h[0]);
    let c2 = h[0] - 2.5 * h[1] + 2.0 * h[2] - 0.5 * h[3];
    let c3 = 0.5 * (h[3] - h[0]) + 1.5 * (h[1] - h[2]);
    ((c3 * t + c2) * t + c1) * t + c0
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::RingBuffer;

    /// 入力側が`in_rate`、出力側が`out_rate`の速さで動く状況を模擬する。
    fn simulate(
        in_rate: f64,
        out_rate: f64,
        seconds: f64,
    ) -> (DriftCompensator, Vec<usize>, Vec<f64>) {
        let (mut prod, mut cons) = RingBuffer::<f32>::new(48_000);
        let mut dc = DriftCompensator::new(960);
        let mut levels = Vec::new();
        let mut ratios = Vec::new();
        let mut produced = 0.0f64;
        let mut consumed = 0.0f64;
        let mut phase = 0.0f32;
        let mut out = vec![0.0; 480];
        let steps = (seconds * 100.0) as usize;
        for _ in 0..steps {
            // 入力: 10msごとに、in_rateの比で480サンプル前後を書く。
            produced += 480.0 * in_rate;
            while (prod.slots() > 0) && (produced >= 1.0) {
                phase += 440.0 / 48_000.0;
                prod.push((phase * std::f32::consts::TAU).sin()).unwrap();
                produced -= 1.0;
            }
            // 制御が見るのと同じ時点（書いたあと、読む前）の残量を記録する。
            levels.push(cons.slots());
            consumed += 480.0 * out_rate;
            let n = consumed as usize;
            consumed -= n as f64;
            if out.len() < n {
                out.resize(n, 0.0);
            }
            dc.fill(&mut cons, &mut out[..n]);
            ratios.push(dc.ratio());
        }
        (dc, levels, ratios)
    }

    #[test]
    fn tracks_a_faster_output_clock_without_underruns() {
        // 出力のクロックが0.1%速い（よくある程度のずれ）。
        let (dc, levels, ratios) = simulate(1.0, 1.001, 120.0);
        assert_eq!(dc.underruns(), 0);
        let tail = &levels[levels.len() - 1000..];
        let avg = tail.iter().sum::<usize>() as f64 / tail.len() as f64;
        assert!((avg - 960.0).abs() < 300.0, "level settled at {avg}");
        // 出力が0.1%速いので、入力を1/1.001の速さで読めば釣り合う。
        let r = &ratios[ratios.len() - 1000..];
        let mean = r.iter().sum::<f64>() / r.len() as f64;
        assert!((mean - 1.0 / 1.001).abs() < 1e-4, "mean ratio {mean}");
        // 読み出しの速さの揺れは±0.02%（約0.35セント）以内に収まる。
        let jitter = r.iter().fold(0.0f64, |m, &v| m.max((v - mean).abs()));
        assert!(jitter < 2e-4, "ratio jitter {jitter}");
    }

    #[test]
    fn tracks_a_slower_output_clock_without_overruns() {
        let (dc, levels, _) = simulate(1.0, 0.999, 120.0);
        assert_eq!(dc.overruns(), 0);
        let tail = &levels[levels.len() - 1000..];
        let avg = tail.iter().sum::<usize>() as f64 / tail.len() as f64;
        assert!((avg - 960.0).abs() < 300.0, "level settled at {avg}");
    }

    #[test]
    fn behaves_the_same_with_a_short_device_period() {
        // 出力が128フレームずつ読む（低遅延の共有モード）場合も、同じように収束する。
        let (mut prod, mut cons) = RingBuffer::<f32>::new(48_000);
        let mut dc = DriftCompensator::new(960);
        let mut produced = 0.0f64;
        let mut consumed = 0.0f64;
        let mut out = vec![0.0; 256];
        let mut ratios = Vec::new();
        // 時間軸は出力の1周期（128フレーム）ごと。入力は10msごとに480サンプルずつ届く。
        let mut in_clock = 0.0f64;
        for _ in 0..(120 * 48_000 / 128) {
            in_clock += 128.0;
            while in_clock >= 480.0 {
                in_clock -= 480.0;
                produced += 480.0;
            }
            while produced >= 1.0 && prod.slots() > 0 {
                prod.push(0.0).unwrap();
                produced -= 1.0;
            }
            consumed += 128.0 * 1.001;
            let n = consumed as usize;
            consumed -= n as f64;
            dc.fill(&mut cons, &mut out[..n]);
            ratios.push(dc.ratio());
        }
        assert_eq!(dc.underruns(), 0);
        let r = &ratios[ratios.len() - 3000..];
        let mean = r.iter().sum::<f64>() / r.len() as f64;
        assert!((mean - 1.0 / 1.001).abs() < 1e-4, "mean ratio {mean}");
    }

    #[test]
    fn outputs_silence_until_prefilled() {
        let (mut prod, mut cons) = RingBuffer::<f32>::new(4096);
        let mut dc = DriftCompensator::new(960);
        for _ in 0..500 {
            prod.push(1.0).unwrap();
        }
        let mut out = [9.0f32; 480];
        dc.fill(&mut cons, &mut out);
        assert!(out.iter().all(|&v| v == 0.0));
        for _ in 0..500 {
            prod.push(1.0).unwrap();
        }
        dc.fill(&mut cons, &mut out);
        assert!(out[10..].iter().all(|&v| (v - 1.0).abs() < 1e-6));
    }

    #[test]
    fn hermite_passes_through_samples() {
        let h = [0.0, 1.0, 2.0, 3.0];
        assert_eq!(hermite(h, 0.0), 1.0);
        assert!((hermite(h, 1.0) - 2.0).abs() < 1e-6);
        assert!((hermite(h, 0.5) - 1.5).abs() < 1e-6);
    }
}
