use cpfvc_dsp::params::{DenoiseParams, ShiftParams};
use cpfvc_dsp::{BLOCK_SIZE, Engine, Params, SAMPLE_RATE, ShiftConfig, convert};

/// 母音「あ」に近いスペクトル包絡を持つ、調波の合成音（F0は少し揺らす）＋小さな雑音。
fn vowel(f0: f32, seconds: f32) -> Vec<f32> {
    let sr = SAMPLE_RATE as f32;
    let n = (seconds * sr) as usize;
    let formants = [(700.0f32, 130.0f32), (1220.0, 70.0), (2600.0, 160.0)];
    let mut phase = 0.0f32;
    let mut rng = 0x1234_5678u32;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / sr;
        let f = f0 * (1.0 + 0.01 * (2.0 * std::f32::consts::PI * 5.0 * t).sin());
        phase += f / sr;
        let mut s = 0.0;
        let mut k = 1;
        while (k as f32) * f < 8000.0 {
            let h = k as f32 * f;
            let env: f32 = formants
                .iter()
                .map(|&(fc, bw)| 1.0 / (1.0 + ((h - fc) / bw).powi(2)))
                .sum();
            s += env * (2.0 * std::f32::consts::PI * phase * k as f32).sin() / k as f32;
            k += 1;
        }
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (rng >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
        out.push(0.1 * s + 0.002 * noise);
    }
    out
}

fn voice_params(pitch: f32, formant: f32) -> Params {
    Params {
        denoise: DenoiseParams::default(),
        pitch: ShiftParams {
            enabled: true,
            semitones: pitch,
        },
        formant: ShiftParams {
            enabled: true,
            semitones: formant,
        },
        voice: Default::default(),
    }
}

fn run_chunked(config: ShiftConfig, params: &Params, input: &[f32], sizes: &[usize]) -> Vec<f32> {
    let mut e = Engine::new(config, params);
    let mut out = vec![0.0; input.len()];
    let mut pos = 0;
    let mut i = 0;
    while pos < input.len() {
        let n = sizes[i % sizes.len()].min(input.len() - pos);
        e.process(&input[pos..pos + n], &mut out[pos..pos + n]);
        pos += n;
        i += 1;
    }
    out
}

/// YIN（累積平均で正規化した差分関数）によるF0の推定。複数のフレームの中央値を返す。
fn estimate_f0(x: &[f32]) -> f32 {
    let sr = SAMPLE_RATE as f32;
    let max_lag = (sr / 60.0) as usize;
    let win = 2048;
    let mut f0s = Vec::new();
    let mut start = 0;
    while start + win + max_lag <= x.len() {
        let frame = &x[start..start + win + max_lag];
        let d: Vec<f32> = (0..=max_lag)
            .map(|lag| (0..win).map(|i| (frame[i] - frame[i + lag]).powi(2)).sum())
            .collect();
        let mut cmnd = vec![1.0f32; d.len()];
        let mut acc = 0.0;
        for lag in 1..d.len() {
            acc += d[lag];
            cmnd[lag] = d[lag] * lag as f32 / acc.max(1e-12);
        }
        let min_lag = (sr / 800.0) as usize;
        let mut lag = min_lag;
        while lag < max_lag && cmnd[lag] >= 0.3 {
            lag += 1;
        }
        while lag + 1 < max_lag && cmnd[lag + 1] < cmnd[lag] {
            lag += 1;
        }
        if lag < max_lag {
            let (a, b, c) = (cmnd[lag - 1], cmnd[lag], cmnd[lag + 1]);
            let offset = 0.5 * (a - c) / (a - 2.0 * b + c);
            f0s.push(sr / (lag as f32 + offset));
        }
        start += win;
    }
    assert!(!f0s.is_empty(), "no pitch found");
    f0s.sort_by(f32::total_cmp);
    f0s[f0s.len() / 2]
}

fn cents(ratio: f32) -> f32 {
    1200.0 * ratio.log2()
}

#[test]
fn output_does_not_depend_on_chunk_sizes() {
    let input = vowel(120.0, 2.0);
    let config = ShiftConfig::new(1024);
    let params = voice_params(10.0, 3.0);
    let reference = run_chunked(config, &params, &input, &[input.len()]);
    for sizes in [
        &[1usize][..],
        &[64],
        &[441, 7, 1000, 13],
        &[480],
        &[333, 2048],
    ] {
        let out = run_chunked(config, &params, &input, sizes);
        assert_eq!(out, reference, "chunk sizes {sizes:?}");
    }
}

#[test]
fn parameter_changes_apply_at_block_boundaries() {
    let input = vowel(120.0, 1.5);
    let config = ShiftConfig::new(1024);
    let a = voice_params(5.0, 0.0);
    let b = voice_params(10.0, 4.0);
    // 変更を、同じブロックの中の異なる位置で伝えても結果は同じになる。
    let run = |change_at: usize| {
        let mut e = Engine::new(config, &a);
        let mut out = vec![0.0; input.len()];
        e.process(&input[..change_at], &mut out[..change_at]);
        e.set_params(&b);
        e.process(&input[change_at..], &mut out[change_at..]);
        out
    };
    let block_start = 30 * BLOCK_SIZE;
    assert_eq!(run(block_start + 1), run(block_start + 479));
    assert_ne!(run(block_start + 1), run(block_start + 481));
}

#[test]
fn convert_equals_streaming_trimmed_by_latency() {
    let input = vowel(110.0, 1.0);
    let config = ShiftConfig::default();
    let params = voice_params(8.0, 2.5);
    let converted = convert(config, &params, &input);
    assert_eq!(converted.len(), input.len());

    let mut e = Engine::new(config, &params);
    let latency = e.latency();
    let mut padded = input.clone();
    padded.resize(input.len() + latency, 0.0);
    let mut streamed = vec![0.0; padded.len()];
    e.process(&padded, &mut streamed);
    assert_eq!(converted[..], streamed[latency..]);
}

#[test]
fn bypass_is_a_pure_delay_of_the_reported_latency() {
    let input = vowel(130.0, 0.5);
    let mut params = Params::default();
    params.denoise.enabled = false;
    params.pitch.enabled = false;
    params.formant.enabled = false;
    for block in [768, 1024, 2048] {
        let config = ShiftConfig::new(block);
        let mut e = Engine::new(config, &params);
        let latency = e.latency();
        let mut out = vec![0.0; input.len()];
        e.process(&input, &mut out);
        assert!(out[..latency].iter().all(|&v| v == 0.0));
        assert_eq!(
            out[latency..],
            input[..input.len() - latency],
            "block {block}"
        );
    }
}

#[test]
fn latency_does_not_depend_on_parameters() {
    let config = ShiftConfig::new(1024);
    let on = Engine::new(config, &voice_params(10.0, 3.0)).latency();
    let off = Engine::new(config, &Params::default()).latency();
    assert_eq!(on, off);
}

#[test]
fn shifter_output_is_aligned_with_reported_latency() {
    // ピッチとフォルマントを0にしたとき、出力と入力の相互相関が最大になる遅れが、報告する遅延と一致する。
    let input = vowel(150.0, 1.0);
    let mut params = voice_params(0.0, 0.0);
    params.denoise.enabled = false;
    let config = ShiftConfig::new(1024);
    let mut e = Engine::new(config, &params);
    let latency = e.latency();
    let mut out = vec![0.0; input.len()];
    e.process(&input, &mut out);
    let seg = 16384;
    let start = 24000;
    let corr = |lag: usize| -> f32 {
        (0..seg)
            .map(|i| input[start + i] * out[start + i + lag])
            .sum()
    };
    let best = (latency - 200..latency + 200)
        .max_by(|&a, &b| corr(a).total_cmp(&corr(b)))
        .unwrap();
    assert!(
        best.abs_diff(latency) <= 2,
        "best lag {best}, reported {latency}"
    );
}

#[test]
fn reset_equals_a_new_engine() {
    let input = vowel(120.0, 1.0);
    let config = ShiftConfig::new(1024);
    let params = voice_params(7.0, 2.0);
    let fresh = run_chunked(config, &params, &input, &[512]);

    let mut e = Engine::new(config, &params);
    let mut junk = vec![0.0; 30000];
    e.process(&vowel(200.0, 30000.0 / 48000.0), &mut junk);
    e.reset();
    let mut out = vec![0.0; input.len()];
    e.process(&input, &mut out);
    assert_eq!(out, fresh);
}

#[test]
fn pitch_moves_by_the_requested_semitones() {
    let f0 = 120.0;
    let input = vowel(f0, 2.0);
    let skip = 24000;
    let in_f0 = estimate_f0(&input[skip..]);
    for semis in [-5.0f32, 4.0, 10.0, 12.0] {
        let mut params = voice_params(semis, 0.0);
        params.denoise.enabled = false;
        let out = convert(ShiftConfig::new(3072), &params, &input);
        let out_f0 = estimate_f0(&out[skip..]);
        let err = cents(out_f0 / in_f0) - semis * 100.0;
        assert!(
            err.abs() < 10.0,
            "pitch {semis}: in {in_f0:.2} Hz, out {out_f0:.2} Hz, error {err:.1} cents"
        );
    }
}

#[test]
fn formant_only_keeps_the_pitch() {
    let input = vowel(120.0, 2.0);
    let skip = 24000;
    let in_f0 = estimate_f0(&input[skip..]);
    let mut params = voice_params(0.0, 4.0);
    params.denoise.enabled = false;
    let out = convert(ShiftConfig::new(3072), &params, &input);
    let out_f0 = estimate_f0(&out[skip..]);
    let err = cents(out_f0 / in_f0);
    assert!(err.abs() < 10.0, "error {err:.1} cents");
}
