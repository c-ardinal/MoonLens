# MoonLens のリリース手順

## ブランチとタグ

| ブランチ  | 用途                         | タグ形式                               |
| --------- | ---------------------------- | -------------------------------------- |
| `develop` | 開発。機能 PR の統合先       | なし                                   |
| `release` | 次版の統合・検証             | `vX.Y.Z-rc.N` / `-beta.N` / `-alpha.N` |
| `main`    | 公開済みの版（既定ブランチ） | `vX.Y.Z`（接尾辞なし）                 |

`develop` → `release` → `main` の順に早送り（fast-forward）で反映。
`main` への機能ブランチの直接統合は禁止。`main` は PR 経由の更新のみ（ルールセット）。

タグ名に `-` を含む版は GitHub のプレリリース、含まない版は正式リリース。
`release-app.yml` はタグとブランチの組合せ（プレリリース＝`release`、正式＝`main`）を
検査し、不一致時は警告のみ表示（緊急時のタグも作成可能）。

| タグ             | ブランチ  | 公開形式     | 意味                                    |
| ---------------- | --------- | ------------ | --------------------------------------- |
| `v0.2.0-alpha.1` | `release` | プレリリース | 内部検証。仕様変更の可能性あり          |
| `v0.2.0-beta.1`  | `release` | プレリリース | 機能確定。外部検証者向け                |
| `v0.2.0-rc.1`    | `release` | プレリリース | 既知の退行なし。最終確認                |
| `v0.2.0`         | `main`    | 正式リリース | 公開版                                  |
| `v0.2.1`         | `main`    | 正式リリース | 不具合修正のみ。設定・DB の形式変更なし |

## 変更履歴の断片

機能 PR での `CHANGELOG.md` の直接編集は禁止。PR 単位で
`changelog.d/<slug>.<section>.md` を追加（`node scripts/changelog.mjs new <section> <slug>`）。
書式は [`changelog.d/README.md`](../changelog.d/README.md)、検査は `ci: changelog`。

## リリースの作成

1. `develop` の CI 成功を確認。
2. 断片を `CHANGELOG.md` へ結合し、内容を確認・修正。PR で `develop` へ統合。

   ```nu
   node scripts/changelog.mjs release v0.2.0   # 断片を ## v0.2.0 節へ結合・削除
   node scripts/check-release.mjs v0.2.0       # 版番号・タグ・変更履歴の整合検査
   ```

3. `release`（正式版は `main` も）を `develop` の該当コミットへ早送り。
4. タグを作成・送信（nushell）。

   ```nu
   git fetch origin
   git tag -a v0.2.0 -m "v0.2.0" origin/main
   git push origin v0.2.0
   ```

5. `release-app.yml` が以下を自動実行。
   - `guard`：ブランチ検査、`scripts/check-release.mjs`（版番号の不一致、
     `CHANGELOG.md` の該当節の欠落、`changelog.d/` の断片の残存で停止）、
     **下書き**リリースの作成。本文は `.github/release-body.md` と `CHANGELOG.md` の該当節。
   - `build`：Linux（`.AppImage`・`.deb`・`.rpm`）、Windows（`.zip`）、
     macOS（Apple シリコンの `.dmg`）、`THIRD_PARTY_LICENSES.html` を下書きへ添付。
     ファイル名は `MoonLens_<バージョン>_<windows|apple-mac|intel-mac|linux>_<x64|arm64>.<拡張子>`
     で統一（`scripts/release-assets.mjs`）。
   - 進捗：<https://github.com/c-ardinal/MoonLens/actions/workflows/release-app.yml>
6. 下書きの添付ファイルで動作確認（下記）。
7. 下書きの本文を確認し、「Publish release」で公開。リポジトリは公開設定のため、
   公開後は全員が閲覧可能。

失敗したジョブの再実行は Actions 画面の「Re-run failed jobs」、
または `workflow_dispatch`（入力：既存のタグ名）。既存の下書きは再利用し、本文は不変。

## 動作確認

各 OS の添付ファイルを未導入の端末へ導入し、以下を確認。

- 初期設定：モデルの取得（中断・再開を含む）、PLaMo のライセンス同意。
- ウィンドウ翻訳：`Ctrl+Shift+Space`（macOS は `⌘⇧Space`）で表示、
  複数ウィンドウの移動・サイズ変更・最大化、表示形式の切替。
- 音声翻訳、ファイル翻訳（画像・PDF・動画）、テキスト翻訳、履歴。
- 設定の変更の即時反映、`config.toml` の不正値の検出。
- GPU 実行（ログで確認）、終了・再起動、削除。

不具合は Issue へ版番号を付けて登録。

### Intel Mac での検証

タグのビルドは Apple シリコン版のみ。Intel Mac 用の `.dmg` は、
PR へラベル `installer:macos-intel` を付与して生成（実行結果の
Artifacts `moonlens-macos-intel-installers`、保持 7 日）。検証専用で、配布対象外。

## 修正版（ホットフィックス）

```nu
git switch -c hotfix/v0.2.1 v0.2.0
# 修正をコミット
git push -u origin hotfix/v0.2.1
```

`main` 宛ての PR で統合後、`release`・`develop` へも反映し、`main` で `v0.2.1` を作成。

## 署名

現在は未署名で配布（署名は保留）。`release-app.yml` は以下のシークレットの
存在時のみ署名を実行（設定場所：Settings ▸ Secrets and variables ▸ Actions）。

- macOS 署名・公証：`APPLE_CERTIFICATE`（base64 の .p12）、`APPLE_CERTIFICATE_PASSWORD`、
  `APPLE_SIGNING_IDENTITY`、`APPLE_ID`、`APPLE_PASSWORD`（App 用パスワード）、`APPLE_TEAM_ID`。
  未設定時はアドホック署名。初回起動時に「このまま開く」の操作が必要。
- Windows：証明書の取得後に `WINDOWS_CERTIFICATE`・`WINDOWS_CERTIFICATE_PASSWORD` を設定し、
  `scripts/portable-zip.mjs` の前に署名手順を追加。未署名時は SmartScreen を表示。
- 自動更新は不採用（モデル取得以外の通信なし）。`TAURI_SIGNING_PRIVATE_KEY*` は不要。

## ライセンス

全リリースへ `THIRD_PARTY_LICENSES.html`（Rust クレート、npm パッケージ、llama.cpp、
フォント、取得対象モデル）を同梱。手元での生成：

```nu
cargo install cargo-about --locked --features cli
node scripts/third-party-licenses.mjs
```

`src-tauri/about.toml` に許可済みのライセンスを列挙。対象外のライセンスの依存は
リリースのジョブが失敗。

## 取下げ

1. 該当リリースを下書きへ戻す（リリースの編集画面、または `gh release edit vX.Y.Z --draft`）。
2. 修正版を作成（上記）。
3. 不良版のリリースは削除、または下書きのまま保持。
