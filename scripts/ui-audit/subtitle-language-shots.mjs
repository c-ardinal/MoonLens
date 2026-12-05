// 音声翻訳の翻訳先切替の画面保存。
// 使用：node scripts/ui-audit/subtitle-language-shots.mjs build [--out .shots]
import { args, serve, init, launch, wait, MOCK } from './harness.mjs';

const { opt, rest } = args();
const out = opt('--out') ?? '.shots';
const root = rest[0] ?? 'build';
const srv = await serve(root);
const browser = await launch();
// 翻訳先の変更要求を記録
const record = `(() => { const o = window.__TAURI_INTERNALS__.invoke; window.__calls = [];
  window.__TAURI_INTERNALS__.invoke = async (cmd, a) => {
    if (cmd === 'set_subtitle_language') { window.__calls.push(a.targetLanguage); return null; }
    return o(cmd, a);
  }; })();`;
const page = async (label, route, w, h) => {
  const ctx = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 2, reducedMotion: 'reduce' });
  await ctx.addInitScript(init(label, MOCK, JSON.stringify({ window_attachment: { target: null, dock: null, pinned: false } })));
  await ctx.addInitScript(record);
  const pg = await ctx.newPage();
  await pg.goto(srv.url(route)); await wait(pg, 1500);
  return pg;
};
const emitTo = (pg) => (p) => pg.evaluate((p) => window.__emit('moonlens://subtitle', { window: 'subtitle', ...p }), p);

for (const [w, h] of [[900, 190], [480, 160]]) {
  const pg = await page('subtitle', '/subtitle/', w, h);
  const emit = emitTo(pg);
  await emit({ kind: 'started', device: 'スピーカー', source: { kind: 'system' } });
  await emit({ kind: 'chunk', id: 1, original: 'And so, my fellow Americans,', translated: 'そして、同胞であるアメリカ国民の皆さん、', language: 'ja' });
  await wait(pg, 200); await pg.screenshot({ path: `${out}/subtitle-${w}-ja.png` });
  const select = pg.locator('select.mine');
  if (await select.isVisible()) {
    await select.selectOption('ko');
    await emit({ kind: 'chunk', id: 2, original: 'ask not what your country can do for you', translated: '나라가 여러분을 위해 무엇을 할 수 있는지 묻지 말고', language: 'ko' });
    await wait(pg, 200); await pg.screenshot({ path: `${out}/subtitle-${w}-ko.png` });
    console.log(`subtitle ${w}: set_subtitle_language`, await pg.evaluate(() => window.__calls));
  } else console.log(`subtitle ${w}: 翻訳先の選択は非表示（狭幅）`);
  await pg.context().close();
}

{
  const pg = await page('subtitle', '/subtitle/', 900, 220);
  const emit = emitTo(pg);
  await emit({ kind: 'started', device: 'マイク', source: { kind: 'microphone' } });
  await emit({ kind: 'chunk', id: 1, original: 'Where is the station?', translated: '駅はどこですか？', speaker: 'partner', language: 'ja' });
  await wait(pg, 200);
  await pg.locator('select.mine').selectOption('en');
  await wait(pg, 200); await pg.screenshot({ path: `${out}/conversation-own-en.png` });
  console.log('conversation: set_subtitle_language', await pg.evaluate(() => window.__calls),
    'partner options', await pg.locator('select.their option').allTextContents());
  await pg.context().close();
}

await browser.close(); srv.close();
