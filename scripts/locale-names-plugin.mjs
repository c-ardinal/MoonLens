/**
 * 言語名の一覧（`virtual:moonlens-locale-names`）を生成する Vite プラグイン。
 *
 * 言語ファイルは表示言語の分だけ読込（`src/lib/i18n/index.ts`）。設定画面の言語一覧に
 * 必要な言語名（`@language`）だけを、全言語ファイルの本体を同梱せずに提供。
 * 開発サーバー・ビルド（`vite.config.ts`）とテスト（`vitest.config.ts`）で共用。
 */
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';

const ID = 'virtual:moonlens-locale-names';
const RESOLVED = `\0${ID}`;

/**
 * 監視対象として登録する言語ファイルのパス（絶対パス・POSIX 形式）。
 *
 * Vite の開発サーバーは `addWatchFile` の登録先を仮想モジュールの依存先として import 解決。
 * 相対パス（`locales/en.json`）は解決不能、Windows の区切り文字（`locales\\en.json`）も同様。
 * 結果として仮想モジュールが 500 となり、主画面の起動が未完了（`npm run tauri:dev`）。
 *
 * @param {string} dir 言語ファイルの配置先（相対パスは作業ディレクトリ基準）
 * @param {string} file 言語ファイル名
 * @param {Pick<import('node:path').PlatformPath, 'resolve'>} [p] パス処理（既定：実行環境）
 */
export function watchPath(dir, file, p = path) {
  return p.resolve(dir, file).replaceAll('\\', '/');
}

/**
 * @param {string} dir 言語ファイルの配置先
 * @returns {import('vite').Plugin}
 */
export function localeNames(dir) {
  return {
    name: 'moonlens-locale-names',
    resolveId: (id) => (id === ID ? RESOLVED : undefined),
    load(id) {
      if (id !== RESOLVED) return;
      /** @type {Record<string, string>} */
      const names = {};
      for (const file of readdirSync(dir).filter((f) => f.endsWith('.json'))) {
        const abs = watchPath(dir, file);
        this.addWatchFile(abs);
        const dict = JSON.parse(readFileSync(abs, 'utf8'));
        names[file.slice(0, -'.json'.length)] = dict['@language'] ?? file;
      }
      return `export default ${JSON.stringify(names)};`;
    }
  };
}
