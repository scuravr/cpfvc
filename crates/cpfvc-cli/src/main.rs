//! WAVの変換と評価のコマンド。第1段階で実装する。

fn main() {
    println!(
        "cpfvc-cli {} (sample rate {} Hz, block {} samples)",
        env!("CARGO_PKG_VERSION"),
        cpfvc_dsp::SAMPLE_RATE,
        cpfvc_dsp::BLOCK_SIZE
    );
}
