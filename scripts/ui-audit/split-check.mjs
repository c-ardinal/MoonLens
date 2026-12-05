// ファイル翻訳の左右の幅の検査：境界のドラッグ・キー操作・ダブルクリック、種類別（画像・PDF・動画・音声）の
// 比率の保存と復元、ウィンドウ寸法の変更後の比率の維持。違反時は終了コード 1。
// 使用：node scripts/ui-audit/split-check.mjs build [--out .shots]
import { mkdirSync } from 'node:fs';
import { args, serve, init, MOCK, launch, wait, label, openPdfFixture, pasteImage, IMAGE_RESULT, PDF_RESULT } from './harness.mjs';

const l = label('ja');
const { opt, rest } = args();
const out = opt('--out');
const root = rest[0] ?? 'build';
if (out) mkdirSync(out, { recursive: true });
const srv = await serve(root);
const browser = await launch();
const failures = [];
const expect = (ok, what) => { console.log(`${ok ? 'OK  ' : 'NG  '}${what}`); if (!ok) failures.push(what); };
const near = (a, b, tol = 0.015) => Math.abs(a - b) <= tol;

/** 保存要求の記録・設定値への反映（`set_file_split`）。保存値はページの再表示後も維持（config.toml の代替）。 */
const RECORD = `(() => {
  const ipc = window.__TAURI_INTERNALS__;
  const invoke = ipc.invoke.bind(ipc);
  const app = window.__mock.get_settings.appearance;
  const kept = () => JSON.parse(localStorage.getItem('__split') || '{}');
  app.file_split = { ...app.file_split, ...kept() };
  window.__saved = [];
  ipc.invoke = async (cmd, body, opts) => {
    if (cmd === 'set_file_split') {
      window.__saved.push([body.kind, body.ratio]);
      localStorage.setItem('__split', JSON.stringify({ ...kept(), [body.kind]: body.ratio }));
      app.file_split = { ...app.file_split, [body.kind]: body.ratio };
      return null;
    }
    return invoke(cmd, body, opts);
  };
})();`;

/** 左側の比率（境界を除く幅に対する左側の幅）。 */
const share = (pg) => pg.evaluate(() => {
  const box = document.querySelector('.split');
  const [a, , b] = [...box.children].filter((e) => e.getBoundingClientRect().width > 0 && getComputedStyle(e).position !== 'absolute');
  const w = (e) => e.getBoundingClientRect().width;
  return w(a) / (w(a) + w(b));
});
const handle = (pg) => pg.getByRole('separator', { name: l('file:display_width') });
const saved = (pg) => pg.evaluate(() => window.__saved);
/** 境界を左側の比率 `r` の位置までドラッグ。 */
async function dragTo(pg, r) {
  const box = await pg.locator('.split').boundingBox();
  const h = await handle(pg).boundingBox();
  const room = box.width - h.width;
  await pg.mouse.move(h.x + h.width / 2, h.y + h.height / 2);
  await pg.mouse.down();
  await pg.mouse.move(box.x + room * r + h.width / 2, h.y + h.height / 2, { steps: 8 });
  await pg.mouse.up();
}

const settings = JSON.parse(MOCK).get_settings;
const MEDIA = { file_subtitle_media: '/__fixtures/player.webm', file_subtitle_cues: [] };
const media = (name) => ({ status: { phase: 'done', name, duration_ms: 12_000, done_ms: 12_000, ready_ms: 12_000, cues: 0, error: null, file: 1, queued: [], finished: [] }, cue: null });

const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1, reducedMotion: 'reduce' });
await ctx.addInitScript(init('main', MOCK, JSON.stringify({ ...IMAGE_RESULT, ...PDF_RESULT, ...MEDIA, get_settings: settings })));
await ctx.addInitScript(RECORD);

// 画像：既定 0.6 → ドラッグで 0.4 → 保存
let pg = await ctx.newPage();
await pg.goto(srv.url('/file/')); await wait(pg, 1000);
await pasteImage(pg); await pg.getByText('Phone: 555-0123').first().waitFor({ timeout: 5000 });
expect(near(await share(pg), 0.6), `画像：既定の比率 0.6（${(await share(pg)).toFixed(3)}）`);
await dragTo(pg, 0.4); await wait(pg, 600);
expect(near(await share(pg), 0.4), `画像：ドラッグで 0.4（${(await share(pg)).toFixed(3)}）`);
expect(JSON.stringify(await saved(pg)) === '[["image",0.4]]', `画像：比率を保存（${JSON.stringify(await saved(pg))}）`);
if (out) await pg.screenshot({ path: `${out}/image-0.4-1280x800.png` });
// キー操作：→ 2 回＋Shift＋←
await handle(pg).focus();
await pg.keyboard.press('ArrowRight'); await pg.keyboard.press('ArrowRight'); await pg.keyboard.press('Shift+ArrowLeft'); await wait(pg, 600);
expect(near(await share(pg), 0.34), `画像：キー操作で 0.34（${(await share(pg)).toFixed(3)}）`);
expect((await saved(pg)).at(-1)?.[1] === 0.34 && (await saved(pg)).length === 2, `画像：連続のキー操作は 1 回の保存（${JSON.stringify(await saved(pg))}）`);
// ダブルクリックで既定へ
await handle(pg).dblclick(); await wait(pg, 600);
expect(near(await share(pg), 0.6), `画像：ダブルクリックで既定の 0.6（${(await share(pg)).toFixed(3)}）`);
await dragTo(pg, 0.45); await wait(pg, 600);
// ウィンドウ寸法の変更：比率を維持
await pg.setViewportSize({ width: 1120, height: 700 }); await wait(pg, 300);
expect(near(await share(pg), 0.45), `画像：1120x700 でも 0.45（${(await share(pg)).toFixed(3)}）`);
await pg.close();

// 再表示：画像は保存済みの 0.45、PDF は既定の 0.6（種類別）
pg = await ctx.newPage(); await pg.setViewportSize({ width: 1920, height: 1080 });
await pg.goto(srv.url('/file/')); await wait(pg, 1000);
await pasteImage(pg); await pg.getByText('Phone: 555-0123').first().waitFor({ timeout: 5000 });
expect(near(await share(pg), 0.45), `画像：再表示・1920x1080 で 0.45 を復元（${(await share(pg)).toFixed(3)}）`);
await pg.close();
pg = await ctx.newPage();
await pg.goto(srv.url('/file/')); await wait(pg, 1000);
await openPdfFixture(pg, l); await pg.locator('[data-part="image-pager"]').waitFor({ timeout: 5000 }); await wait(pg, 300);
expect(near(await share(pg), 0.6), `PDF：画像と独立に既定の 0.6（${(await share(pg)).toFixed(3)}）`);
await dragTo(pg, 0.7); await wait(pg, 600);
expect((await saved(pg)).at(-1)?.join() === 'pdf,0.7', `PDF：pdf として保存（${JSON.stringify((await saved(pg)).at(-1))}）`);
if (out) await pg.screenshot({ path: `${out}/pdf-0.7-1280x800.png` });
await pg.close();

// 動画：既定 0.66、右側の最小幅（16rem）を確保
pg = await ctx.newPage();
await pg.goto(srv.url('/file/')); await wait(pg, 1000);
await pg.evaluate((u) => window.__emit('moonlens://file-subtitle', u), media('keynote.webm'));
await pg.locator('video').waitFor({ timeout: 3000 }); await wait(pg, 800);
expect(near(await share(pg), 0.66), `動画：既定の比率 0.66（${(await share(pg)).toFixed(3)}）`);
await dragTo(pg, 0.95); await wait(pg, 600);
const right = await pg.locator('section.cues').boundingBox();
// 右端までのドラッグ：右側は最小幅（16rem、本文の CSS zoom を反映した描画後の寸法）と比率の下限 0.2 の大きい側
const min = await pg.evaluate(() => {
  const box = document.querySelector('.split');
  const r = box.getBoundingClientRect();
  const zoom = r.width / box.offsetWidth;
  const handle = document.querySelector('.split [role=separator]').getBoundingClientRect().width;
  return Math.max(16 * parseFloat(getComputedStyle(document.documentElement).fontSize) * zoom, (r.width - handle) * 0.2);
});
expect(Math.abs(right.width - min) < 2, `動画：右端までのドラッグで右側は下限の幅（${right.width.toFixed(0)} px、下限 ${min.toFixed(0)} px）`);
// 右側が最小幅の状態：左側が残りの幅を充填（右端の余白なし）
await handle(pg).focus(); await pg.keyboard.press('End'); await wait(pg, 600);
const fill = await pg.evaluate(() => {
  const box = document.querySelector('.split').getBoundingClientRect();
  const end = document.querySelector('section.cues').getBoundingClientRect();
  return box.right - end.right;
});
expect(Math.abs(fill) < 1, `動画：右側の最小幅の状態で余白なし（右端の差 ${fill.toFixed(1)} px）`);
// 狭いウィンドウ（最小幅が比率の下限より大）：ドラッグは最小幅まで到達
await pg.setViewportSize({ width: 900, height: 640 }); await wait(pg, 300);
await dragTo(pg, 0.95); await wait(pg, 600);
const narrow = await pg.evaluate(() => {
  const box = document.querySelector('.split');
  const zoom = box.getBoundingClientRect().width / box.offsetWidth;
  return { right: document.querySelector('section.cues').getBoundingClientRect().width, min: 16 * parseFloat(getComputedStyle(document.documentElement).fontSize) * zoom };
});
expect(Math.abs(narrow.right - narrow.min) < 2, `動画：900x640 で右側は最小幅まで（${narrow.right.toFixed(0)} px、最小 ${narrow.min.toFixed(0)} px）`);
await pg.setViewportSize({ width: 1280, height: 800 }); await wait(pg, 300);
// 左端（Home）：再生画面の操作バーは 1 行に収容、シークバーの幅を確保
await handle(pg).focus(); await pg.keyboard.press('Home'); await wait(pg, 600);
const bar = await pg.evaluate(() => {
  const c = document.querySelector('.controls');
  return { over: c.scrollWidth - c.clientWidth, seek: document.querySelector('.seek').getBoundingClientRect().width };
});
expect(bar.over <= 0 && bar.seek >= 40, `動画：左端でも操作バーは収容（超過 ${bar.over} px、シークバー ${bar.seek.toFixed(0)} px）`);
// 左端（Home）後の → は表示上の位置から即時に移動（最小幅で補正済みの比率が起点）
const before = await share(pg);
await pg.keyboard.press('ArrowRight'); await wait(pg, 300);
const after = await share(pg);
expect(after - before > 0.01, `動画：左端から → で即時に移動（${before.toFixed(3)} → ${after.toFixed(3)}）`);
expect((await saved(pg)).at(-1)?.[0] === 'video', `動画：video として保存（${JSON.stringify((await saved(pg)).at(-1))}）`);
if (out) await pg.screenshot({ path: `${out}/video-max-1280x800.png` });
await pg.close();

// 音声：拡張子で音声と判定、動画と独立
pg = await ctx.newPage();
await pg.goto(srv.url('/file/')); await wait(pg, 1000);
await pg.evaluate((u) => window.__emit('moonlens://file-subtitle', u), media('podcast.mp3'));
await pg.locator('video').waitFor({ timeout: 3000 }); await wait(pg, 800);
expect(near(await share(pg), 0.66), `音声：動画と独立に既定の 0.66（${(await share(pg)).toFixed(3)}）`);
await dragTo(pg, 0.5); await wait(pg, 600);
expect((await saved(pg)).at(-1)?.join() === 'audio,0.5', `音声：audio として保存（${JSON.stringify((await saved(pg)).at(-1))}）`);
await pg.close();

await browser.close();
srv.close();
if (failures.length) { console.log(`違反 ${failures.length} 件`); process.exit(1); }
console.log('違反なし');
