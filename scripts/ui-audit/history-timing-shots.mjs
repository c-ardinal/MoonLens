// 履歴詳細の処理時間の内訳（開発者機能）の画面写真（確認用）。
// 使用：node scripts/ui-audit/history-timing-shots.mjs <build> <出力先>
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { MOCK, init, launch, serve, wait } from './harness.mjs';

const [root = 'build', out = 'history-timing-shots'] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const none = { capture_ms: null, ocr_ms: null, decode_ms: null, translate_ms: null };
const base = JSON.parse(MOCK).list_history;
const CASES = {
  lens: { ...base[0], timing: { ...none, capture_ms: 42, ocr_ms: 318, translate_ms: 1264 } },
  text: { ...base[1], timing: { ...none, translate_ms: 486 } },
  qr: {
    ...base[0],
    id: 901,
    kind: 'qr',
    source_text: null,
    result_text: 'https://example.com/menu',
    model: null,
    timing: { ...none, decode_ms: 6 }
  }
};
const mock = (entry, on) => {
  const m = JSON.parse(MOCK);
  for (const k of ['get_settings', 'get_default_settings']) m[k].developer = { enabled: k === 'get_settings' && on };
  m.list_history = [entry, ...base.filter((e) => e.id !== entry.id)];
  m.get_history_entry = entry;
  return JSON.stringify(m);
};

const srv = await serve(root);
const browser = await launch();
const shot = async (name, entry, on = true) => {
  const pg = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 });
  await pg.addInitScript(init('main', mock(entry, on)));
  await pg.goto(srv.url('/history/'));
  await wait(pg, 1500);
  await pg.screenshot({ path: join(out, `${name}.png`) });
  await pg.close();
};
for (const [name, entry] of Object.entries(CASES)) await shot(name, entry);
await shot('lens-off', CASES.lens, false);
await browser.close();
srv.close();
