//! Windowsのexeにマニフェストを埋め込む。
//! comctl32 v6（ビジュアルスタイル）、高DPI対応、管理者権限を求めない（asInvoker）。

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest::embed_manifest(embed_manifest::new_manifest("Scura.CPFVC"))
            .expect("unable to embed manifest file");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
