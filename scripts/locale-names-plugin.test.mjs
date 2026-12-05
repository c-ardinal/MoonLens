// node --test scripts/locale-names-plugin.test.mjs
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { localeNames, watchPath } from './locale-names-plugin.mjs';

test('Windows のパス：区切り文字を POSIX 形式へ正規化', () => {
  assert.equal(
    watchPath('C:\\_Workspace\\MoonLens\\locales', 'en.json', path.win32),
    'C:/_Workspace/MoonLens/locales/en.json'
  );
});

test('相対パス：作業ディレクトリ基準の絶対パスへ変換', () => {
  const got = watchPath('locales', 'ja.json', path.posix);
  assert.ok(path.posix.isAbsolute(got), got);
  assert.ok(got.endsWith('/locales/ja.json'), got);
});

test('load：言語名を出力し、監視先は絶対パス・区切り文字は / のみ', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'locale-names-'));
  writeFileSync(path.join(dir, 'en.json'), JSON.stringify({ '@language': 'English' }));
  writeFileSync(path.join(dir, 'xx.json'), JSON.stringify({}));
  writeFileSync(path.join(dir, 'README.md'), '');
  const plugin = localeNames(dir);
  /** @type {string[]} */
  const watched = [];
  const ctx = { addWatchFile: (/** @type {string} */ f) => watched.push(f) };
  const id = /** @type {(id: string) => string | undefined} */ (plugin.resolveId)('virtual:moonlens-locale-names');
  assert.ok(id);
  const code = /** @type {string} */ (/** @type {Function} */ (plugin.load).call(ctx, id));
  assert.deepEqual(JSON.parse(code.replace(/^export default (.*);$/, '$1')), { en: 'English', xx: 'xx.json' });
  assert.equal(watched.length, 2);
  for (const f of watched) {
    assert.ok(path.isAbsolute(f), f);
    assert.ok(!f.includes('\\'), f);
  }
});
