<p align="center">
  <img src="docs/images/readme/icon.png" alt="" width="128" height="128"><br>
  <img src="docs/images/readme/logo.png" alt="MoonLens" width="429">
</p>

<p align="center">
  <b>画面の文字・端末の音声・ファイルを、端末内で即時翻訳</b>
</p>

<p align="center">
  <a href="https://github.com/c-ardinal/MoonLens/releases"><img alt="最新版" src="https://img.shields.io/github/v/release/c-ardinal/MoonLens?include_prereleases&style=for-the-badge&label=%E6%9C%80%E6%96%B0%E7%89%88&labelColor=1a140c&color=f2a93b"></a>
  <img alt="Windows | macOS | Linux" src="https://img.shields.io/badge/Windows%20%7C%20macOS%20%7C%20Linux-f2a93b?style=for-the-badge&labelColor=1a140c">
  <br>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/License-MIT-f2a93b?style=for-the-badge&labelColor=1a140c"></a>
</p>

<p align="center">
  日本語 ・ <a href="README.en.md">English</a>
</p>

---

<!-- 紹介動画：GitHub の添付機能で登録した URL を記載（README 内で再生） -->

<p align="center">
  <img src="docs/images/readme/home.ja.png" alt="MoonLens のホーム画面" width="800">
</p>

## 特長

|                      |                                                                                                      |
| -------------------- | ---------------------------------------------------------------------------------------------------- |
| **完全ローカル**     | 文字認識・音声認識・翻訳を全て端末内で完結。画像・文章・音声の外部送信なし。通信はモデル取得時のみ。 |
| **無料**             | 全機能を無料で提供。アカウント登録も不要。                                                           |
| **CPU / GPU 両対応** | CPUでも動作。GPU利用時はより高速に。                                                                 |
| **いつでもすぐに**   | 任意のショートカットキーで各翻訳機能を即時起動。タスクトレイへ常駐。                                 |

## 機能

### ウィンドウ翻訳

翻訳ウィンドウを画面上へ配置するとウィンドウ背面の文字を常時読取・翻訳し、原文の位置へ訳文を表示。

- ウィンドウは複数・任意サイズ・任意位置へ配置可能。範囲の翻訳は配置と寸法の調整、全画面の翻訳は最大化で実現。
- 字幕・チャット等の文字の変化へ自動追従。
- 重畳・ルビ・吹出し・外部ウィンドウを選択可能。
- 透過モード（クリックは背面のアプリへ）と操作モード（訳文の選択・コピー）を搭載。
- 他アプリのウィンドウへ吸着し、移動・サイズ変更へ追従。
- 縦書きの文字にも対応。
- 表示中の文章の内容説明・要約。
- ウィンドウの配置を「配置セット」として保存・復元可能。

### 音声翻訳

動画・配信・通話の音声を認識し、訳文を字幕で表示。

- 端末全体またはアプリを個別に指定して翻訳可能。
- 対話モードではマイクの発話から言語判定して双方向に翻訳。
- 訳文を OS の音声合成で読上げ。

### ファイル翻訳

ファイルの種別で処理を自動選択。複数ファイルの一括処理にも対応。

| 種別       | 処理                                                                                                   |
| ---------- | ------------------------------------------------------------------------------------------------------ |
| 画像       | 文字を認識・翻訳。                                                                                     |
| PDF        | ページ単位で翻訳（文字情報の有る PDF は文字認識を省略）。                                              |
| 動画・音声 | 音声を認識・翻訳し、字幕を SRT・テキストで保存可能。字幕の同期再生および字幕の焼込にも対応（要ffmpeg） |

<img src="docs/images/readme/file-image.ja.png" alt="ファイル翻訳（画像）">

### テキスト翻訳

入力した文章を即時翻訳。用語集・文脈指定に対応。
原文と訳文の語句の対応をマウス位置で強調表示。
用語集は全機能で共通利用。特定アプリ専用の用語集も登録可能。

<img src="docs/images/readme/text.ja.png" alt="テキスト翻訳">

## OS 別の対応状況

✅ 対応　⚠️ 条件付き　— 非対応

| 分類           | 機能                                                 | Windows      |       macOS        |          Linux          |
| :------------- | ---------------------------------------------------- | ------------ | :----------------: | :---------------------: |
| ウィンドウ翻訳 | OCR翻訳                                              | ✅           |         ✅         |           ✅            |
| ウィンドウ翻訳 | UI上の文字の直接取得による高速化                     | ✅           |         —          |            —            |
| ウィンドウ翻訳 | アプリウィンドウ吸着                                 | ✅           |         ✅         |       ⚠️ X11 のみ       |
| ウィンドウ翻訳 | 配信用ウィンドウ（吸着先と訳文の合成）               | ✅           |         —          |            —            |
| ウィンドウ翻訳 | 複数ウィンドウの同時配置                             | ✅           |         ✅         |           ✅            |
| ウィンドウ翻訳 | 表示方式切替（重畳・ルビ・吹出し・外部）             | ✅           |         ✅         |           ✅            |
| ウィンドウ翻訳 | クリック透過・操作モード                             | ✅           |         ✅         |           ✅            |
| ウィンドウ翻訳 | 位置固定・タイトルバー自動非表示                     | ✅           |         ✅         |           ✅            |
| ウィンドウ翻訳 | 内容説明・要約                                       | ✅           |         ✅         |           ✅            |
| ウィンドウ翻訳 | 配置セット（アプリ単位の自動復元）                   | ✅           |         ✅         |       ⚠️ X11 のみ       |
| ウィンドウ翻訳 | スクリーンショット・録画からの除外                   | ✅ 切替可    |    ⚠️ 常時除外     |            —            |
| 音声翻訳       | 端末全体の音声に対する翻訳                           | ✅           | ⚠️ 要:仮想音声装置 |           ✅            |
| 音声翻訳       | アプリごとの音声に対する翻訳                         | ✅           |         —          |            —            |
| 音声翻訳       | マイク・対面会話                                     | ✅           |         ✅         |           ✅            |
| 音声翻訳       | 録音デバイスの選択                                   | ✅           |         ✅         |           ✅            |
| 音声翻訳       | 字幕の履歴保存・SRT 出力                             | ✅           |         ✅         |           ✅            |
| ファイル翻訳   | 画像・PDF・動画・音声の翻訳                          | ✅           |         ✅         |           ✅            |
| ファイル翻訳   | 字幕の焼込                                           | ⚠️ 要:ffmpeg |    ⚠️ 要:ffmpeg    |      ⚠️ 要:ffmpeg       |
| ファイル翻訳   | 動画の字幕付き再生                                   | ✅           |         ✅         |           ✅            |
| テキスト翻訳   | 文章の翻訳                                           | ✅           |         ✅         |           ✅            |
| 共通           | 履歴                                                 | ✅           |         ✅         |           ✅            |
| 共通           | 翻訳の GPU 実行                                      | ✅ Vulkan    |      ✅ Metal      |        ✅ Vulkan        |
| 共通           | 文字認識の GPU 実行                                  | ✅ DirectML  |         —          |            —            |
| 共通           | 追加操作（マウスボタン・ダブルタップ・ゲームパッド） | ✅           |         —          |            —            |
| 共通           | 用語集                                               | ✅           |         ✅         |           ✅            |
| 共通           | アプリ別用語集（吸着先アプリで自動切替）             | ✅           |         ✅         |       ⚠️ X11 のみ       |
| 共通           | 全体ショートカット                                   | ✅           |         ✅         |       ⚠️ X11 のみ       |
| 共通           | 自動起動・トレイ常駐                                 | ✅           |         ✅         |           ✅            |
| 共通           | 表示言語（日本語・英語）                             | ✅           |         ✅         |           ✅            |
| 共通           | 原文↔訳文の語句対応表示                              | ✅           |         ✅         |           ✅            |
| 共通           | 訳文の読上                                           | ✅           |         ✅         | ⚠️ 要:speech-dispatcher |

- macOS の端末全体の音声取得には、BlackHole 等の仮想音声装置の導入が必要。
- Linux の Wayland 環境では、ウィンドウの吸着等に X11（XWayland）が必要。

## 導入

[Releases](https://github.com/c-ardinal/MoonLens/releases) から OS 対応のファイルを取得。

| OS                              | ファイル                         | 備考                                                                                                                                                                                                 |
| ------------------------------- | -------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Windows 10 / 11（x64）          | `MoonLens_<版>_x64-portable.zip` | インストール不要。任意の場所へ展開し `MoonLens.exe` を実行。未署名のため SmartScreen を表示（「詳細情報 → 実行」で起動）。WebView2 ランタイムが必要（Windows 11 は標準搭載、未導入時は起動時に案内） |
| macOS 11 以降（Apple シリコン） | `MoonLens_<版>_aarch64.dmg`      | 未署名。初回は「システム設定 → プライバシーとセキュリティ → このまま開く」。画面収録・マイク・アクセシビリティの許可が必要                                                                           |
| Linux（x64）                    | `.AppImage` / `.deb` / `.rpm`    | AppImage は `chmod +x` 後に実行。Wayland ではポータル経由で画面取得                                                                                                                                  |

### 初回起動

1. 起動時にホーム画面を表示（タスクトレイにも常駐。`--hidden` 指定時はトレイのみ）。
2. 初期設定で端末の性能に適したモデルを選択・取得。既定の翻訳モデルは PLaMo 3 Translate 2B（約 1.8 GB）。
   取得は中断・再開可能。
3. `Ctrl+Shift+Space`（macOS は `⌘⇧Space`）でマウス位置へウィンドウ翻訳のウィンドウを表示。
   ウィンドウを翻訳対象へ移動・サイズ変更すると、背面の文字を常時翻訳。

### 主なショートカット

設定画面で変更可能。macOS は `Ctrl` が `⌘`。

| 操作                                          | キー               |
| --------------------------------------------- | ------------------ |
| ウィンドウ翻訳（ウィンドウの追加）            | `Ctrl+Shift+Space` |
| ウィンドウ翻訳 表示／全終了                   | `Ctrl+Shift+P`     |
| ウィンドウ翻訳 透過／操作（全ウィンドウ）     | `Ctrl+Shift+E`     |
| ウィンドウ翻訳 一時停止／再開（全ウィンドウ） | `Ctrl+Shift+X`     |
| ウィンドウ翻訳 原文表示（押下中のみ）         | `Ctrl+Shift+O`     |
| 音声翻訳                                      | `Ctrl+Shift+S`     |
| 音声翻訳 透過／操作（全ウィンドウ）           | `Ctrl+Shift+Y`     |
| タイトルバーの自動非表示                      | `Ctrl+Shift+F`     |
| 履歴                                          | `Ctrl+Shift+H`     |
| コマンドパレット                              | `Ctrl+K`           |

### 更新

Windows：アプリ終了後、展開済みフォルダーを新バージョンと入れ替え。設定・履歴・モデルは本体とは別の場所に保存しています。

### 削除

Windows：アプリ終了後、展開済みフォルダーを削除（レジストリは不使用）。Linux／macOS：OS の標準手順で削除。
全 OS で次のフォルダーが残存するため、不要なら手動で削除。実パスと使用容量は設定画面の「データ」に表示
（詳細は [docs/lifecycle.md](docs/lifecycle.md)）。

- Windows：`%APPDATA%\io.moonlens.app\`、`%LOCALAPPDATA%\io.moonlens.app\`
- macOS：`~/Library/Application Support/io.moonlens.app/`
- Linux：`~/.config/io.moonlens.app/`、`~/.local/share/io.moonlens.app/`

## 翻訳モデル

| 用途         | モデル            | 備考                                                         |
| ------------ | ----------------- | ------------------------------------------------------------ |
| 翻訳（既定） | PLaMo 3 Translate | 0.8B, 2B, 8Bを選択可能                                       |
| 翻訳         | Hy-MT3 1.8B       | 登録不要で業務利用可能                                       |
| 翻訳         | Gemma 4           | E2B, E4Bを選択可能                                           |
| 説明・要約   | Gemma 4           | E2B, E4Bを選択可能                                           |
| 文字認識     | PP-OCRv6 small    | -                                                            |
| 文字認識     | PP-OCRv5 mobile   | 韓国語・キリル文字等、v6非対応文字の認識モデルを任意追加可能 |
| 音声認識     | Whisper           | large-v3-turbo, small を選択可能                             |

PLaMo の業務利用は開発元への事前登録が必要となるケースが有ります。
PLaMoのライセンス文（[PLaMo Community License](https://plamo.preferredai.jp/info/plamo-community-license-en)）をご確認の上で利用して下さい。

## ライセンス

MoonLens 本体は [MIT License](LICENSE)です。

同梱ライブラリ（Rust crate、npm パッケージ、llama.cpp）のライセンス全文は、リリース単位で
`THIRD_PARTY_LICENSES.html` として配布物に同梱しています。
同梱書体 DotGothic16 は SIL Open Font License 1.1（全文：`static/fonts/DotGothic16-OFL.txt`）。

アプリが取得するモデルは各ライセンスに準拠。

| モデル                           | ライセンス                                                                              |
| -------------------------------- | --------------------------------------------------------------------------------------- |
| PLaMo 3 Translate 2B / 0.8B / 8B | [PLaMo Community License](https://plamo.preferredai.jp/info/plamo-community-license-en) |
| Hy-MT3 1.8B                      | [Apache-2.0](https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/blob/main/LICENSE.txt)     |
| Gemma 4 E4B / E2B                | [Apache-2.0](https://ai.google.dev/gemma/apache_2)                                      |
| PP-OCRv6 small、PP-OCRv5 mobile  | [Apache-2.0](https://github.com/PaddlePaddle/PaddleOCR/blob/main/LICENSE)               |

文字認識の高速実行部品として、ONNX Runtime（[MIT](https://github.com/microsoft/onnxruntime/blob/main/LICENSE)）の公式配布物を取得（Windows 版は [DirectML](https://github.com/microsoft/DirectML/blob/master/LICENSE) を同梱）。

## 開発者向け

構成・設定の仕組み・ビルド手順は [docs/development.md](docs/development.md) を参照。

---

<p align="center">Built with PLaMo.</p>
