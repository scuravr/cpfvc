//! Windowsのexeに、マニフェストとバージョン情報を埋め込む。
//! - マニフェスト: comctl32 v6（ビジュアルスタイル）、高DPI対応、管理者権限を求めない（asInvoker）
//! - バージョン情報: エクスプローラーのプロパティの「詳細」に、製品名、作者、著作権を表示する
//! - アイコン: assets/cpfvc.ico（assets/icon.pngから作った複数の大きさ入りのICO）をリソースの1番にする

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/cpfvc.ico");
    println!("cargo:rerun-if-env-changed=CPFVC_SKIP_NATIVE");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    embed_manifest::embed_manifest(embed_manifest::new_manifest("Scura.CPFVC"))
        .expect("unable to embed manifest file");
    // Linuxからの型の検査ではリソースコンパイラがないため、バージョン情報は省く。
    if std::env::var_os("CPFVC_SKIP_NATIVE").is_some() {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/cpfvc.ico")
        .set("ProductName", "CPFVC")
        .set(
            "FileDescription",
            "CPFVC - Classic Pitch-Formant Voice Changer",
        )
        .set("CompanyName", "scura")
        .set("LegalCopyright", "Copyright (c) 2026 scura (MIT License)")
        .set("OriginalFilename", "cpfvc.exe")
        .set("InternalName", "cpfvc");
    res.compile().expect("unable to embed version information");
}
