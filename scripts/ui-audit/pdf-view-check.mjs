// ファイル翻訳の画像・PDF の表示操作の検査：回転した文字のページの自動回転、手動回転、
// ← → のページ移動、拡大縮小（ボタン・キー・Ctrl＋ホイール）、拡大時のドラッグ移動。
// 違反時は終了コード 1。使用：node scripts/ui-audit/pdf-view-check.mjs build [--out .shots]
import { mkdirSync, writeFileSync } from 'node:fs';
import { PDFDocument } from 'pdf-lib';
import { args, serve, init, MOCK, launch, wait, label, openPdfFixture, pasteImage } from './harness.mjs';

const l = label('ja');
const { opt, rest } = args();
const out = opt('--out');
const root = rest[0] ?? 'build';
if (out) mkdirSync(out, { recursive: true });
const srv = await serve(root);
const browser = await launch();
const failures = [];
const expect = (ok, what) => { console.log(`${ok ? 'OK  ' : 'NG  '}${what}`); if (!ok) failures.push(what); };

/** 翻訳要求の記録：テキスト層の行と描画画像の寸法。 */
const RECORD = `(() => {
  const ipc = window.__TAURI_INTERNALS__;
  const invoke = ipc.invoke.bind(ipc);
  window.__pages = [];
  window.__images = [];
  const size = async (bytes) => { const b = await createImageBitmap(new Blob([bytes])); return [b.width, b.height]; };
  ipc.invoke = async (cmd, body, opts) => {
    if (cmd === 'translate_document_page') {
      const n = new DataView(body.buffer, body.byteOffset).getUint32(0, true);
      const meta = JSON.parse(new TextDecoder().decode(body.subarray(4, 4 + n)));
      window.__pages.push({ lines: meta.lines.map((x) => x.text), size: await size(body.subarray(4 + n)), page: meta.document?.page ?? null, turn: meta.document?.turn ?? null });
    }
    if (cmd === 'translate_image') window.__images.push({ size: await size(body), path: opts?.headers?.path ?? null });
    if (cmd === 'export_document_text') window.__exported = body;
    if (cmd === 'export_document_pdf') window.__pdf = body;
    return invoke(cmd, body, opts);
  };
})();`;

const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1, reducedMotion: 'reduce' });
const RESULT = {
  intent: 'translate', source_text: null, source_rect: null, blocks: [], image_size: [10, 10], source_language: 'en', target_language: 'ja',
  result: { task: 'translate', output: { Text: '' }, used_provider: 'PLaMo', via_cloud: false, latency_ms: 1, fallback_reasons: [] }
};
await ctx.addInitScript(init('main', MOCK, JSON.stringify({ pick_input_files: ['C:\\docs\\datasheet.pdf'], translate_document_page: RESULT, translate_image: RESULT })));
await ctx.addInitScript(RECORD);
const pg = await ctx.newPage();
await pg.goto(srv.url('/file/')); await wait(pg, 1000);

// 1. 回転した文字が主体のページ：自動で横書きへ回転、テキスト層を使用
await pg.evaluate(async () => { window.__mock.read_pdf_file = await (await fetch('/__fixtures/rotated.pdf')).arrayBuffer(); });
await pg.getByRole('button', { name: l('file:open_file') }).first().click();
await pg.waitForFunction(() => window.__pages.length > 0, null, { timeout: 8000 });
let page = await pg.evaluate(() => window.__pages.at(-1));
expect(page.size[0] > page.size[1], `回転文字のページを横長へ自動回転（${page.size.join('×')}）`);
expect(!(await pg.getByRole('alert').count()), '通知なし');
expect(page.lines.some((t) => t.includes('RB7/AN6/CPS6')), `回転文字をテキスト層で取得（${page.lines.length} 行）`);
if (out) await pg.screenshot({ path: `${out}/auto-turn.png` });

// 2. 手動回転：90 度ずつ、4 回で元の向き（翻訳済みの向きは再翻訳なし）
const shown = () => pg.evaluate(() => { const i = document.querySelector('.shot img'); return [i.naturalWidth, i.naturalHeight]; });
const rotateOnce = async () => {
  const before = await pg.evaluate(() => document.querySelector('.shot img').src);
  await pg.getByRole('button', { name: l('image:rotate') }).click();
  await pg.waitForFunction((b) => { const i = document.querySelector('.shot img'); return i.src !== b && i.complete && i.naturalWidth > 0; }, before, { timeout: 8000 });
};
await rotateOnce();
let size = await shown();
expect(size[0] < size[1], `手動回転で縦長（${size.join('×')}）`);
for (let i = 0; i < 2; i++) await rotateOnce();
await wait(pg, 500);
const before = await pg.evaluate(() => window.__pages.length);
await rotateOnce();
await wait(pg, 500);
size = await shown();
const after = await pg.evaluate(() => window.__pages.length);
expect(size[0] > size[1], `4 回の回転で元の向き（${size.join('×')}）`);
expect(after === before, `翻訳済みの向きは再翻訳なし（翻訳要求 ${before} → ${after} 件）`);

// 3. 拡大縮小：キー・ボタン・Ctrl＋ホイール
const zoomText = () => pg.locator('[data-part="view-tools"] .zoom-at').innerText();
await pg.keyboard.press('+'); await wait(pg, 200);
expect((await zoomText()) === '125%', `＋キーで拡大（${await zoomText()}）`);
await pg.getByRole('button', { name: l('image:zoom_in') }).click(); await wait(pg, 200);
expect((await zoomText()) === '150%', `拡大ボタン（${await zoomText()}）`);
const box = await pg.locator('.scroller').boundingBox();
await pg.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
await pg.keyboard.down('Control'); await pg.mouse.wheel(0, -100); await pg.keyboard.up('Control'); await wait(pg, 200);
expect((await zoomText()) === '200%', `Ctrl＋ホイールで拡大（${await zoomText()}）`);
const scroll = () => pg.evaluate(() => { const s = document.querySelector('.scroller'); return { x: s.scrollLeft, y: s.scrollTop, w: s.scrollWidth, cw: s.clientWidth }; });
let s = await scroll();
expect(s.w > s.cw, `拡大時は枠を超過しスクロール可能（${s.w} > ${s.cw}）`);
// ドラッグ移動：画像の余白（文字外）を左上へ
await pg.evaluate(() => { const s = document.querySelector('.scroller'); s.scrollLeft = s.scrollWidth / 4; s.scrollTop = s.scrollHeight / 4; });
const imageAt = () => pg.evaluate(() => { const r = document.querySelector('.zoomer').getBoundingClientRect(); return { x: r.left, y: r.top }; });
const start = await imageAt();
const from = { x: box.x + 30, y: box.y + box.height - 40 };
await pg.mouse.move(from.x, from.y); await pg.mouse.down();
await pg.mouse.move(from.x + 120, from.y - 80, { steps: 5 }); await pg.mouse.up(); await wait(pg, 100);
const end = await imageAt();
const dx = end.x - start.x, dy = end.y - start.y;
expect(Math.abs(dx - 120) < 2 && Math.abs(dy + 80) < 2, `ドラッグ量どおりに画像が移動（${dx.toFixed(1)}, ${dy.toFixed(1)}、本文画面の拡縮込み）`);
// 拡大の中心：枠の中心の点を維持
const centerPoint = () => pg.evaluate(() => {
  const s = document.querySelector('.scroller').getBoundingClientRect();
  const z = document.querySelector('.zoomer').getBoundingClientRect();
  return { x: (s.left + s.width / 2 - z.left) / z.width, y: (s.top + s.height / 2 - z.top) / z.height };
});
const c0 = await centerPoint();
await pg.getByRole('button', { name: l('image:zoom_in') }).click(); await wait(pg, 200);
const c1 = await centerPoint();
expect(Math.abs(c0.x - c1.x) < 0.01 && Math.abs(c0.y - c1.y) < 0.01, `拡大時に枠の中心の点を維持（${c0.x.toFixed(3)},${c0.y.toFixed(3)} → ${c1.x.toFixed(3)},${c1.y.toFixed(3)}）`);
if (out) await pg.screenshot({ path: `${out}/zoomed.png` });
await pg.keyboard.press('0'); await wait(pg, 200);
expect((await zoomText()) === '100%', `0 キーで全体表示（${await zoomText()}）`);

// 4. ← → のページ移動（複数ページの PDF）
await pg.evaluate((r) => {
  window.__mock.pick_input_files = ['C:\\docs\\report.pdf'];
  window.__mock.translate_document_page = { ...r, image_size: [2000, 1556], blocks: [{ source: 'Hello', translation: 'こんにちは', bbox: [100, 100, 400, 40], line_height: 40, colors: { background: [255, 0, 0], foreground: [0, 0, 0] }, same_language: false, align: 'left', lines: [[100, 100, 400, 40]] }] };
}, RESULT);
const pagesBefore = await pg.evaluate(() => window.__pages.length);
await openPdfFixture(pg, l);
await pg.getByText('/ 3').waitFor({ timeout: 5000 });
const at = () => pg.locator('.pager-at').inputValue();
await pg.keyboard.press('ArrowRight'); await wait(pg, 600);
expect((await at()) === '2', `→ キーで次ページ（${await at()}）`);
await pg.keyboard.press('ArrowRight'); await pg.keyboard.press('ArrowRight'); await wait(pg, 800);
expect((await at()) === '3', `→ キーの連打で末尾ページ（${await at()}）`);
await pg.keyboard.press('ArrowLeft'); await wait(pg, 600);
expect((await at()) === '2', `← キーで前ページ（${await at()}）`);
await pg.locator('.pager-at').focus(); await pg.keyboard.press('ArrowRight'); await wait(pg, 400);
expect((await at()) === '2', '入力欄の操作中は対象外');
await pg.locator('.pager-at').blur();

// 5. 一括翻訳：全ページを順次翻訳、テキスト出力
await pg.locator('[data-part="file-bar"]').getByRole('img', { name: l('file:batch_progress').replace('{done}', '3').replace('{total}', '3') }).waitFor({ timeout: 8000 });
await wait(pg, 500);
const translated = (await pg.evaluate(() => window.__pages.length)) - pagesBefore;
expect(translated === 3, `全 3 ページを 1 回ずつ翻訳（翻訳要求 ${translated} 件）`);
await pg.evaluate(() => { window.__mock.export_document_text = 'C:\\docs\\report.ja.txt'; });
await pg.getByRole('button', { name: l('common:export') }).click();
await pg.getByRole('menuitem', { name: l('file:text_both') }).click();
await pg.waitForFunction(() => window.__exported, null, { timeout: 3000 });
const exported = await pg.evaluate(() => window.__exported);
const heads = (exported.text.match(/^■ .*$/gm) ?? []).length;
expect(exported.name === 'report.ja.txt' && heads === 3, `テキスト出力（${exported.name}、見出し ${heads} 件）`);
if (out) await pg.screenshot({ path: `${out}/batch.png` });

// 翻訳済み PDF：全ページ（原寸）、訳文の箱を重ね描き
await pg.getByRole('button', { name: l('common:export') }).click();
await pg.getByRole('menuitem', { name: l('file:translated_pdf') }).click();
await pg.waitForFunction(() => window.__pdf, null, { timeout: 15000 });
const pdf = await pg.evaluate(async () => {
  const body = window.__pdf;
  const n = new DataView(body.buffer, body.byteOffset).getUint32(0, true);
  const meta = JSON.parse(new TextDecoder().decode(body.subarray(4, 4 + n)));
  const bytes = body.subarray(4 + n);
  let text = '';
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  // 先頭ページの画像（JPEG）：訳文の箱（背景色の塗り）の確認
  const start = bytes.indexOf(0xff, bytes.findIndex((b, i) => b === 0xff && bytes[i + 1] === 0xd8 && bytes[i + 2] === 0xff));
  let end = start;
  while (end < bytes.length - 1 && !(bytes[end] === 0xff && bytes[end + 1] === 0xd9)) end++;
  const bmp = await createImageBitmap(new Blob([bytes.subarray(start, end + 2)], { type: 'image/jpeg' }));
  const c = new OffscreenCanvas(bmp.width, bmp.height);
  const g = c.getContext('2d');
  g.drawImage(bmp, 0, 0);
  const k = bmp.width / 2000;
  const [r, gr, b] = g.getImageData(Math.round(490 * k), Math.round(135 * k), 1, 1).data;
  return { name: meta.name, header: text.slice(0, 5), b64: btoa(text), red: r > 200 && gr < 80 && b < 80, size: [bmp.width, bmp.height] };
});
expect(pdf.header === '%PDF-' && pdf.name === 'report.ja.pdf', `PDF 出力（${pdf.name}）`);
const doc = await PDFDocument.load(Buffer.from(pdf.b64, 'base64'));
if (out) writeFileSync(`${out}/translated.pdf`, Buffer.from(pdf.b64, 'base64'));
pdf.pages = doc.getPageCount();
pdf.boxes = doc.getPages().map((p) => { const { width, height } = p.getSize(); return [Math.round(width), Math.round(height)]; });
expect(pdf.pages === 3 && pdf.boxes.every(([w, h]) => w > 100 && w < 2000 && h > 100), `全 3 ページを原寸で配置（${pdf.pages} ページ、${pdf.boxes.map((x) => x.join('×')).join('・')}）`);
expect(pdf.red, `訳文の箱を重ね描き（先頭ページ ${pdf.size.join('×')}）`);

// 6. ペースト画像：回転で縦横を入替
await pasteImage(pg);
await pg.waitForFunction(() => window.__images.length > 0, null, { timeout: 5000 });
await pg.getByRole('button', { name: l('image:rotate') }).click();
await pg.waitForFunction(() => window.__images.length > 1, null, { timeout: 5000 });
const img = await pg.evaluate(() => window.__images.map((x) => x.size.join('×')));
expect(img[0] === '900×700' && img[1] === '700×900', `ペースト画像の回転（${img.join(' → ')}）`);
const paths = await pg.evaluate(() => window.__images.map((x) => x.path));
expect(paths.every((x) => x === null), 'ペースト画像は履歴へファイルの記録なし');
const turned = await pg.evaluate(() => window.__pages.filter((x) => x.page != null).every((x) => typeof x.turn === 'number'));
expect(turned, 'PDF のページの翻訳要求に回転を付与（履歴からの再表示用）');

// 7. 履歴から開く：保存済みの結果を表示（再翻訳なし）、音声・動画は一覧へ追加
const SAVED = {
  ...RESULT,
  image_size: [2000, 1556],
  target_language: 'ja',
  blocks: [{ source: 'Phone: 555-0123', translation: '保存済みの訳文', bbox: [100, 100, 600, 60], line_height: 40, colors: { background: [255, 255, 255], foreground: [0, 0, 0] }, same_language: false, align: 'left', lines: [[100, 100, 600, 60]] }]
};
const SHEET = { kind: 'sheet', path: 'C:\\docs\\saved.pdf', pages: [{ page: 1, turn: 0, result: SAVED }] };
const MEDIA_FILE = 2 ** 40 + 1;
const MEDIA = {
  kind: 'media',
  file: MEDIA_FILE,
  status: { phase: 'idle', name: '', duration_ms: null, done_ms: 0, ready_ms: 0, cues: 0, error: null, file: 0, queued: [], finished: [{ name: 'talk.mp4', file: MEDIA_FILE, phase: 'done', cues: 1, error: null, duration_ms: null, done_ms: 1500 }] }
};
const ctx2 = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1, reducedMotion: 'reduce' });
await ctx2.addInitScript(init('main', MOCK, JSON.stringify({ translate_document_page: RESULT, translate_image: RESULT, file_subtitle_cues: [{ start_ms: 0, end_ms: 1500, original: 'kept line', translated: '保存済みの字幕', model: null }] })));
await ctx2.addInitScript(RECORD);
await ctx2.addInitScript(`(() => {
  const ipc = window.__TAURI_INTERNALS__;
  const invoke = ipc.invoke.bind(ipc);
  ipc.invoke = async (cmd, a, o) => {
    if (cmd === 'read_pdf_file') return (await fetch('/__fixtures/document.pdf')).arrayBuffer();
    if (cmd === 'open_history_file') return a.id === 6 ? ${JSON.stringify(MEDIA)} : ${JSON.stringify(SHEET)};
    return invoke(cmd, a, o);
  };
})();`);
const hp = await ctx2.newPage();
await hp.goto(srv.url('/file/?history=5'));
await hp.getByText('保存済みの訳文').first().waitFor({ timeout: 8000 });
await wait(hp, 800);
const again = await hp.evaluate(() => window.__pages.filter((x) => x.page === 1).length);
expect(again === 0, `履歴の保存済みのページは再翻訳なし（先頭ページの翻訳要求 ${again} 件）`);
expect(!hp.url().includes('history='), `表示後に URL の指定を除去（${hp.url()}）`);
if (out) await hp.screenshot({ path: `${out}/history-sheet.png` });
await hp.goto(srv.url('/file/?history=6'));
await hp.getByText('保存済みの字幕').first().waitFor({ timeout: 8000 });
const bar = await hp.getByText('talk.mp4').first().isVisible().catch(() => false);
expect(bar, '音声・動画は終了済みのファイルとして表示（talk.mp4）');
if (out) await hp.screenshot({ path: `${out}/history-media.png` });
await ctx2.close();

await browser.close();
srv.close();
if (failures.length) {
  console.error(`違反 ${failures.length} 件`);
  process.exit(1);
}
console.log('違反なし');
