//! オーディオデバイスの入出力と、リアルタイムの処理の経路。
//!
//! OSに依存しない部分（処理の経路、クロックのずれの吸収、録音、遅延の測定、レベル）はLinuxでも試験できる。
//! Windowsでは[`wasapi_io`]がWASAPIのデバイスとこれらをつなぐ。

pub mod drift;
pub mod meters;
pub mod pipeline;
pub mod probe;
pub mod recorder;
pub mod wavfile;

#[cfg(windows)]
pub mod wasapi_io;

pub use meters::{MeterSnapshot, Meters};
pub use pipeline::{Command, Pipeline};
pub use recorder::{Recorder, RecordingPaths};

/// この環境で使える入出力の実装の名前。
pub fn backend_name() -> &'static str {
    if cfg!(windows) { "wasapi" } else { "none" }
}
