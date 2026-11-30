# CPFVC - Classic Pitch-Formant Voice Changer

AIを使わない、ピッチとフォルマントによるWindows用のリアルタイムボイスチェンジャーです（Windows 10/11 64ビット）。

- 単体のexeで動きます。zipを展開するだけで使え、インストーラ、ドライバ、仮想オーディオデバイスは使いません
- 処理: ノイズ除去（RNNoise）→ ピッチシフト → フォルマントシフト（Signalsmith Stretch）
- 変換後の声を聞きながら、ソフト内でWAVに録音できます（変換前の声も別のWAVに保存できます）
- 設定はexeと同じフォルダに保存します。撤去はフォルダの削除だけで済みます

- VRChatやDiscordで使う方法（VB-CABLE）: [docs/vb-cable.md](docs/vb-cable.md)
- 計画: [docs/plan.md](docs/plan.md)

## English

CPFVC is a real-time voice changer for Windows based on classic pitch and formant shifting (no AI). It runs as a single portable exe without drivers or virtual audio devices, and can record the converted voice to WAV while you monitor it.

## License

MIT License. See [LICENSE](LICENSE).

Author: スクラ / scura
