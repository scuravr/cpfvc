//! CPFVCのコマンドライン版。WAVの変換、遅延の表示、処理速度の計測を行う。

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use cpfvc_dsp::{Engine, Params, SAMPLE_RATE, ShiftConfig, convert};
use rubato::Resampler;
use rubato::audioadapter_buffers::owned::InterleavedOwned;

const USAGE: &str = "\
Usage:
  cpfvc-cli convert <in.wav> <out.wav> [options]
  cpfvc-cli bench <in.wav> [options]
  cpfvc-cli info [options]
  cpfvc-cli verify <base>                Check that <base>_wet.wav equals the conversion of
                                         <base>_dry.wav with the settings in <base>.json
  cpfvc-cli devices                      (Windows) List audio devices
  cpfvc-cli live [options] [live options] (Windows) Real-time conversion; press Enter to stop
  cpfvc-cli selftest                     (Windows) Guided test that writes a log file
                                         (also runs when started without arguments)

Options:
  --preset <file.json>   Load parameters from a preset file (other options override it)
  --pitch <semitones>    Pitch shift in semitones (fractions are cents, e.g. 10.25)
  --formant <semitones>  Formant shift in semitones
  --no-pitch             Turn pitch shift off
  --no-formant           Turn formant shift off (formants are preserved)
  --pitch-percent <p>    Pitch as a frequency ratio in percent (100 = no change, 178 = +10 semitones)
  --formant-percent <p>  Formant as a frequency ratio in percent
  --voice-f0 <Hz>        Typical pitch of the input voice, used for formant analysis (0 = auto, default 160)
  --tonality <Hz>        Harmonics above this are treated for naturalness (0 = off, default off)
  --no-denoise           Turn noise suppression off
  --strength <0..1>      Noise suppression strength (default 1)
  --block <samples>      Window length of the pitch/formant engine (default 3072)
  --interval <samples>   Window interval of the pitch/formant engine (default block/4)
  --channel <left|right|mix>  Channel to use from a stereo input (default left)
  --format <f32|i24|i16> Output sample format (default f32)
  --write-preset <file>  Also write the effective parameters as a preset file

Live options (Windows):
  --input <n>            Input device number from `devices` (default: Windows default)
  --monitor <n>          Monitor output device number (default: Windows default)
  --send <n>             Additional output device number (default: none)
  --low-latency          Try the low-latency shared mode (IAudioClient3)
  --margin <ms>          Extra output buffering in ms (default 5)
  --record <base>        Record to <base>_wet.wav, <base>_dry.wav and <base>.json
  --probe                Measure the round-trip latency with clicks (hold the headphones to the mic)
  --log <file>           Also write everything shown to a log file
";

#[derive(Clone, Copy)]
enum Channel {
    Left,
    Right,
    Mix,
}

#[derive(Clone, Copy)]
enum Format {
    F32,
    I24,
    I16,
}

struct Options {
    params: Params,
    config: ShiftConfig,
    channel: Channel,
    format: Format,
    write_preset: Option<PathBuf>,
    positional: Vec<String>,
    live: LiveOptions,
}

#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
struct LiveOptions {
    input: Option<usize>,
    monitor: Option<usize>,
    send: Option<usize>,
    low_latency: bool,
    margin_ms: Option<f32>,
    record: Option<PathBuf>,
    probe: bool,
    log: Option<PathBuf>,
}

fn parse(args: &[String]) -> Result<Options> {
    // プリセットを先に読み、ほかのオプションで上書きする。
    let mut params = Params::default();
    if let Some(i) = args.iter().position(|a| a == "--preset") {
        let path = args.get(i + 1).context("--preset needs a file")?;
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
        params = serde_json::from_str(&text).with_context(|| format!("parsing {path}"))?;
    }
    let mut o = Options {
        params,
        config: ShiftConfig::default(),
        channel: Channel::Left,
        format: Format::F32,
        write_preset: None,
        positional: Vec::new(),
        live: LiveOptions::default(),
    };
    let mut block: Option<usize> = None;
    let mut interval: Option<usize> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| -> Result<String> {
            it.next()
                .cloned()
                .with_context(|| format!("{name} needs a value"))
        };
        match a.as_str() {
            "--preset" => {
                value("--preset")?;
            }
            "--pitch" => {
                o.params.pitch.semitones = value(a)?.parse()?;
                o.params.pitch.enabled = true;
            }
            "--formant" => {
                o.params.formant.semitones = value(a)?.parse()?;
                o.params.formant.enabled = true;
            }
            "--pitch-percent" => {
                o.params.pitch.semitones = percent_to_semitones(value(a)?.parse()?)?;
                o.params.pitch.enabled = true;
            }
            "--formant-percent" => {
                o.params.formant.semitones = percent_to_semitones(value(a)?.parse()?)?;
                o.params.formant.enabled = true;
            }
            "--voice-f0" => o.params.voice.f0_hz = value(a)?.parse()?,
            "--tonality" => o.params.voice.tonality_limit_hz = value(a)?.parse()?,
            "--no-pitch" => o.params.pitch.enabled = false,
            "--no-formant" => o.params.formant.enabled = false,
            "--no-denoise" => o.params.denoise.enabled = false,
            "--strength" => o.params.denoise.strength = value(a)?.parse()?,
            "--block" => block = Some(value(a)?.parse()?),
            "--interval" => interval = Some(value(a)?.parse()?),
            "--channel" => {
                o.channel = match value(a)?.as_str() {
                    "left" => Channel::Left,
                    "right" => Channel::Right,
                    "mix" => Channel::Mix,
                    v => bail!("unknown channel: {v}"),
                }
            }
            "--format" => {
                o.format = match value(a)?.as_str() {
                    "f32" => Format::F32,
                    "i24" => Format::I24,
                    "i16" => Format::I16,
                    v => bail!("unknown format: {v}"),
                }
            }
            "--write-preset" => o.write_preset = Some(value(a)?.into()),
            "--input" => o.live.input = Some(value(a)?.parse()?),
            "--monitor" => o.live.monitor = Some(value(a)?.parse()?),
            "--send" => o.live.send = Some(value(a)?.parse()?),
            "--low-latency" => o.live.low_latency = true,
            "--margin" => o.live.margin_ms = Some(value(a)?.parse()?),
            "--record" => o.live.record = Some(value(a)?.into()),
            "--probe" => o.live.probe = true,
            "--log" => o.live.log = Some(value(a)?.into()),
            "-h" | "--help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            s if s.starts_with("--") => bail!("unknown option: {s}"),
            s => o.positional.push(s.to_string()),
        }
    }
    let block = block.unwrap_or(o.config.block);
    o.config = ShiftConfig {
        block,
        interval: interval.unwrap_or(block / 4),
    };
    if block < 64 || o.config.interval < 16 || o.config.interval > block {
        bail!("invalid --block/--interval");
    }
    o.params = o.params.sanitized();
    Ok(o)
}

fn percent_to_semitones(percent: f32) -> Result<f32> {
    if percent.is_nan() || percent <= 0.0 {
        bail!("percent must be positive");
    }
    Ok(cpfvc_dsp::params::ratio_to_semitones(percent / 100.0))
}

/// WAVを読み、指定のチャンネルを取り出して48kHzのモノラルにする。
fn read_wav(path: &Path, channel: Channel) -> Result<Vec<f32>> {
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
            (_, 1) => f[0],
            (Channel::Left, _) => f[0],
            (Channel::Right, _) => f[1],
            (Channel::Mix, _) => f.iter().sum::<f32>() / channels as f32,
        })
        .collect();
    if spec.sample_rate == SAMPLE_RATE {
        return Ok(mono);
    }
    eprintln!("resampling {} Hz -> {SAMPLE_RATE} Hz", spec.sample_rate);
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

fn write_wav(path: &Path, samples: &[f32], format: Format) -> Result<()> {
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
    if clipped > 0 {
        eprintln!("warning: {clipped} samples exceeded full scale");
    }
    Ok(())
}

fn describe(o: &Options) -> String {
    let p = &o.params;
    let onoff = |b: bool| if b { "on" } else { "off" };
    format!(
        "denoise {} (strength {:.2}), pitch {} ({:+.2} st), formant {} ({:+.2} st), voice f0 {}, tonality {} Hz, block {}",
        onoff(p.denoise.enabled),
        p.denoise.strength,
        onoff(p.pitch.enabled),
        p.pitch.semitones,
        onoff(p.formant.enabled),
        p.formant.semitones,
        if p.voice.f0_hz > 0.0 {
            format!("{:.0} Hz", p.voice.f0_hz)
        } else {
            "auto".into()
        },
        p.voice.tonality_limit_hz,
        o.config.block
    )
}

fn print_latency(o: &Options) {
    let latency = Engine::new(o.config, &o.params).latency();
    eprintln!(
        "latency: {latency} samples ({:.1} ms) = block framing 480 + denoise 960 + pitch/formant {}",
        latency as f64 * 1000.0 / SAMPLE_RATE as f64,
        latency - 480 - 960
    );
}

/// 録音の確認。変換前の録音を、録音したときの設定でファイル変換し、変換後の録音と比べる。
fn verify(base: &Path) -> Result<String> {
    let with = |suffix: &str| {
        let mut p = base.as_os_str().to_owned();
        p.push(suffix);
        PathBuf::from(p)
    };
    let json = std::fs::read_to_string(with(".json"))
        .with_context(|| format!("reading {}", with(".json").display()))?;
    let params: Params = serde_json::from_str(&json)?;
    let dry = read_wav(&with("_dry.wav"), Channel::Left)?;
    let wet = read_wav(&with("_wet.wav"), Channel::Left)?;
    let started = Instant::now();
    let offline = convert(ShiftConfig::default(), &params, &dry);
    let elapsed = started.elapsed().as_secs_f64();
    if wet.len() != offline.len() {
        return Ok(format!(
            "NOT IDENTICAL: length differs (recorded {}, converted {})",
            wet.len(),
            offline.len()
        ));
    }
    let differing = wet.iter().zip(&offline).filter(|(a, b)| a != b).count();
    let seconds = dry.len() as f64 / SAMPLE_RATE as f64;
    if differing == 0 {
        Ok(format!(
            "IDENTICAL: {seconds:.1} s, all samples match (converted in {elapsed:.1} s)"
        ))
    } else {
        let err: f64 = wet
            .iter()
            .zip(&offline)
            .map(|(a, b)| ((a - b) as f64).powi(2))
            .sum();
        let sig: f64 = wet.iter().map(|a| (*a as f64).powi(2)).sum();
        Ok(format!(
            "NOT IDENTICAL: {differing} of {} samples differ, residual {:.1} dB below the signal",
            wet.len(),
            10.0 * (sig / err.max(1e-30)).log10()
        ))
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().cloned() else {
        // 引数なし（エクスプローラーからダブルクリック）では、Windowsでは対話形式の試験を行う。
        #[cfg(windows)]
        return live::selftest();
        #[cfg(not(windows))]
        {
            print!("{USAGE}");
            return Ok(());
        }
    };
    let o = parse(&args[1..])?;
    if let Some(path) = &o.write_preset {
        std::fs::write(path, serde_json::to_string_pretty(&o.params)? + "\n")?;
    }
    match (command.as_str(), o.positional.as_slice()) {
        ("convert", [input, output]) => {
            eprintln!("{}", describe(&o));
            print_latency(&o);
            let samples = read_wav(Path::new(input), o.channel)?;
            let start = Instant::now();
            let out = convert(o.config, &o.params, &samples);
            let elapsed = start.elapsed().as_secs_f64();
            let duration = samples.len() as f64 / SAMPLE_RATE as f64;
            eprintln!(
                "processed {duration:.2} s in {elapsed:.2} s (real-time factor {:.3})",
                elapsed / duration
            );
            write_wav(Path::new(output), &out, o.format)?;
        }
        ("bench", [input]) => {
            eprintln!("{}", describe(&o));
            let samples = read_wav(Path::new(input), o.channel)?;
            let duration = samples.len() as f64 / SAMPLE_RATE as f64;
            // リアルタイムと同じく、10msずつ渡して1回あたりの最大時間も測る。
            let mut engine = Engine::new(o.config, &o.params);
            let mut out = vec![0.0; 480];
            let mut worst = 0.0f64;
            let start = Instant::now();
            for chunk in samples.chunks(480) {
                let t = Instant::now();
                engine.process(chunk, &mut out[..chunk.len()]);
                worst = worst.max(t.elapsed().as_secs_f64());
            }
            let elapsed = start.elapsed().as_secs_f64();
            println!(
                "real-time factor {:.3} (1 core), worst 10 ms block took {:.2} ms",
                elapsed / duration,
                worst * 1000.0
            );
        }
        ("info", []) => {
            eprintln!("{}", describe(&o));
            print_latency(&o);
        }
        ("verify", [base]) => println!("{}", verify(Path::new(base))?),
        ("devices", []) => live::devices()?,
        ("live", []) => live::run(&o)?,
        ("selftest", []) => live::selftest()?,
        _ => {
            print!("{USAGE}");
            bail!("invalid arguments");
        }
    }
    Ok(())
}

#[cfg(not(windows))]
mod live {
    use anyhow::{Result, bail};

    pub fn devices() -> Result<()> {
        bail!("`devices` is only available on Windows")
    }

    pub fn run(_: &super::Options) -> Result<()> {
        bail!("`live` is only available on Windows")
    }

    pub fn selftest() -> Result<()> {
        bail!("`selftest` is only available on Windows")
    }
}

#[cfg(windows)]
mod live;
