//! オーディオデバイスの入出力。
//!
//! Windowsではwasapi-rsでWASAPIを使い、それ以外のOSでは試験用のダミーの入出力を提供する。
//! 第2段階で実装する。

/// この環境で使える入出力の実装の名前。
pub fn backend_name() -> &'static str {
    if cfg!(windows) { "wasapi" } else { "dummy" }
}

#[cfg(test)]
mod tests {
    #[test]
    fn backend_is_known() {
        assert!(matches!(super::backend_name(), "wasapi" | "dummy"));
    }
}
