// ESLint 設定（flat config）。対象：画面側（src/）・補助スクリプト（scripts/）・設定ファイル。
// 実行：`npm run lint`（CI で毎回実行、警告も不合格）。
import comments from '@eslint-community/eslint-plugin-eslint-comments/configs';
import js from '@eslint/js';
import svelte from 'eslint-plugin-svelte';
import globals from 'globals';
import ts from 'typescript-eslint';
import svelteConfig from './svelte.config.js';

export default ts.config(
  {
    ignores: ['build/', '.svelte-kit/', 'node_modules/', 'src-tauri/', 'plugin-sdk/', 'bench/', 'static/']
  },
  js.configs.recommended,
  ...ts.configs.recommended,
  ...svelte.configs.recommended,
  comments.recommended,
  {
    languageOptions: {
      globals: { ...globals.browser, ...globals.node }
    },
    linterOptions: {
      reportUnusedDisableDirectives: 'error'
    },
    rules: {
      // 規則の無効化：理由（`-- 理由`）の記述が必須
      '@eslint-community/eslint-comments/require-description': 'error',
      // 先頭 `_` の名前：意図的な未使用（引数の位置合わせ・分割代入での除外）
      '@typescript-eslint/no-unused-vars': [
        'error',
        {
          argsIgnorePattern: '^_',
          varsIgnorePattern: '^_',
          caughtErrorsIgnorePattern: '^_',
          destructuredArrayIgnorePattern: '^_',
          ignoreRestSiblings: true
        }
      ],
      // 画面遷移先は固定のルート（Tauri の静的配信、base パスなし）。
      // resolve() のルート ID は末尾 `/` なしの表記で、本アプリの URL（`/settings/` 等）と不一致。
      'svelte/no-navigation-without-resolve': 'off'
    }
  },
  {
    files: ['**/*.svelte', '**/*.svelte.ts', '**/*.svelte.js'],
    languageOptions: {
      parserOptions: {
        extraFileExtensions: ['.svelte'],
        parser: ts.parser,
        svelteConfig
      }
    },
    // 未定義名の検査は TypeScript（svelte-check）が担当
    rules: { 'no-undef': 'off' }
  }
);
