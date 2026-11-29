//! RNNoiseによるノイズ除去。

use crate::BLOCK_SIZE;
use crate::ffi;

/// RNNoiseの出力が入力から遅れるサンプル数。
///
/// 解析の窓は直前と現在の2フレームにまたがり、ゲインは1回前の呼び出しで得たスペクトルに適用されるため、
/// 出力は2フレーム（960サンプル、20ms）遅れる（denoise.cの`rnnoise_process_frame`）。
pub const DENOISE_LATENCY: usize = 2 * BLOCK_SIZE;

/// RNNoiseは入力をint16の値域で受け取る。
const SCALE: f32 = 32768.0;

pub struct Denoiser {
    state: *mut ffi::DenoiseState,
    scratch_in: [f32; BLOCK_SIZE],
    scratch_out: [f32; BLOCK_SIZE],
}

// DenoiseStateは1つのスレッドからだけ使う。所有権ごと別のスレッドへ移すことは問題ない。
unsafe impl Send for Denoiser {}

impl Denoiser {
    pub fn new() -> Self {
        // SAFETY: nullのモデルは同梱のモデルを意味する。
        let state = unsafe { ffi::rnnoise_create(std::ptr::null_mut()) };
        assert!(!state.is_null(), "rnnoise_create failed");
        // SAFETY: 引数を取らない関数。
        debug_assert_eq!(
            unsafe { ffi::rnnoise_get_frame_size() } as usize,
            BLOCK_SIZE
        );
        Self {
            state,
            scratch_in: [0.0; BLOCK_SIZE],
            scratch_out: [0.0; BLOCK_SIZE],
        }
    }

    /// 内部の状態を作成直後と同じに戻す。
    pub fn reset(&mut self) {
        // SAFETY: stateはrnnoise_createで作った有効なポインタ。
        let r = unsafe { ffi::rnnoise_init(self.state, std::ptr::null_mut()) };
        assert_eq!(r, 0, "rnnoise_init failed");
    }

    /// 1ブロック（480サンプル、値域は±1）を処理する。戻り値は声である確率（VAD）。
    pub fn process(&mut self, input: &[f32; BLOCK_SIZE], output: &mut [f32; BLOCK_SIZE]) -> f32 {
        for (d, s) in self.scratch_in.iter_mut().zip(input) {
            *d = s * SCALE;
        }
        // SAFETY: 両方のバッファは480サンプル（RNNoiseのフレーム）の長さを持つ。
        let vad = unsafe {
            ffi::rnnoise_process_frame(
                self.state,
                self.scratch_out.as_mut_ptr(),
                self.scratch_in.as_ptr(),
            )
        };
        for (d, s) in output.iter_mut().zip(&self.scratch_out) {
            *d = s / SCALE;
        }
        vad
    }
}

impl Default for Denoiser {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Denoiser {
    fn drop(&mut self) {
        // SAFETY: stateはrnnoise_createで作り、まだ解放していない。
        unsafe { ffi::rnnoise_destroy(self.state) };
    }
}
