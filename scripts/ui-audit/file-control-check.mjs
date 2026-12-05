// ファイル翻訳の中止・再開・除外の検査：表示中のファイル単位の中止・再開（画像・PDF、音声・動画）、
// ファイル一覧の全ファイルの中止・再開、表示中のファイルの除外。
// 違反時は終了コード 1。使用：node scripts/ui-audit/file-control-check.mjs build [--out .shots]
import { mkdirSync } from 'node:fs';
import { args, serve, init, MOCK, launch, wait, label } from './harness.mjs';

const l = label('ja');
const { opt, rest } = args();
const out = opt('--out');
const root = rest[0] ?? 'build';
if (out) mkdirSync(out, { recursive: true });
const srv = await serve(root);
const browser = await launch();
const failures = [];
const expect = (ok, what) => { console.log(`${ok ? 'OK  ' : 'NG  '}${what}`); if (!ok) failures.push(what); };

const RESULT = {
  intent: 'translate', source_text: null, source_rect: null, image_size: [2000, 1556], source_language: 'en', target_language: 'ja',
  blocks: [{ source: 'Hello', translation: 'こんにちは', bbox: [100, 100, 400, 40], line_height: 40, colors: { background: [255, 255, 255], foreground: [0, 0, 0] }, same_language: false, align: 'left', lines: [[100, 100, 400, 40]] }],
  result: { task: 'translate', output: { Text: '' }, used_provider: 'PLaMo', via_cloud: false, latency_ms: 1, fallback_reasons: [] }
};

/** PDF のページの翻訳要求（パス・ページ）の記録。翻訳は 1 件 300 ms（中止の操作の猶予）。 */
const RECORD = `(() => {
  const ipc = window.__TAURI_INTERNALS__;
  const invoke = ipc.invoke.bind(ipc);
  window.__pages = [];
  window.__calls = [];
  ipc.invoke = async (cmd, body, opts) => {
    if (cmd === 'read_pdf_file') return (await fetch('/__fixtures/document.pdf')).arrayBuffer();
    if (cmd === 'translate_document_page') {
      const n = new DataView(body.buffer, body.byteOffset).getUint32(0, true);
      const meta = JSON.parse(new TextDecoder().decode(body.subarray(4, 4 + n)));
      window.__pages.push(meta.document.path.split('\\\\').pop() + ':' + meta.document.page);
      await new Promise((ok) => setTimeout(ok, 300));
    }
    if (/^(cancel|resume|remove)_file_subtitle$/.test(cmd)) {
      window.__calls.push({ cmd, file: body?.file ?? null });
      return window.__mock[cmd + '_' + (body?.file ?? 'all')];
    }
    return invoke(cmd, body, opts);
  };
})();`;

const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1, reducedMotion: 'reduce' });
await ctx.addInitScript(init('main', MOCK, JSON.stringify({ pick_input_files: ['C:\\docs\\alpha.pdf', 'C:\\docs\\beta.pdf'], translate_document_page: RESULT })));
await ctx.addInitScript(RECORD);
const pg = await ctx.newPage();
await pg.goto(srv.url('/file/')); await wait(pg, 1000);

const choice = pg.locator('[data-part="file-choice"]');
const openList = async () => { if (await pg.getByRole('menu').count()) return; await choice.locator('button').first().click(); await pg.getByRole('menuitem').first().waitFor({ timeout: 2000 }); };
/** 要素の文字＋状態の図標の説明（aria-label）。 */
const described = (loc) => loc.evaluate((el) => [el.innerText, ...[...el.querySelectorAll('[role=img][aria-label]')].map((x) => x.getAttribute('aria-label'))].join(' ').replace(/\s+/g, ' '));
const entryText = async (name) => described(pg.getByRole('menuitem').filter({ hasText: name }).first());
const bar = pg.locator('[data-part="file-bar"]');
const row = (name) => pg.locator('[data-part="menu-row"]').filter({ hasText: name });
const headerButton = (key) => pg.locator('[data-part="menu-header"]').getByRole('button', { name: l(key) });

// 1. 表示中のファイル（alpha.pdf）の中止：残りのページは対象外、他のファイル（beta.pdf）は継続
await pg.getByRole('button', { name: l('file:open_file') }).first().click();
await pg.waitForFunction(() => window.__pages.length > 0, null, { timeout: 8000 });
await bar.getByRole('button', { name: l('file-subtitle:pause'), exact: true }).click();
await pg.waitForFunction(() => window.__pages.filter((x) => x.startsWith('beta')).length === 3, null, { timeout: 8000 });
await wait(pg, 700);
const alpha = await pg.evaluate(() => window.__pages.filter((x) => x.startsWith('alpha')));
expect(alpha.length < 3, `中止したファイルの残りのページは対象外（alpha の翻訳要求 ${alpha.join(', ')}）`);
expect(await bar.getByRole('button', { name: l('subtitle:resume') }).count() === 1, '中止したファイルに再開ボタン');
expect(!(await described(bar)).includes(l('file-subtitle:phase_running')), `一時停止のファイルは状態の図標なし（${await described(bar)}）`);
await openList();
const stoppedText = await entryText('alpha.pdf');
const motionOf = (name) => pg.getByRole('menuitem').filter({ hasText: name }).first().evaluate((el) => [...el.querySelectorAll('[role=img]')].map((x) => x.className.split(' ').filter((c) => ['spin', 'wait', 'blink'].includes(c)).join('')).filter(Boolean));
expect(JSON.stringify(await motionOf('alpha.pdf')) === '["blink"]', `一時停止のファイルは件数の点滅（${JSON.stringify(await motionOf('alpha.pdf'))}）`);
expect(!stoppedText.includes(l('file-subtitle:phase_running')) && !stoppedText.includes(l('file-subtitle:phase_cancelled')), `一覧の一時停止のファイルは状態の文字・図標なし（${stoppedText}）`);
expect((await entryText('beta.pdf')).includes('3/3'), `他のファイルは翻訳を継続（${await entryText('beta.pdf')}）`);
if (out) await pg.screenshot({ path: `${out}/sheet-stopped.png` });
await pg.keyboard.press('Escape');

// 2. 表示中のファイルの再開：未翻訳のページのみ翻訳
await bar.getByRole('button', { name: l('subtitle:resume') }).click();
await pg.waitForFunction(() => window.__pages.filter((x) => x.startsWith('alpha')).length === 3, null, { timeout: 8000 });
await wait(pg, 700);
const again = await pg.evaluate(() => window.__pages.filter((x) => x.startsWith('alpha')));
expect(new Set(again).size === 3, `再開で未翻訳のページのみ翻訳（${again.join(', ')}）`);
expect(await bar.getByRole('button', { name: l('subtitle:resume') }).count() === 0, '全ページの翻訳後は再開ボタンなし');

// 3. 表示中のファイルの除外：同じ位置の次のファイル（beta.pdf）を表示
await openList();
// 行の配置：状態の直後に切替（全ページ翻訳済みは空き枠）、右端に除外
const slots = await row('alpha.pdf').locator('button').evaluateAll((bs) => bs.map((b) => [b.dataset.action ?? 'main', getComputedStyle(b).visibility]));
expect(JSON.stringify(slots) === JSON.stringify([['main', 'visible'], ['toggle', 'hidden'], ['remove', 'visible']]), `行の操作の配置（${JSON.stringify(slots)}）`);
// 列の整列：全行の状態・件数・操作の列の左端が一致、区切り文字なし
const columnsOf = () => pg.locator('[data-part="menu-row"]').evaluateAll((rows) => rows.map((r) => [...r.querySelectorAll('.detail, .act')].map((c) => Math.round(c.getBoundingClientRect().left))));
const cols = await columnsOf();
expect(cols.length > 1 && cols.every((c) => JSON.stringify(c) === JSON.stringify(cols[0])), `一覧の列の整列（${JSON.stringify(cols)}）`);
const menuText = await pg.getByRole('menu').innerText();
expect(!/[・·•]/.test(menuText + (await bar.innerText())), `区切り文字なし（${menuText.replace(/\s+/g, ' ')}）`);
if (out) await pg.screenshot({ path: `${out}/list-rows.png` });
await row('alpha.pdf').locator('[data-action="remove"]').click();
await choice.filter({ hasText: 'beta.pdf' }).waitFor({ timeout: 3000 }).catch(() => {});
const shownName = await choice.locator('button').first().innerText();
expect(shownName.includes('beta.pdf'), `除外後は次のファイルを表示（${shownName}）`);
expect(await choice.count() === 1, '1 件のみの一覧もドロップダウン（除外の操作）');
expect(await pg.locator('.pager-at').inputValue() === '1', '除外後のファイルは先頭ページから表示');
// 最後のファイルの除外：ファイル選択の画面
await openList();
await row('beta.pdf').locator('[data-action="remove"]').click();
await pg.getByRole('button', { name: l('file:open_file') }).first().waitFor({ timeout: 3000 });
expect(await bar.count() === 0, '最後のファイルの除外後はファイル選択の画面');

// 4. 音声・動画：処理中・待機中・中止のファイル単位の操作、全ファイルの中止・再開
const base = { phase: 'running', name: 'talk.mp4', duration_ms: 60_000, done_ms: 10_000, ready_ms: 10_000, cues: 0, error: null, file: 1, queued: [{ file: 2, name: 'next.mp4' }], finished: [] };
const stopped1 = { ...base, phase: 'running', name: 'next.mp4', file: 2, done_ms: 0, ready_ms: 0, queued: [], finished: [{ name: 'talk.mp4', file: 1, phase: 'cancelled', cues: 0, error: null, duration_ms: 60_000, done_ms: 10_000 }] };
const allStopped = { ...stopped1, phase: 'cancelled', finished: [...stopped1.finished, { name: 'next.mp4', file: 2, phase: 'cancelled', cues: 0, error: null, duration_ms: 60_000, done_ms: 0 }] };
await pg.evaluate((m) => Object.assign(window.__mock, m), {
  cancel_file_subtitle_1: stopped1,
  cancel_file_subtitle_all: allStopped,
  resume_file_subtitle_all: { ...base, finished: [] },
  file_subtitle_cues: []
});
await pg.evaluate((u) => window.__emit('moonlens://file-subtitle', u), { status: base, cue: null });
await openList();
await pg.getByRole('menuitem').filter({ hasText: 'talk.mp4' }).click();
await choice.filter({ hasText: 'talk.mp4' }).waitFor({ timeout: 3000 });
await bar.getByRole('button', { name: l('file-subtitle:pause'), exact: true }).click();
await pg.waitForFunction(() => window.__calls.length > 0, null, { timeout: 3000 });
let calls = await pg.evaluate(() => window.__calls);
expect(calls[0].cmd === 'cancel_file_subtitle' && calls[0].file === 1, `処理中のファイル単位の中止（${JSON.stringify(calls[0])}）`);
await wait(pg, 300);
expect(await bar.getByRole('button', { name: l('subtitle:resume') }).count() === 1, '中止したファイルの表示を維持、再開ボタン');
await openList();
expect((await entryText('next.mp4')).includes(l('file-subtitle:phase_running')), `後続のファイルは処理を継続（${await entryText('next.mp4')}）`);
expect((await motionOf('next.mp4')).includes('spin'), `処理中のファイルは図標の回転（${JSON.stringify(await motionOf('next.mp4'))}）`);
if (out) await pg.screenshot({ path: `${out}/media-stopped.png` });
expect(await headerButton('file:resume_all').count() === 0, '処理中は全ファイルの中止のみ表示');
await headerButton('file:stop_all').click();
await pg.waitForFunction(() => window.__calls.length > 1, null, { timeout: 3000 });
calls = await pg.evaluate(() => window.__calls);
expect(calls[1].cmd === 'cancel_file_subtitle' && calls[1].file === null, `全ファイルの中止（${JSON.stringify(calls[1])}）`);
await wait(pg, 300);
// 一覧の操作後もドロップダウンを維持（状態の変化を表示）
expect(await headerButton('file:stop_all').count() === 0, '全ファイルの中止後は再開のみ表示');
await headerButton('file:resume_all').click();
await pg.waitForFunction(() => window.__calls.length > 2, null, { timeout: 3000 });
calls = await pg.evaluate(() => window.__calls);
expect(calls[2].cmd === 'resume_file_subtitle' && calls[2].file === null, `全ファイルの再開（${JSON.stringify(calls[2])}）`);

await pg.keyboard.press('Escape');

// 待機中のファイルの表示：中止（待機の取消）ボタン
await pg.evaluate((u) => window.__emit('moonlens://file-subtitle', u), { status: base, cue: null });
await openList();
await pg.getByRole('menuitem').filter({ hasText: 'next.mp4' }).click();
await choice.filter({ hasText: 'next.mp4' }).waitFor({ timeout: 3000 });
expect((await described(bar)).includes(l('file-subtitle:queued')), '待機中のファイルを表示');
expect(await bar.getByRole('button', { name: l('file-subtitle:pause'), exact: true }).count() === 1, '待機中のファイルに一時停止ボタン');
if (out) await pg.screenshot({ path: `${out}/media-queued.png` });

// 他のファイル（処理中の talk.mp4）の行の中止：表示中のファイル（next.mp4）を維持
await openList();
await row('talk.mp4').locator('[data-action="toggle"]').click();
await pg.waitForFunction(() => window.__calls.length > 3, null, { timeout: 3000 });
calls = await pg.evaluate(() => window.__calls);
expect(calls[3].cmd === 'cancel_file_subtitle' && calls[3].file === 1, `行の中止は当該ファイルが対象（${JSON.stringify(calls[3])}）`);
await wait(pg, 300);
await pg.keyboard.press('Escape');
const still = await choice.locator('button').first().innerText();
expect(still.includes('next.mp4'), `他のファイルの操作で表示を維持（${still}）`);

await ctx.close();
await browser.close();
srv.close();
if (failures.length) {
  console.error(`違反 ${failures.length} 件`);
  process.exit(1);
}
console.log('違反なし');
