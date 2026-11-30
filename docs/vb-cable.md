# VB-CABLEを使ってVRChatやDiscordに声を送る

CPFVCは仮想マイクを作りません。VRChatやDiscordなど、マイクを選んで使うアプリに変換後の声を送るときは、仮想オーディオケーブルの「VB-CABLE」（VB-Audio、寄付ウェア）を使います。

VB-CABLEは、片方の口（CABLE Input）に流した音を、もう片方の口（CABLE Output）からマイクの音として取り出せるようにするものです。CPFVCの変換後の声を「CABLE Input」に送り、VRChatなどでは「CABLE Output」をマイクとして選びます。

```
マイク → CPFVC ─┬→ モニター: ヘッドホン（自分で聞く）
               └→ 送出: CABLE Input ══ VB-CABLE ══ CABLE Output → VRChat・Discordのマイク
```

OBSで使うだけなら、VB-CABLEは要りません（OBSの「アプリケーション音声キャプチャ」で`cpfvc.exe`を選びます）。

## 1. VB-CABLEを入れる

1. VB-Audioの公式サイト（https://vb-audio.com/Cable/）から、Windows用のVB-CABLEのドライバのパッケージ（zip）をダウンロードします。
2. zipを展開し、`VBCABLE_Setup_x64.exe`を右クリックして「管理者として実行」を選びます。
3. 「Install Driver」を押します。
4. インストールが終わったら、Windowsを再起動します。

再起動のあと、Windowsのサウンドの設定に、再生のデバイス「CABLE Input」と、録音のデバイス「CABLE Output」が増えています。

インストールのあと、Windowsの既定の再生デバイスや既定の録音デバイスが、VB-CABLEに変わっていることがあります。その場合は、「設定」→「システム」→「サウンド」で、既定のデバイスを普段のヘッドホンとマイクに戻してください（VB-CABLEは、CPFVCとVRChatなどの中で選ぶだけで使えます）。

## 2. CPFVCの設定

| 項目 | 選ぶもの |
|---|---|
| 入力 | 使うマイク |
| モニター | 自分で聞くヘッドホン |
| 送出 | CABLE Input |

「開始」を押すと、変換後の声がヘッドホンとCABLE Inputの両方に出ます。

- 「出力」の欄の「送出」のチェックと音量で、VRChatなどに送る声の大きさを調整できます。
- 自分の声を聞かずに送るだけにしたいときは、「モニター: オン」のボタンを押して「モニター: オフ」にします。送出には影響しません。
- モニターと送出には、別のデバイスを選んでください。

## 3. VRChatの設定

VRChatの設定のマイク（Microphone）の項目で、入力のデバイスに「CABLE Output」を選びます。

## 4. Discordの設定

「ユーザー設定」→「音声・ビデオ」の「入力デバイス」で、「CABLE Output」を選びます。

CPFVCでノイズ除去をかけているときは、Discordの側のノイズ抑制と二重にかかります。声が不自然に途切れるときは、どちらか一方だけにしてください。

## 5. 使うときの注意

- CPFVCを止めている間は、CABLE Outputは無音になります。CPFVCを使わないときは、VRChatやDiscordのマイクを普段のマイクに戻してください。
- VB-CABLEは1台のPCに1組だけです。ほかのソフト（VoiceMeeter等）でもVB-CABLEを使っている場合は、取り合いにならないように使い分けてください。
- 遅延は、CPFVCの画面に表示される遅延に、VB-CABLEとVRChatなどの側の遅延が加わります。

## 6. VB-CABLEを外す

1. インストールのときと同じ`VBCABLE_Setup_x64.exe`を、「管理者として実行」で起動します。
2. 「Remove Driver」を押します。
3. Windowsを再起動します。

CPFVCの側で行うことはありません（CPFVCは、VB-CABLEを入れたり外したりしません）。

---

VB-CABLEは、VB-Audioの寄付ウェアです（The origin of VB-CABLE: www.vb-cable.com. VB-CABLE is a donationware, all participations are welcome.）。使い方やライセンスの詳細は、VB-Audioの公式サイトを参照してください。CPFVCはVB-CABLEを同梱していません。
