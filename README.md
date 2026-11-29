# CPFVC - Classic Pitch-Formant Voice Changer

AIを使わない、ピッチとフォルマントによるWindows用のリアルタイムボイスチェンジャーです。開発中で、まだ使える状態ではありません。

- 単体のexeで動きます。zipを展開するだけで使え、インストーラ、ドライバ、仮想オーディオデバイスは使いません
- 処理: ノイズ除去（RNNoise）→ ピッチシフト → フォルマントシフト（Signalsmith Stretch）
- 変換後の声を聞きながら、ソフト内でWAVに録音できます（変換前の声も別のWAVに保存できます）
- 設定はexeと同じフォルダに保存します。撤去はフォルダの削除だけで済みます

計画は[docs/plan.md](docs/plan.md)にあります。

## English

CPFVC is a real-time voice changer for Windows based on classic pitch and formant shifting (no AI). It runs as a single portable exe without drivers or virtual audio devices, and can record the converted voice to WAV while you monitor it. Work in progress.

## License

MIT License. See [LICENSE](LICENSE).

Author: スクラ / scura
