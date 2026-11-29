//! RNNoiseとSignalsmith StretchのCの関数の宣言。

use std::ffi::{c_float, c_int, c_void};

#[repr(C)]
pub struct DenoiseState {
    _private: [u8; 0],
}

#[repr(C)]
pub struct CpfvcStretch {
    _private: [u8; 0],
}

unsafe extern "C" {
    pub fn rnnoise_get_frame_size() -> c_int;
    /// `model`にnullを渡すと、同梱のモデルを使う。
    pub fn rnnoise_create(model: *mut c_void) -> *mut DenoiseState;
    pub fn rnnoise_destroy(st: *mut DenoiseState);
    pub fn rnnoise_init(st: *mut DenoiseState, model: *mut c_void) -> c_int;
    pub fn rnnoise_process_frame(
        st: *mut DenoiseState,
        out: *mut c_float,
        input: *const c_float,
    ) -> c_float;

    pub fn cpfvc_stretch_new(block_samples: c_int, interval_samples: c_int) -> *mut CpfvcStretch;
    pub fn cpfvc_stretch_free(s: *mut CpfvcStretch);
    pub fn cpfvc_stretch_reset(s: *mut CpfvcStretch);
    pub fn cpfvc_stretch_input_latency(s: *const CpfvcStretch) -> c_int;
    pub fn cpfvc_stretch_output_latency(s: *const CpfvcStretch) -> c_int;
    pub fn cpfvc_stretch_set_transpose_semitones(
        s: *mut CpfvcStretch,
        semitones: c_float,
        tonality_limit_normalized: c_float,
    );
    pub fn cpfvc_stretch_set_formant_semitones(s: *mut CpfvcStretch, semitones: c_float);
    pub fn cpfvc_stretch_set_formant_base(s: *mut CpfvcStretch, base_freq_normalized: c_float);
    pub fn cpfvc_stretch_process(
        s: *mut CpfvcStretch,
        input: *const c_float,
        output: *mut c_float,
        samples: c_int,
    );
}
