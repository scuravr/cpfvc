//! CPFVCの信号処理の中核。OSに依存しない。
//!
//! 内部の処理は48kHz・モノラル・f32で、[`BLOCK_SIZE`]サンプル単位で行う。
//! 処理の連鎖（ノイズ除去 → ピッチ・フォルマント）は第1段階で実装する。

/// 内部のサンプルレート（Hz）。
pub const SAMPLE_RATE: u32 = 48_000;

/// 内部の固定ブロックの大きさ（サンプル）。RNNoiseのフレーム（10ms）に合わせる。
pub const BLOCK_SIZE: usize = 480;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_is_10ms() {
        assert_eq!(BLOCK_SIZE as u32 * 100, SAMPLE_RATE);
    }
}
