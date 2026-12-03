# 開発者向け情報

MoonLens の構成・設定の仕組み・ビルド手順の一覧。利用方法は [README](../README.md) を参照。

## スタック

- **アプリシェル**: Tauri 2.x (Rust)
- **UI**: Svelte 5 (runes) + Vite + Tailwind CSS v4
- **OCR**: PP-OCRv6 small（日中英）を既定とし、韓国語・キリル文字・アラビア文字・タイ語・デーヴァナーガリー・タミル語・テルグ語は認識モデルを任意追加。実行構成は環境別に自動選択（Windows は DirectML による GPU 実行、または ONNX Runtime の CPU 実行のうち実測で高速な構成。Linux・macOS は ONNX Runtime の CPU 実行。ONNX Runtime 未取得時は `rten`）。ラテン文字専用の [`ocrs`](https://github.com/robertknight/ocrs) をフォールバックに使う（追加の OCR エンジンはプラグインで差し替え可）
- **QR**: `rqrr` crate
- **翻訳 (local)**: 内蔵 llama.cpp（`llama-cpp-2`、静的リンク）で GGUF を実行。GPU は Windows / Linux が Vulkan（NVIDIA・AMD・Intel）、macOS が Metal。GPU がない環境では CPU で動く。翻訳の既定は PLaMo 3 Translate 2B（省メモリの 0.8B、高品質・低速の 8B も選択可）。業務利用向けに、登録不要の Apache-2.0 モデル Hy-MT3 1.8B も選択可（PLaMo の業務利用は開発元への事前登録が必要）。GPU メモリ不足時は一部の層のみ GPU へ配分、説明・要約は Gemma 4 E4B。モデルはアプリのホーム画面からダウンロード（SHA-256 検証・中断再開）
- **翻訳 (cloud / Ollama)**: DeepL / Gemini API・Ollama の実装は機能フラグ `network-providers` の指定時のみビルド対象（既定ビルドからは除外）
- **ASR**: 内蔵 whisper.cpp（`src-tauri/vendor/whisper.cpp`、llama.cpp と ggml・GPU バックエンドを共有して静的リンク）。既定モデルは Whisper large-v3-turbo（small も選択可）。モデルは設定の「モデル」からダウンロード（SHA-256 検証・中断再開）。外部の whisper.cpp サーバーも任意のプロバイダーとして利用可
- **画面キャプチャ**: `xcap` 0.9、**音声ループバック**: `cpal`
- **履歴**: `rusqlite`（SQLite、bundled）
- **プラグイン**: WebAssembly Component Model (`wasmtime`) と JSON-RPC サイドカー
- **プラグイン署名**: Ed25519 (`ed25519-dalek`) + SHA-256

## ディレクトリ

```
MoonLens/
├─ src-tauri/          # Rust バックエンド（Tauri）
│  └─ src/
│     ├─ settings/     # 階層型設定、schemars による JSON Schema 自動生成
│     ├─ providers/    # OCR / Translator / ASR / QR / Search 実装
│     ├─ plugins/      # WASM + sidecar ホスト、WIT 定義
│     ├─ pipeline.rs   # チェーン実行、フォールバック、stickiness
│     └─ ...
├─ src/                # Svelte 5 + SvelteKit フロント
│  ├─ routes/          # lens / subtitle / settings / history
│  └─ lib/
│     ├─ design/       # デザイントークン、モーション
│     └─ components/   # SchemaForm, CommandPalette, PrivacyBadge, ActionRibbon
├─ plugin-sdk/         # プラグイン開発キット（WIT + Rust + 例）
└─ .github/workflows/  # CI（Linux 既定）とリリースビルド
```

## カスタマイズ思想

MoonLens はハードコードされた挙動を極力排除。UI/挙動/プロバイダに関する
全定数は `config.toml`（Linux: `~/.config/io.moonlens.app/`、macOS: `~/Library/Application Support/io.moonlens.app/`、Windows: `%APPDATA%\io.moonlens.app\`）
で制御可能で、変更は保存時に即時反映。`config.toml` には既定値と異なる値のみを
保存し、既定値の一覧は同一フォルダーの `config.default.toml`（参照用）に記載。
各段階（導入〜削除）の挙動は [docs/lifecycle.md](lifecycle.md) を参照。

### プロバイダチェーン

タスク（`translate` / `ocr` / `asr` / `explain` / `summarize` / ...）単位で
独立した順序付きチェーンとフォールバック条件を定義：

```toml
[providers.translate]
chain = ["llamacpp", "plugin.my_translator"]
parallel_race = false
fallback_on = ["timeout", "error", "offline"]
timeout_ms = 15000
allow_cloud = false
allow_network = false
sticky_session_ms = 30000
```

プロバイダ単位の設定は `[providers.configs."<id>"]` に任意キーで記述可能。
未知のキーも保存対象のため、プラグインは独自スキーマで
`[providers.configs."plugin.my_translator"]` を参照可能。

## プラグイン

> **無効化中**：動作評価の完了まで、アプリ側の入口と読込を停止（`src-tauri/src/plugins/mod.rs` の `PLUGINS_ENABLED`、`src/lib/extensions.ts` の `EXTENSIONS_ENABLED`）。

### 2 形態

1. **WebAssembly Component プラグイン**: `wasmtime` サンドボックス内で動作。
   任意の言語（Rust / Go / TypeScript / Python / MoonBit...）で WIT
   インターフェースを実装。権限はマニフェストで許可制。
2. **サイドカープラグイン**: 子プロセスが JSON-RPC 2.0 over stdio で
   MoonLens と通信。OS 権限・高負荷 ML・GPL 依存等の用途向け。

詳細: [`plugin-sdk/docs/README.md`](../plugin-sdk/docs/README.md)

### 拡張ポイント

`translator` / `ocr` / `asr` / `explain` / `summarize` /
`reverse_image_search` / `qr_handler` / `intent_classifier` /
`action` / `pre_processor` / `post_processor` / `overlay_renderer` /
`hotkey_handler` / `history_indexer`

## 開発セットアップ

### 前提

- Rust stable (1.80+)
- Node.js 20+
- Tauri 2 系列のプラットフォーム依存（`npm run tauri info` で確認）
- CMake と C/C++ コンパイラ、libclang（内蔵 llama.cpp のビルド用。Windows は
  Visual Studio Build Tools + LLVM）
- Vulkan SDK（内蔵 llama.cpp の GPU 実行用。Windows は LunarG の
  Vulkan SDK を導入し環境変数 `VULKAN_SDK` を設定。Linux は `libvulkan-dev`、
  `glslc`、`spirv-headers`。macOS は Metal 使用のため不要）
- Windows では初回のみ `git config --global core.longpaths true` を実行
  （llama.cpp を git から取得し、パスが 260 文字を超過するため）
- 翻訳モデルはアプリ起動後、ホーム画面の「モデル準備」でダウンロード
  （保存先: `<ローカルデータ>/io.moonlens.app/models/llm`）
- （字幕用）音声認識モデルも設定の「モデル」からダウンロードする
  （保存先: `<ローカルデータ>/io.moonlens.app/models/whisper`）

### 初回

```bash
npm install
npm run tauri:dev
```

### 速度確認用の起動

`npm run tauri:dev` は最適化無しのデバッグビルドで、OCR の読取が製品版の約 4 倍の所要時間。
速度の確認・計測は `npm run tauri:dev:fast`（最適化付き・リンク時最適化無しの `fast` プロファイル）で実施。
ビルド先は `target/fast`。初回ビルドはデバッグビルドより長時間。

### ビルド

```bash
npm run tauri:build
```

### Windows：llama.cpp のビルド失敗（`llama-cpp-sys-2`、exit code 1）

症状：`cargo clean` 後や llama.cpp 更新後の初回ビルドが
`failed to run custom build command for llama-cpp-sys-2` で失敗。

原因：llama.cpp 内部のシェーダー生成ツール（`vulkan-shaders-gen`）の手順競合。
Visual Studio ジェネレーターではカスタムコマンドが並列実行され、exe の生成前に
インストール手順が開始。発生はタイミング依存。パス長とは無関係。

- 対策：`npm run tauri` / `tauri:dev` / `tauri:dev:fast` / `tauri:build` の起動時に
  `scripts/tauri.mjs` が CI（`windows.yml`）と同一の Ninja ビルドへ自動切替。
  - 使用シェル（cmd・PowerShell・nushell 等）は任意。Visual Studio を vswhere で検出し、
    `vcvars64.bat` の環境を自動読込（Native Tools のシェルは不要）。
  - Ninja は `PATH` 上、または Visual Studio 同梱版（「C++ CMake ツール」）を使用。
    未検出時は従来の MSBuild でビルドし、導入方法を表示（`winget install Ninja-build.Ninja`）。
  - 既存のビルド先が MSBuild 構成の場合、該当の CMake ビルド先（`out/build`）を自動削除。
    切替直後の 1 回のみ llama.cpp を再ビルド。
  - `CMAKE_GENERATOR` の指定時は無変更（利用者の指定を優先）。
- MSBuild での失敗時の応急対応：同一コマンドを再実行。失敗した回でも exe は生成済みのため、次回は通過。
- `LNK1104`（パス長超過）の場合のみ、`CARGO_TARGET_DIR` に短いビルド先を指定。
- エラー本文の確認：MSBuild の出力は通常非表示。`src-tauri` で `cargo build -vv`
  （`tauri dev` 表示の `--features` を付与）を実行し、`CMake Error` / `MSB` 行を確認。

### CI

`.github/workflows/build.yml` が PR 単位で Linux 上の svelte-check / vitest / vite build と
`cargo fmt` / `clippy` / `cargo test` を実行。ネイティブコード変更を含む PR は `windows.yml` で
Windows でも検証。配布物（Windows はポータブル zip）はタグ push 時に `release.yml` が生成。
方針は [docs/ci-and-release-policy.md](ci-and-release-policy.md)、
リリース手順は [docs/RELEASING.md](RELEASING.md)。

## README の画像

ロゴ（ホーム左上・スプラッシュと同一の描画）と画面写真は、UI 監査と同一の IPC モックで生成。
画面の変更時は再生成。

```bash
npm run build
node scripts/readme-assets.mjs build   # 出力：docs/images/readme/
```
