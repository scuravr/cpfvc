//! 処理の連鎖（ノイズ除去 → ピッチ・フォルマント）と、任意の長さの入力を固定ブロックに切り直す仕組み。
//!
//! 入力をどのような大きさに区切って渡しても、出力はサンプル単位で同じになる。
//! パラメータの変更はブロックの境界で反映する。これにより、リアルタイムの処理とファイル変換が同じ結果になる。

use crate::BLOCK_SIZE;
use crate::delay::Delay;
use crate::denoise::{DENOISE_LATENCY, Denoiser};
use crate::params::Params;
use crate::shift::{ShiftConfig, Shifter};

/// 1ブロック（480サンプル）単位の処理。切り直しの遅延を持たない。
///
/// リアルタイムの経路では、入力が480サンプルたまるたびに[`Processor::process`]を呼ぶ。
/// 出力は入力から[`Processor::latency`]サンプル遅れる。
pub struct Processor {
    denoiser: Denoiser,
    denoise_dry: Delay,
    shifter: Shifter,
    shift_dry: Delay,
    params: Params,
    denoise_mix: f32,
    shift_mix: f32,
    wet: [f32; BLOCK_SIZE],
    dry: [f32; BLOCK_SIZE],
    mid: [f32; BLOCK_SIZE],
}

impl Processor {
    pub fn new(config: ShiftConfig, params: &Params) -> Self {
        let shifter = Shifter::new(config);
        let shift_latency = shifter.latency();
        let mut p = Self {
            denoiser: Denoiser::new(),
            denoise_dry: Delay::new(DENOISE_LATENCY),
            shifter,
            shift_dry: Delay::new(shift_latency),
            params: params.sanitized(),
            denoise_mix: 0.0,
            shift_mix: 0.0,
            wet: [0.0; BLOCK_SIZE],
            dry: [0.0; BLOCK_SIZE],
            mid: [0.0; BLOCK_SIZE],
        };
        p.reset();
        p
    }

    pub fn latency(&self) -> usize {
        DENOISE_LATENCY + self.shifter.latency()
    }

    pub fn reset(&mut self) {
        self.denoiser.reset();
        self.denoise_dry.reset();
        self.shifter.reset();
        self.shift_dry.reset();
        self.apply_shift_params();
        // 開始時は目標の値から始める（フェードインしない）。
        self.denoise_mix = self.params.denoise_mix();
        self.shift_mix = if self.params.shift_active() { 1.0 } else { 0.0 };
    }

    pub fn set_params(&mut self, params: &Params) {
        self.params = params.sanitized();
        self.apply_shift_params();
    }

    fn apply_shift_params(&mut self) {
        self.shifter.set(
            self.params.effective_pitch(),
            self.params.effective_formant(),
            self.params.voice.tonality_limit_hz,
            self.params.voice.f0_hz,
        );
    }

    pub fn process(&mut self, input: &[f32; BLOCK_SIZE], output: &mut [f32; BLOCK_SIZE]) {
        // ノイズ除去。オフでもRNNoiseは動かし続け、切り替えたときに状態が古くならないようにする。
        self.denoiser.process(input, &mut self.wet);
        self.denoise_dry.process(input, &mut self.dry);
        let target = self.params.denoise_mix();
        crossfade(
            &self.dry,
            &self.wet,
            self.denoise_mix,
            target,
            &mut self.mid,
        );
        self.denoise_mix = target;

        // ピッチ・フォルマント。
        self.shifter.process(&self.mid, &mut self.wet);
        self.shift_dry.process(&self.mid, &mut self.dry);
        let target = if self.params.shift_active() { 1.0 } else { 0.0 };
        crossfade(&self.dry, &self.wet, self.shift_mix, target, output);
        self.shift_mix = target;
    }
}

/// dryとwetを、ブロックの中でfromからtoへ直線的に変わる割合で混ぜる。
fn crossfade(dry: &[f32], wet: &[f32], from: f32, to: f32, out: &mut [f32]) {
    let n = out.len() as f32;
    for (i, ((o, &d), &w)) in out.iter_mut().zip(dry).zip(wet).enumerate() {
        let m = from + (to - from) * (i as f32 + 1.0) / n;
        *o = d + m * (w - d);
    }
}

/// 任意の長さの入力を受け取って処理する。出力は入力と同じ長さで、[`Engine::latency`]だけ遅れる。
pub struct Engine {
    block: Processor,
    pending: Option<Params>,
    in_buf: [f32; BLOCK_SIZE],
    out_buf: [f32; BLOCK_SIZE],
    fill: usize,
}

impl Engine {
    pub fn new(config: ShiftConfig, params: &Params) -> Self {
        Self {
            block: Processor::new(config, params),
            pending: None,
            in_buf: [0.0; BLOCK_SIZE],
            out_buf: [0.0; BLOCK_SIZE],
            fill: 0,
        }
    }

    /// 入力から出力までの遅延（サンプル）。ブロックへの切り直しの分（480サンプル）を含む。
    /// パラメータによって変わらない。
    pub fn latency(&self) -> usize {
        BLOCK_SIZE + self.block.latency()
    }

    /// 次のブロックの境界からパラメータを反映する。
    pub fn set_params(&mut self, params: &Params) {
        self.pending = Some(*params);
    }

    /// 現在のパラメータのまま、内部の状態を作成直後と同じに戻す。
    pub fn reset(&mut self) {
        if let Some(p) = self.pending.take() {
            self.block.set_params(&p);
        }
        self.block.reset();
        self.in_buf = [0.0; BLOCK_SIZE];
        self.out_buf = [0.0; BLOCK_SIZE];
        self.fill = 0;
    }

    /// 入力を処理して、同じ長さの出力を書く。音声のスレッドから呼んでよい（メモリを確保しない）。
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        assert_eq!(input.len(), output.len());
        let mut done = 0;
        while done < input.len() {
            let n = (BLOCK_SIZE - self.fill).min(input.len() - done);
            self.in_buf[self.fill..self.fill + n].copy_from_slice(&input[done..done + n]);
            output[done..done + n].copy_from_slice(&self.out_buf[self.fill..self.fill + n]);
            self.fill += n;
            done += n;
            if self.fill == BLOCK_SIZE {
                if let Some(p) = self.pending.take() {
                    self.block.set_params(&p);
                }
                self.block.process(&self.in_buf, &mut self.out_buf);
                self.fill = 0;
            }
        }
    }
}

/// ファイル全体を変換する。出力は入力と同じ長さで、処理の遅延を差し引いて時刻を入力にそろえる。
pub fn convert(config: ShiftConfig, params: &Params, input: &[f32]) -> Vec<f32> {
    let mut engine = Engine::new(config, params);
    let latency = engine.latency();
    let mut padded = Vec::with_capacity(input.len() + latency);
    padded.extend_from_slice(input);
    padded.resize(input.len() + latency, 0.0);
    let mut out = vec![0.0; padded.len()];
    engine.process(&padded, &mut out);
    out.drain(..latency);
    out
}
