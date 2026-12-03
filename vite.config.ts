import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig, type Plugin } from 'vite';
import { localeNames } from './scripts/locale-names-plugin.mjs';
import { cpSync, existsSync, readFileSync, writeFileSync } from 'node:fs';

/**
 * PDF の読込器（pdfjs-dist）の付属データ（文字対応表・標準フォント・画像の復号器・色変換）の配置。
 * 外部への取得を回避するため、`static/pdfjs/` へ複写し本体へ同梱（版の変化時のみ更新）。
 */
function pdfjsAssets(): Plugin {
  const from = 'node_modules/pdfjs-dist';
  const to = 'static/pdfjs';
  const sync = () => {
    const version = JSON.parse(readFileSync(`${from}/package.json`, 'utf8')).version as string;
    const stamp = `${to}/VERSION`;
    if (existsSync(stamp) && readFileSync(stamp, 'utf8') === version) return;
    for (const dir of ['cmaps', 'standard_fonts', 'wasm', 'iccs']) {
      // 文書内のスクリプトの実行環境（QuickJS）は不使用
      cpSync(`${from}/${dir}`, `${to}/${dir}`, { recursive: true, filter: (src) => !/quickjs/i.test(src) });
    }
    cpSync(`${from}/LICENSE`, `${to}/LICENSE`);
    writeFileSync(stamp, version);
  };
  return { name: 'moonlens-pdfjs-assets', buildStart: sync, configureServer: sync };
}

export default defineConfig(async () => ({
  plugins: [pdfjsAssets(), localeNames('locales'), sveltekit()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    // 言語ファイル（リポジトリ直下 `locales/`）は SvelteKit 既定の配信許可の範囲外。
    // 許可漏れの場合、開発起動時に `/locales/*.json` が 404（`src/lib/i18n/dev-server.test.ts`）。
    fs: { allow: ['locales'] },
    watch: { ignored: ['**/src-tauri/**'] }
  },
  envPrefix: ['VITE_', 'TAURI_']
}));
