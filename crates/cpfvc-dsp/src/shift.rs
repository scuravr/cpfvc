//! Signalsmith Stretchによるピッチとフォルマントの変換。

use crate::ffi;

/// Signalsmith Stretchの窓の設定。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ShiftConfig {
    /// 窓の長さ（サンプル）。短いほど遅延が小さいが、周波数の分解能が落ちる。
    pub block: usize,
    /// 窓の間隔（サンプル）。
    pub interval: usize,
}

impl ShiftConfig {
    pub const fn new(block: usize) -> Self {
        Self {
            block,
            interval: block / 4,
        }
    }
}

/// 既定は3072サンプル（64ms）。F0が120Hz前後の男声の合成音で、2048以下では倍音を分離できず
/// ピッチが正しく動かないフレームが3〜4割出た（2026-11-29の測定）。
/// 利用者の声での聴き比べでは、2560と3072が比較的自然で、3072の設定が最もよかった。
impl Default for ShiftConfig {
    fn default() -> Self {
        Self::new(3072)
    }
}

pub struct Shifter {
    inner: *mut ffi::CpfvcStretch,
    latency: usize,
}

// CpfvcStretchは1つのスレッドからだけ使う。所有権ごと別のスレッドへ移すことは問題ない。
unsafe impl Send for Shifter {}

impl Shifter {
    pub fn new(config: ShiftConfig) -> Self {
        assert!(config.block >= 64 && config.interval >= 16 && config.interval <= config.block);
        // SAFETY: 引数は正の整数。
        let inner = unsafe { ffi::cpfvc_stretch_new(config.block as i32, config.interval as i32) };
        assert!(!inner.is_null(), "cpfvc_stretch_new failed");
        // SAFETY: innerは有効なポインタ。
        let latency = unsafe {
            ffi::cpfvc_stretch_input_latency(inner) + ffi::cpfvc_stretch_output_latency(inner)
        } as usize;
        Self { inner, latency }
    }

    /// 入力から出力までの遅延（サンプル）。
    pub fn latency(&self) -> usize {
        self.latency
    }

    pub fn reset(&mut self) {
        // SAFETY: innerは有効なポインタ。
        unsafe { ffi::cpfvc_stretch_reset(self.inner) };
    }

    /// ピッチ（半音）とフォルマント（半音）を設定する。フォルマントはピッチと独立に動く。
    ///
    /// - `tonality_limit_hz`: この周波数より上の倍音は自然さを優先して扱う。0なら無効
    /// - `voice_f0_hz`: フォルマントの解析に使う声の高さの目安。0なら自動で推定する
    pub fn set(
        &mut self,
        pitch_semitones: f32,
        formant_semitones: f32,
        tonality_limit_hz: f32,
        voice_f0_hz: f32,
    ) {
        let sr = crate::SAMPLE_RATE as f32;
        // SAFETY: innerは有効なポインタ。
        unsafe {
            ffi::cpfvc_stretch_set_transpose_semitones(
                self.inner,
                pitch_semitones,
                tonality_limit_hz / sr,
            );
            ffi::cpfvc_stretch_set_formant_semitones(self.inner, formant_semitones);
            ffi::cpfvc_stretch_set_formant_base(self.inner, voice_f0_hz / sr);
        }
    }

    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        assert_eq!(input.len(), output.len());
        // SAFETY: innerは有効なポインタで、バッファは同じ長さを持つ。
        unsafe {
            ffi::cpfvc_stretch_process(
                self.inner,
                input.as_ptr(),
                output.as_mut_ptr(),
                input.len() as i32,
            )
        };
    }
}

impl Drop for Shifter {
    fn drop(&mut self) {
        // SAFETY: innerはcpfvc_stretch_newで作り、まだ解放していない。
        unsafe { ffi::cpfvc_stretch_free(self.inner) };
    }
}
