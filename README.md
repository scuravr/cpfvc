# CPFVC - Classic Pitch-Formant Voice Changer

[日本語](README.md) | [English](README.en.md)

本ソフトは、昔ながらのピッチ・フォルマントによるWindows用のリアルタイムボイスチェンジャーです。

- 対応OS: Windows 11 / Windows 10（64ビット）
- ライセンス: MIT
- 作者: スクラ / scura

## 機能

### ピッチ・フォルマントの調整

ピッチとフォルマントは、%・半音・キーそれぞれの単位で調整可能です。
また、スライダーと数値の直接入力双方に対応しています。

### ノイズリダクション

ピッチ・フォルマント調整の前段でノイズリダクションが可能です。

### 出力・録音

スピーカーやヘッドホン、仮想オーディオデバイスなどへの出力が可能です。
また、本ソフト単体で録音とWAVファイル保存が可能です。

### 設定の保存

終了時の設定は、exeファイルと同じフォルダにあるsettings.jsonに保存されます。
プリセットファイルの任意での保存も可能です。

### 言語設定

日本語と英語に対応しています。

## ダウンロード方法

本ソフトウェアはGitHubとBOOTHで公開しています。

- [GitHub Releases](https://github.com/scuravr/cpfvc/releases)
- [BOOTH](https://scura.booth.pm/items/9264677)

## 導入方法・使用方法

1. zipファイルを保存、解凍します。
2. `cpfvc.exe`を起動します。
3. 「入力」にマイクを、「モニター」にヘッドホンを設定します（モニターは任意にオンオフも可能です）。
4. ピッチとフォルマントを設定します。

### OBSでの使用方法

OBS Studio 28以降の「アプリケーション音声キャプチャ」で`cpfvc.exe`を選択することで、変換後の音声をソースとして使用できます（Windows 10 バージョン2004以降）。
OBSで使用する場合、仮想オーディオデバイスは不要です。

### VRChatなど外部ソフトでの使用

本ソフトウェアは仮想オーディオデバイスを内包していないため、別途、VB-CABLEなどの仮想オーディオデバイスのインストールが必要です。

VB-CABLEを使用する場合の例を以下に示します。

※他のソフトでも同様の方法で使用可能です。

#### 1. VB-CABLEの導入

1. VB-Audioの公式サイト（https://vb-audio.com/Cable/）から、Windows用のVB-CABLEのドライバパッケージ（zip）をダウンロードします。
2. zipファイルを展開し、`VBCABLE_Setup_x64.exe`を管理者として実行しインストールします。
3. インストール後、Windowsを再起動します。
4. 再起動のあと、Windowsのサウンド設定で、再生に「CABLE Input」が、録音に「CABLE Output」が追加されていることを確認します。

※VB-CABLEのインストール後、デフォルトのオーディオ設定がVB-CABLEに置き換わる場合があります。その場合はタスクトレイのスピーカーアイコンをクリックし、出力先を選択することで元に戻すことができます。

導入が完了したら、本ソフトウェアを起動します。

#### 2. CPFVCの設定

以下のように設定します。

* 入力：マイク
* モニター：ヘッドホン
* 送出：CABLE Input

この状態で「開始」をクリックすると、変換された音声がヘッドホンと、仮想オーディオデバイスのCABLE Inputに出力されます。

#### 3. VRChatの設定

VRChatの音声の設定画面を開き、入力デバイスに「CABLE Output」を設定します。

#### ヘッドホンのモニター音声が遅延して聞き取りにくい場合

「開始」ボタンの右隣にある「モニター: オン / モニター: オフ」でモニターの有無を任意に切り替え可能です。

### アンインストール

本ソフトウェアのフォルダをそのまま削除してください。

## 技術

* ピッチ・フォルマント: [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch)
* ノイズリダクション: [RNNoise](https://github.com/xiph/rnnoise) v0.2
* 音声入出力: WASAPI（共有モード）

GUIはWindows標準のものを使用しています。
内部処理は48kHz・モノラルで行っています。
音声変換には0.1秒前後の遅延が発生します（同様のピッチ・フォルマント型ボイスチェンジャーと同程度の遅延が発生します）。

## ソースからビルドする方法

ソースからビルドする場合はRust（stable）と、WindowsではVisual StudioのC++ビルドツールが必要です。

```
cargo build --release -p cpfvc-app
```

上記コマンドを実行すると`target/release/cpfvc.exe`が作成されます。

信号処理部分（`crates/cpfvc-dsp`、`crates/cpfvc-audio`）はOSに依存しないため、Linuxでも使用できます。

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

CPFVCに含まれる第三者のソフトウェア（RNNoise、Signalsmith Stretch、Rustのライブラリ等）のライセンスは、zipの中の`THIRD_PARTY_LICENSES.txt`に記載しています。
`THIRD_PARTY_LICENSES.txt`はリポジトリには含まれておらず、`sh scripts/third_party_licenses.sh`を実行することで作成されます。
