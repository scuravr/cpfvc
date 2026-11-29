#!/bin/sh
# 頒布物に同梱するTHIRD_PARTY_LICENSES.txtを作る。
#   - Rustの依存: cargo-about（about.tomlとscripts/about.hbs）
#   - 取り込んだC/C++のソース: crates/cpfvc-dsp/native/ のライセンスファイル
# 使い方: sh scripts/third_party_licenses.sh > THIRD_PARTY_LICENSES.txt
set -eu
cd "$(dirname "$0")/.."
N=crates/cpfvc-dsp/native

cat <<'HEAD'
CPFVC - Third-party software licenses / 第三者のソフトウェアのライセンス

CPFVC includes the following third-party software.
CPFVCには、次の第三者のソフトウェアが含まれています。

HEAD

section() {
    printf '================================================================================\n'
    printf '%s\n' "$1"
    printf 'Source: %s\n' "$2"
    printf -- '--------------------------------------------------------------------------------\n'
    cat "$3"
    printf '\n'
}
section "RNNoise v0.2 (BSD-3-Clause), including its model data" \
    "https://github.com/xiph/rnnoise" "$N/rnnoise/COPYING"
section "Signalsmith Stretch (MIT)" \
    "https://github.com/Signalsmith-Audio/signalsmith-stretch" "$N/signalsmith-stretch/LICENSE.txt"
section "Signalsmith Linear (MIT)" \
    "https://github.com/Signalsmith-Audio/linear" "$N/signalsmith-linear/LICENSE.txt"

cargo about generate --fail scripts/about.hbs
