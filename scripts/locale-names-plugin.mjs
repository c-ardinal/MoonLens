/**
 * 言語名の一覧（`virtual:moonlens-locale-names`）を生成する Vite プラグイン。
 *
 * 言語ファイルは表示言語の分だけ読込（`src/lib/i18n/index.ts`）。設定画面の言語一覧に
 * 必要な言語名（`@language`）だけを、全言語ファイルの本体を同梱せずに提供。
 * 開発サーバー・ビルド（`vite.config.ts`）とテスト（`vitest.config.ts`）で共用。
 */
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const ID = 'virtual:moonlens-locale-names';
const RESOLVED = `\0${ID}`;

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
        const path = join(dir, file);
        this.addWatchFile(path);
        const dict = JSON.parse(readFileSync(path, 'utf8'));
        names[file.slice(0, -'.json'.length)] = dict['@language'] ?? file;
      }
      return `export default ${JSON.stringify(names)};`;
    }
  };
}
