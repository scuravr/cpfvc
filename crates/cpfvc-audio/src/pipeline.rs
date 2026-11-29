//! 入力側のスレッドで動く処理。入力を480サンプルずつ処理し、出力と録音へ送る。
//!
//! - モニター・送出用の出力: 処理の結果をリングバッファに書く。出力側のスレッドが[`crate::drift`]で読む
//! - 録音: 処理の前の入力（48kHz・モノラル）を録音のスレッドへ送る。録音のスレッドは同じ入力を
//!   ファイル変換と同じ手順で処理するため、変換後の録音は「変換前の録音をファイル変換した結果」と一致する
//! - 画面からの指示は、ロックのないキューで受け取る

use cpfvc_dsp::{BLOCK_SIZE, Params, Processor, ShiftConfig};
use rtrb::{Consumer, Producer};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use crate::meters::Meters;
use crate::probe::ProbeEmitter;

/// 録音のスレッドへ送るもの。
pub enum RecItem {
    /// 録音の開始。このときのパラメータ。
    Start(Params),
    /// 処理の前の入力の1ブロック。
    Block(Box<[f32; BLOCK_SIZE]>),
    /// 次のブロックからパラメータを変える。
    Params(Params),
    /// 録音の停止。ブロックの入れ物のキューを録音のスレッドへ返し、そちらで解放させる
    /// （音声のスレッドでメモリを解放しないため）。
    Stop(Consumer<Box<[f32; BLOCK_SIZE]>>),
}

/// 画面のスレッドから音声のスレッドへの指示。
pub enum Command {
    Params(Params),
    Monitor {
        enabled: bool,
        gain: f32,
    },
    Send {
        enabled: bool,
        gain: f32,
    },
    /// 録音を始める。録音のスレッドへのキューと、ブロックの入れ物（事前に確保したもの）を渡す。
    StartRecording {
        queue: Producer<RecItem>,
        pool: Consumer<Box<[f32; BLOCK_SIZE]>>,
    },
    StopRecording,
    /// 遅延の測定を始める（解析のスレッドへのキューを渡す）、または止める（None）。
    /// 測定中は、出力が声の代わりにバーストと無音になる。
    Probe(Option<Producer<f32>>),
}

struct Output {
    ring: Option<Producer<f32>>,
    enabled: bool,
    gain: f32,
}

impl Output {
    fn push(&mut self, block: &[f32], scratch: &mut [f32], meters: &Meters) {
        let Some(ring) = self.ring.as_mut() else {
            return;
        };
        let gain = if self.enabled { self.gain } else { 0.0 };
        for (s, &v) in scratch.iter_mut().zip(block) {
            *s = v * gain;
        }
        let n = ring.slots().min(block.len());
        if n < block.len() {
            meters
                .output_dropped
                .fetch_add((block.len() - n) as u64, Ordering::Relaxed);
        }
        if let Ok(mut chunk) = ring.write_chunk_uninit(n) {
            let (a, b) = chunk.as_mut_slices();
            for (d, &s) in a.iter_mut().chain(b.iter_mut()).zip(&scratch[..n]) {
                d.write(s);
            }
            // SAFETY: n個すべての要素を上で書いた。
            unsafe { chunk.commit_all() };
        }
    }
}

struct Recording {
    queue: Producer<RecItem>,
    pool: Consumer<Box<[f32; BLOCK_SIZE]>>,
}

pub struct Pipeline {
    processor: Processor,
    params: Params,
    commands: Consumer<Command>,
    meters: Arc<Meters>,
    monitor: Output,
    send: Output,
    recording: Option<Recording>,
    probe: Option<ProbeEmitter>,
    input: [f32; BLOCK_SIZE],
    output: [f32; BLOCK_SIZE],
    scratch: [f32; BLOCK_SIZE],
    fill: usize,
    /// これまでに受け取った入力のサンプル数。
    position: u64,
}

impl Pipeline {
    pub fn new(
        config: ShiftConfig,
        params: Params,
        commands: Consumer<Command>,
        meters: Arc<Meters>,
        monitor: Option<Producer<f32>>,
        send: Option<Producer<f32>>,
    ) -> Self {
        Self {
            processor: Processor::new(config, &params),
            params,
            commands,
            meters,
            monitor: Output {
                ring: monitor,
                enabled: true,
                gain: 1.0,
            },
            send: Output {
                ring: send,
                enabled: true,
                gain: 1.0,
            },
            recording: None,
            probe: None,
            input: [0.0; BLOCK_SIZE],
            output: [0.0; BLOCK_SIZE],
            scratch: [0.0; BLOCK_SIZE],
            fill: 0,
            position: 0,
        }
    }

    /// 信号処理の遅延（サンプル）。
    pub fn processing_latency(&self) -> usize {
        self.processor.latency()
    }

    /// 48kHz・モノラルの入力を渡す。音声のスレッドから呼ぶ（メモリを確保しない）。
    pub fn push_input(&mut self, mut samples: &[f32]) {
        while !samples.is_empty() {
            let n = (BLOCK_SIZE - self.fill).min(samples.len());
            self.input[self.fill..self.fill + n].copy_from_slice(&samples[..n]);
            self.fill += n;
            samples = &samples[n..];
            if self.fill == BLOCK_SIZE {
                self.fill = 0;
                self.process_block();
            }
        }
    }

    fn process_block(&mut self) {
        let started = Instant::now();
        self.handle_commands();
        self.meters.input(&self.input);
        if let Some(p) = self.probe.as_mut() {
            p.forward_input(&self.input, &self.meters);
        }
        self.record_block();

        self.processor.process(&self.input, &mut self.output);
        self.position += BLOCK_SIZE as u64;
        if let Some(p) = self.probe.as_mut() {
            p.replace_output(&mut self.output);
        }

        self.meters.output(&self.output);
        self.monitor
            .push(&self.output, &mut self.scratch, &self.meters);
        self.send
            .push(&self.output, &mut self.scratch, &self.meters);
        self.meters.blocks.fetch_add(1, Ordering::Relaxed);
        self.meters
            .process_time(started.elapsed().as_micros().min(u32::MAX as u128) as u32);
    }

    fn handle_commands(&mut self) {
        while let Ok(cmd) = self.commands.pop() {
            match cmd {
                Command::Params(p) => {
                    self.params = p;
                    self.processor.set_params(&p);
                    if let Some(r) = self.recording.as_mut() {
                        if r.queue.push(RecItem::Params(p)).is_err() {
                            self.meters.record_dropped.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                Command::Monitor { enabled, gain } => {
                    self.monitor.enabled = enabled;
                    self.monitor.gain = gain;
                }
                Command::Send { enabled, gain } => {
                    self.send.enabled = enabled;
                    self.send.gain = gain;
                }
                Command::StartRecording { mut queue, pool } => {
                    self.stop_recording();
                    if queue.push(RecItem::Start(self.params)).is_ok() {
                        self.recording = Some(Recording { queue, pool });
                    }
                }
                Command::StopRecording => self.stop_recording(),
                Command::Probe(queue) => {
                    self.probe = queue.map(ProbeEmitter::new);
                }
            }
        }
    }

    fn record_block(&mut self) {
        let Some(r) = self.recording.as_mut() else {
            return;
        };
        // 入れ物は録音のスレッドが事前に確保して渡してくる。音声のスレッドではメモリを確保しない。
        let Ok(mut buf) = r.pool.pop() else {
            self.meters.record_dropped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        buf.copy_from_slice(&self.input);
        if r.queue.push(RecItem::Block(buf)).is_err() {
            self.meters.record_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn stop_recording(&mut self) {
        if let Some(r) = self.recording.take() {
            let Recording { mut queue, pool } = r;
            // 停止を伝える。録音のスレッドが終わっている（キューが手放された）か、キューが満杯のまま
            // 空かないときはあきらめる（録音のスレッドは停止の印でも終わるため、無限に待たない）。
            let mut item = RecItem::Stop(pool);
            for _ in 0..1000 {
                if queue.is_abandoned() {
                    break;
                }
                match queue.push(item) {
                    Ok(()) => return,
                    Err(rtrb::PushError::Full(back)) => {
                        item = back;
                        std::thread::yield_now();
                    }
                }
            }
        }
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.stop_recording();
    }
}
