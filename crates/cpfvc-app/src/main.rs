//! CPFVC - Classic Pitch-Formant Voice Changer の本体（画面）。

#![cfg_attr(windows, windows_subsystem = "windows")]

// 画面のない環境（Linux）では使わないが、試験のためにビルドする。
#[cfg_attr(not(windows), allow(dead_code))]
mod core;
#[cfg(windows)]
mod gui;

fn main() {
    #[cfg(windows)]
    gui::run();
    #[cfg(not(windows))]
    eprintln!("CPFVC runs on Windows. On this system, use cpfvc-cli for file conversion.");
}
