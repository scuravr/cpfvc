# CPFVC - Classic Pitch-Formant Voice Changer

AIを使わない、ピッチとフォルマントによるWindows用のリアルタイムボイスチェンジャーです。

- 対応OS: Windows 10 / Windows 11（64ビット）
- ライセンス: MIT
- 作者: スクラ / scura

## 特徴

- ノイズ除去 → ピッチ → フォルマントの順に処理します。それぞれオン・オフできます
- ピッチとフォルマントは、%・半音・キーのどれでも指定できます
- 変換後の声をヘッドホンで聞きながら、ソフトの中でWAVに録音できます
- WAVファイルを読み込んで、現在の設定で変換できます
- 設定に名前を付けて、プリセットとして保存できます
- 表示は日本語と英語に対応しています
- インストールは不要です。zipを展開して`cpfvc.exe`を起動するだけで使えます。ドライバ、仮想オーディオデバイス、常駐するプログラムは入れません
- 設定は`cpfvc.exe`と同じフォルダーに保存し、レジストリには書き込みません。使わなくなったら、フォルダーを削除するだけです

## ダウンロード

- [GitHub Releases](https://github.com/scuravr/cpfvc/releases)
- [BOOTH](https://scura.booth.pm/)

## 使い方

1. zipを、書き込みのできるフォルダーに展開します。
2. `cpfvc.exe`を起動します。「WindowsによってPCが保護されました」と表示された場合は、「詳細情報」→「実行」を選びます（コード署名をしていないため表示されます）。
3. 「入力」にマイク、「モニター」にヘッドホンを選び、「開始」を押します。
4. 「ピッチ」と「フォルマント」を調整します。

くわしい説明は、zipの中の`README_ja.txt`にあります。

### OBSで使う

OBS Studio 28以降の「アプリケーション音声キャプチャ」で`cpfvc.exe`を選ぶと、変換後の声を取り込めます（Windows 10 バージョン2004以降）。仮想オーディオデバイスは要りません。

### VRChat、Discordなどで使う

CPFVCは仮想マイクを作りません。VB-CABLEなどの仮想オーディオケーブルを自分で入れて、CPFVCの「送出」にその入力側を、VRChatなどのマイクに出力側を選びます。手順は[docs/vb-cable.md](docs/vb-cable.md)にあります。

## 仕組み

| 処理 | 使っているもの |
|---|---|
| ノイズ除去 | [RNNoise](https://github.com/xiph/rnnoise) v0.2 |
| ピッチ・フォルマント | [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch) |
| 音声の入出力 | WASAPI（共有モード） |
| 画面 | Windows標準のコントロール（[winsafe](https://github.com/rodrigocfd/winsafe)） |

内部の処理は48kHz・モノラルで行います。変換の方式上、声が出力されるまでに0.1秒前後の遅延があります（画面の下に計算値を表示します）。ピッチを大きく上げると、声質によっては機械的な響きが出ます。

## ソースからビルドする

Rust（stable）と、WindowsではVisual StudioのC++ビルドツールが必要です。

```
cargo build --release -p cpfvc-app
```

`target/release/cpfvc.exe`ができます。

信号処理の部分（`crates/cpfvc-dsp`、`crates/cpfvc-audio`）はOSに依存せず、Linuxでも試験できます。

```
cargo test --workspace
```

| フォルダー | 内容 |
|---|---|
| `crates/cpfvc-dsp` | 信号処理の中核（RNNoiseとSignalsmith Stretchを含む） |
| `crates/cpfvc-audio` | リアルタイムの処理の経路、録音、WASAPIの入出力 |
| `crates/cpfvc-app` | 画面のある本体（`cpfvc.exe`） |
| `crates/cpfvc-cli` | WAVの変換や動作の試験に使うコマンド（開発用） |
| `eval` | ピッチとフォルマントの変換を数値で確かめるスクリプト（開発用） |

## ライセンス

MIT License（[LICENSE](LICENSE)）。

CPFVCに含まれる第三者のソフトウェア（RNNoise、Signalsmith Stretch、Rustのライブラリ等）のライセンスは、zipの中の`THIRD_PARTY_LICENSES.txt`にあります。ソースからは`sh scripts/third_party_licenses.sh`で作れます。

## English

CPFVC is a real-time voice changer for Windows 10/11 (64-bit) based on classic pitch and formant shifting, without AI.

- Chain: noise suppression (RNNoise) → pitch → formant (Signalsmith Stretch), each can be turned on or off
- Pitch and formant can be set in percent, semitones or keys
- Record the converted voice to WAV inside the app while monitoring it, and convert WAV files with the current settings
- Portable: extract the zip and run `cpfvc.exe`. No installer, drivers or virtual audio devices; settings are stored next to the exe and nothing is written to the registry
- Japanese and English UI

Download it from [GitHub Releases](https://github.com/scuravr/cpfvc/releases) or [BOOTH](https://scura.booth.pm/). See `README_en.txt` in the zip for details.

For OBS, use "Application Audio Capture" (OBS Studio 28 or later) and select `cpfvc.exe`. For VRChat or Discord, CPFVC does not create a virtual microphone; use a virtual audio cable such as VB-CABLE that you install yourself.

Licensed under the MIT License. See [LICENSE](LICENSE).
