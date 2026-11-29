//! CPFVCの本体（GUI）。第3段階でeframeの画面を実装する。

fn main() {
    println!(
        "CPFVC {} - Classic Pitch-Formant Voice Changer (audio backend: {})",
        env!("CARGO_PKG_VERSION"),
        cpfvc_audio::backend_name()
    );
}
