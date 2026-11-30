//! リアルタイムの経路を、デバイスなしで模擬して試験する。

use std::sync::Arc;

use cpfvc_audio::pipeline::{Command, Pipeline};
use cpfvc_audio::{Meters, Recorder, RecordingPaths};
use cpfvc_dsp::{Params, SAMPLE_RATE, ShiftConfig, convert};
use rtrb::RingBuffer;

fn test_signal(seconds: f32) -> Vec<f32> {
    let sr = SAMPLE_RATE as f32;
    let n = (seconds * sr) as usize;
    let mut phase = 0.0f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let f0 = 130.0 * (1.0 + 0.03 * (2.0 * std::f32::consts::PI * 0.7 * t).sin());
            phase += f0 / sr;
            let mut s = 0.0;
            for k in 1..40 {
                let h = k as f32 * f0;
                let env = 1.0 / (1.0 + ((h - 700.0) / 150.0).powi(2))
                    + 0.5 / (1.0 + ((h - 1200.0) / 100.0).powi(2));
                s += env * (2.0 * std::f32::consts::PI * phase * k as f32).sin() / k as f32;
            }
            0.2 * s
        })
        .collect()
}

fn read_wav(path: &std::path::Path) -> Vec<f32> {
    hound::WavReader::open(path)
        .unwrap()
        .samples::<f32>()
        .map(Result::unwrap)
        .collect()
}

fn voice_params() -> Params {
    let mut p = Params::default();
    p.pitch.semitones = 9.98;
    p.formant.semitones = 3.16;
    p
}

#[test]
fn recording_equals_offline_conversion_of_the_dry_recording() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("recording_equals_offline");
    std::fs::create_dir_all(&dir).unwrap();
    let paths = RecordingPaths {
        wet: dir.join("wet.wav"),
        dry: Some(dir.join("dry.wav")),
        params: Some(dir.join("params.json")),
    };
    let config = ShiftConfig::default();
    let params = voice_params();

    let (mut commands, command_rx) = RingBuffer::<Command>::new(64);
    let (monitor_tx, mut monitor_rx) = RingBuffer::<f32>::new(48_000);
    let meters = Arc::new(Meters::default());
    let mut pipeline = Pipeline::new(
        config,
        params,
        command_rx,
        meters.clone(),
        Some(monitor_tx),
        None,
    );

    let input = test_signal(6.0);
    // デバイスの周期がゆらぐ状況を模擬する（大きさの異なるかたまりで渡す）。
    let sizes = [441usize, 480, 497, 512, 333, 480, 1024, 7];
    let mut pos = 0;
    let mut i = 0;
    let mut recorder = None;
    let mut recorded = false;
    let mut sink = Vec::new();
    while pos < input.len() {
        if !recorded && pos >= 48_000 {
            recorded = true;
            let (r, cmd) = Recorder::start(config, paths_clone(&paths));
            assert!(commands.push(cmd).is_ok());
            recorder = Some(r);
        }
        if pos >= 5 * 48_000 && recorder.is_some() {
            assert!(commands.push(Command::StopRecording).is_ok());
            // 停止の指示は次のブロックの先頭で処理される。続けて入力を渡す。
            pipeline.push_input(&input[pos..pos + 480]);
            pos += 480;
            recorder.take().unwrap().join().unwrap();
            continue;
        }
        let n = sizes[i % sizes.len()].min(input.len() - pos);
        pipeline.push_input(&input[pos..pos + n]);
        while let Ok(v) = monitor_rx.pop() {
            sink.push(v);
        }
        pos += n;
        i += 1;
    }
    assert!(recorder.is_none());
    assert_eq!(meters.take().record_dropped, 0);

    let dry = read_wav(&dir.join("dry.wav"));
    let wet = read_wav(&dir.join("wet.wav"));
    assert_eq!(dry.len(), wet.len());
    assert!(dry.len() >= 4 * 48_000, "recorded {} samples", dry.len());
    // 変換前の録音は入力の一部をそのまま写したもので、ブロックの境界から始まる。
    let start = input
        .windows(dry.len())
        .position(|w| w == &dry[..])
        .expect("dry recording is a slice of the input");
    assert_eq!(start % 480, 0);

    let offline = convert(config, &params, &dry);
    assert_eq!(
        wet, offline,
        "wet recording differs from offline conversion"
    );

    let saved: Params =
        serde_json::from_str(&std::fs::read_to_string(dir.join("params.json")).unwrap()).unwrap();
    assert_eq!(saved, params);
    assert!(!sink.is_empty());
}

fn paths_clone(p: &RecordingPaths) -> RecordingPaths {
    RecordingPaths {
        wet: p.wet.clone(),
        dry: p.dry.clone(),
        params: p.params.clone(),
    }
}

#[test]
fn monitor_output_follows_the_processor_without_extra_delay() {
    // 入力の周期が480の倍数なら、出力のリングに書かれる量は入力と同じで、遅れは信号処理の分だけ。
    let config = ShiftConfig::default();
    let mut params = Params::default();
    params.denoise.enabled = false;
    params.pitch.enabled = false;
    params.formant.enabled = false;
    let (_commands, command_rx) = RingBuffer::<Command>::new(8);
    let (monitor_tx, mut monitor_rx) = RingBuffer::<f32>::new(96_000);
    let meters = Arc::new(Meters::default());
    let mut pipeline = Pipeline::new(config, params, command_rx, meters, Some(monitor_tx), None);
    let latency = pipeline.processing_latency();
    let input = test_signal(1.0);
    for chunk in input.chunks(480) {
        pipeline.push_input(chunk);
    }
    let mut out = Vec::new();
    while let Ok(v) = monitor_rx.pop() {
        out.push(v);
    }
    assert_eq!(out.len(), input.len());
    assert_eq!(out[latency..], input[..input.len() - latency]);
}

#[test]
fn recording_finishes_even_if_the_audio_thread_stops_delivering() {
    // 入力のデバイスが止まり、音声のスレッドが停止の指示を処理しない状況。
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("recording_stalled");
    std::fs::create_dir_all(&dir).unwrap();
    let config = ShiftConfig::default();
    let params = voice_params();
    let (mut commands, command_rx) = RingBuffer::<Command>::new(16);
    let meters = Arc::new(Meters::default());
    let mut pipeline = Pipeline::new(config, params, command_rx, meters, None, None);
    let (recorder, cmd) = Recorder::start(
        config,
        RecordingPaths {
            wet: dir.join("wet.wav"),
            dry: Some(dir.join("dry.wav")),
            params: None,
        },
    );
    assert!(commands.push(cmd).is_ok());
    let input = test_signal(1.0);
    pipeline.push_input(&input);
    // ここで入力が止まる。停止の指示はキューに入るが、音声のスレッドは処理しない。
    assert!(commands.push(Command::StopRecording).is_ok());
    let started = std::time::Instant::now();
    let summary = recorder.finish().unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    assert_eq!(summary.samples as usize, input.len() / 480 * 480);
    let dry = read_wav(&dir.join("dry.wav"));
    let wet = read_wav(&dir.join("wet.wav"));
    assert_eq!(dry.len(), wet.len());
    assert_eq!(wet, convert(config, &params, &dry));
    drop(pipeline);
}

#[test]
fn stopping_the_audio_thread_first_ends_the_recorder_and_the_probe() {
    // 画面の停止の手順（音声の処理を先に止め、そのあとで測定と録音を終える）を模擬する。
    use cpfvc_audio::probe::ProbeAnalyzer;
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("stop_order");
    std::fs::create_dir_all(&dir).unwrap();
    let config = ShiftConfig::default();
    let params = voice_params();
    let paths = |name: &str| RecordingPaths {
        wet: dir.join(format!("{name}_wet.wav")),
        dry: Some(dir.join(format!("{name}_dry.wav"))),
        params: None,
    };
    let limit = std::time::Duration::from_secs(2);

    // 録音と測定が動いている状態で、音声のスレッドが終わる（Pipelineが破棄される）。
    {
        let (mut commands, command_rx) = RingBuffer::<Command>::new(16);
        let meters = Arc::new(Meters::default());
        let mut pipeline = Pipeline::new(config, params, command_rx, meters.clone(), None, None);
        let (recorder, cmd) = Recorder::start(config, paths("running"));
        assert!(commands.push(cmd).is_ok());
        let (tx, rx) = RingBuffer::<f32>::new(48_000 * 4);
        let probe = ProbeAnalyzer::new(rx).spawn(meters);
        assert!(commands.push(Command::Probe(Some(tx))).is_ok());
        let input = test_signal(1.0);
        pipeline.push_input(&input);
        drop(pipeline);
        drop(commands);
        let started = std::time::Instant::now();
        probe.join().unwrap();
        let summary = recorder.finish().unwrap();
        assert!(started.elapsed() < limit);
        assert_eq!(summary.samples as usize, input.len() / 480 * 480);
        let dry = read_wav(&dir.join("running_dry.wav"));
        let wet = read_wav(&dir.join("running_wet.wav"));
        assert_eq!(dry, input[..dry.len()]);
        assert_eq!(wet.len(), dry.len());
    }

    // 指示が受け取られないまま（入力のデバイスが止まっていた等）、音声のスレッドが終わる。
    {
        let (mut commands, command_rx) = RingBuffer::<Command>::new(16);
        let meters = Arc::new(Meters::default());
        let pipeline = Pipeline::new(config, params, command_rx, meters.clone(), None, None);
        let (recorder, cmd) = Recorder::start(config, paths("unreceived"));
        assert!(commands.push(cmd).is_ok());
        let (tx, rx) = RingBuffer::<f32>::new(48_000 * 4);
        let probe = ProbeAnalyzer::new(rx).spawn(meters);
        assert!(commands.push(Command::Probe(Some(tx))).is_ok());
        drop(pipeline);
        drop(commands);
        let started = std::time::Instant::now();
        probe.join().unwrap();
        assert_eq!(recorder.finish().unwrap().samples, 0);
        assert!(started.elapsed() < limit);
    }
}
