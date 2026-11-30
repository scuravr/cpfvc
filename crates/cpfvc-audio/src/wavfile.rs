//! WAVファイルの読み書き。読むときは、指定のチャンネルを取り出して48kHzのモノラルにする。

use std::path::Path;

use anyhow::{Context, Result};
use cpfvc_dsp::SAMPLE_RATE;
use rubato::Resampler;
use rubato::audioadapter_buffers::owned::InterleavedOwned;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Left,
    Right,
    Mix,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    F32,
    I24,
    I16,
}

/// WAVを読み、指定のチャンネルを取り出して48kHzのモノラルにする。
pub fn read_mono_48k(path: &Path, channel: Channel) -> Result<Vec<f32>> {
    let mut reader =
        hound::WavReader::open(path).with_context(|| format!("opening {}", path.display()))?;
    let spec = reader.spec();
    let channels = spec.channels as usize;
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<Result<_, _>>()?
        }
    };
    let mono: Vec<f32> = interleaved
        .chunks_exact(channels)
        .map(|f| match (channel, channels) {
            (_, 1) | (Channel::Left, _) => f[0],
            (Channel::Right, _) => f[1],
            (Channel::Mix, _) => f.iter().sum::<f32>() / channels as f32,
        })
        .collect();
    if spec.sample_rate == SAMPLE_RATE {
        return Ok(mono);
    }
    let mut resampler = rubato::Fft::<f32>::new(
        spec.sample_rate as usize,
        SAMPLE_RATE as usize,
        1024,
        1,
        rubato::FixedSync::Input,
    )?;
    let len = mono.len();
    let input = InterleavedOwned::new_from(mono, 1, len)?;
    let out = resampler.process_all(&input, len, None)?;
    Ok(out.take_data())
}

/// 48kHzのモノラルのWAVを書く。戻り値は、フルスケールを超えたサンプルの数。
pub fn write_mono_48k(path: &Path, samples: &[f32], format: Format) -> Result<usize> {
    let (bits, sample_format) = match format {
        Format::F32 => (32, hound::SampleFormat::Float),
        Format::I24 => (24, hound::SampleFormat::Int),
        Format::I16 => (16, hound::SampleFormat::Int),
    };
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: bits,
        sample_format,
    };
    let mut w = hound::WavWriter::create(path, spec)
        .with_context(|| format!("creating {}", path.display()))?;
    let mut clipped = 0usize;
    for &s in samples {
        if s.abs() > 1.0 {
            clipped += 1;
        }
        match format {
            Format::F32 => w.write_sample(s)?,
            Format::I24 => w.write_sample((s.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32)?,
            Format::I16 => w.write_sample((s.clamp(-1.0, 1.0) * 32_767.0).round() as i16)?,
        }
    }
    w.finalize()?;
    Ok(clipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, rate: u32, channels: u16, frames: usize) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..frames {
            for c in 0..channels {
                w.write_sample(if c == 0 { 8192i16 } else { -(i as i16 % 100) })
                    .unwrap();
            }
        }
        w.finalize().unwrap();
    }

    /// 変換のスレッドでのpanicはアプリ全体を止めるので、空や短いファイルでもエラーか空の結果で戻ること。
    #[test]
    fn empty_and_short_files_do_not_panic() {
        let dir = tempfile::tempdir().unwrap();
        for (rate, frames) in [
            (48_000, 0),
            (44_100, 0),
            (44_100, 1),
            (44_100, 500),
            (8_000, 3),
        ] {
            let p = dir.path().join(format!("{rate}-{frames}.wav"));
            write(&p, rate, 2, frames);
            for ch in [Channel::Left, Channel::Right, Channel::Mix] {
                if let Ok(v) = read_mono_48k(&p, ch) {
                    assert!(v.iter().all(|s| s.is_finite()), "{rate} {frames}");
                    if rate == 48_000 {
                        assert_eq!(v.len(), frames);
                    }
                }
            }
        }
    }

    #[test]
    fn picks_the_requested_channel() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("stereo.wav");
        write(&p, 48_000, 2, 10);
        let left = read_mono_48k(&p, Channel::Left).unwrap();
        assert!(left.iter().all(|&v| (v - 0.25).abs() < 1e-6));
        let right = read_mono_48k(&p, Channel::Right).unwrap();
        assert!((right[5] + 5.0 / 32768.0).abs() < 1e-6);
    }
}
