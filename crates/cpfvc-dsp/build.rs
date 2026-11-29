//! RNNoise（C）とSignalsmith Stretch（C++）をビルドする。
//!
//! RNNoiseは実行時のCPU判定（RTCD）を使わない汎用のC実装でビルドする。
//! CPUによって結果が変わらないようにし、リアルタイムとファイル変換の一致を保つため。

fn main() {
    println!("cargo:rerun-if-env-changed=CPFVC_SKIP_NATIVE");
    // 型の検査だけを行うとき（Linuxから`cargo check --target x86_64-pc-windows-msvc`）は、
    // そのターゲットのCコンパイラがないため、ネイティブのソースのビルドを省く。リンクはできない。
    if std::env::var_os("CPFVC_SKIP_NATIVE").is_some() {
        return;
    }
    let native = std::path::Path::new("native");
    let rnnoise = native.join("rnnoise");
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let msvc = target_env == "msvc";

    let mut c = cc::Build::new();
    c.include(rnnoise.join("include"))
        .include(rnnoise.join("src"))
        .warnings(false);
    for f in [
        "denoise.c",
        "rnn.c",
        "pitch.c",
        "kiss_fft.c",
        "celt_lpc.c",
        "nnet.c",
        "nnet_default.c",
        "parse_lpcnet_weights.c",
        "rnnoise_data.c",
        "rnnoise_tables.c",
    ] {
        c.file(rnnoise.join("src").join(f));
    }
    if msvc {
        c.define("_USE_MATH_DEFINES", None);
        c.flag("/fp:precise");
        // MSVCはx64でも__SSE2__を定義しないため、RNNoiseのx86_arch_macros.hに定義させる。
        // x64ではSSE2が必ず使え、gcc/clangのx86_64と同じコードの経路（vec_avx.hのSSE2版）になる。
        if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
            c.define("OPUS_X86_MAY_HAVE_SSE", None);
            c.define("OPUS_X86_MAY_HAVE_SSE2", None);
        }
    } else {
        c.flag("-ffp-contract=off");
    }
    c.compile("rnnoise");

    let mut cpp = cc::Build::new();
    cpp.cpp(true)
        .include(native.join("signalsmith-stretch"))
        .include(native.join("signalsmith-linear").join("include"))
        .file(native.join("cpfvc_stretch.cpp"))
        .warnings(false);
    if msvc {
        cpp.flag("/std:c++17").flag("/EHsc").flag("/fp:precise");
        cpp.define("_USE_MATH_DEFINES", None);
    } else {
        cpp.flag("-std=c++17").flag("-ffp-contract=off");
    }
    cpp.compile("cpfvc_stretch");

    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=build.rs");
}
