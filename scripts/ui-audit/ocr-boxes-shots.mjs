// 文字認識の検出枠（開発者設定）の画面写真（確認用）。
// 使用：node scripts/ui-audit/ocr-boxes-shots.mjs <build> <出力先>
// ウィンドウ翻訳の本体の背後へ原文の見本を描画し、その位置から段落・OCR 行を生成して受信を再現。
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { launch, init, serve, wait } from './harness.mjs';

const [root = 'build', out = 'ocr-boxes-shots'] = process.argv.slice(2);
mkdirSync(out, { recursive: true });

// 原文の見本（CSS px）。block：段落番号（null＝認識漏れ）、conf：OCR の信頼度。
const SOURCE = [
  { text: 'Chapter 3 — The Lighthouse', x: 24, y: 18, size: 22, block: 0, conf: 0.98 },
  { text: 'The keeper climbed the stairs', x: 24, y: 64, size: 16, block: 1, conf: 0.96 },
  { text: 'and lit the lamp', x: 262, y: 64, size: 16, block: 1, conf: 0.91 },
  { text: 'as the storm rolled in from the sea.', x: 24, y: 88, size: 16, block: 1, conf: 0.93 },
  { text: 'No ship would pass tonight.', x: 24, y: 112, size: 16, block: 1, conf: 0.62 },
  { text: '"Is anyone out there?"', x: 24, y: 158, size: 16, block: 2, conf: 0.88 },
  { text: 'he called into the dark.', x: 24, y: 182, size: 16, block: 2, conf: 0.79 },
  { text: 'Press [E] to continue', x: 420, y: 240, size: 13, block: null, conf: 0 }
];
const TRANSLATIONS = ['第 3 章 灯台', '灯台守は階段を上り、ランプを灯した。海から嵐が迫っていた。今夜は船も通らない。', '「誰かいるのか？」彼は闇へ呼びかけた。'];

const mock = (on) =>
  JSON.stringify({
    get_settings: {
      appearance: { ui_language: 'ja' },
      subtitle: { target_language: 'ja', show_original: true, font_size_px: 22 },
      hotkeys: {},
      developer: { enabled: on, ocr_boxes: on }
    },
    list_lens_windows: [{ id: 'lens-1', target_language: 'ja' }],
    refresh_lens: true,
    subtitle_state: false,
    window_attachment: { target: null, dock: null, pinned: false },
    stream_state: { supported: true, active: false, title: null }
  });

const srv = await serve(root);
const browser = await launch();
const shot = async (name, { on = true, original = false } = {}) => {
  const ctx = await browser.newContext({ viewport: { width: 640, height: 320 }, deviceScaleFactor: 2, reducedMotion: 'reduce' });
  await ctx.addInitScript(init('lens-1', '{}', mock(on)));
  const pg = await ctx.newPage();
  await pg.goto(srv.url('/lens/?id=lens-1'));
  await wait(pg, 900);
  const blocks = await pg.evaluate(
    ([source, translations]) => {
      const body = document.querySelector('section.body');
      const scene = document.createElement('div');
      scene.style.cssText = 'position:absolute;inset:0;background:linear-gradient(#1d2433,#2b3345);z-index:-1';
      body.style.zIndex = '0';
      body.prepend(scene);
      const dpr = window.devicePixelRatio;
      const base = body.getBoundingClientRect();
      const read = source.map((s) => {
        const el = document.createElement('span');
        el.textContent = s.text;
        el.style.cssText = `position:absolute;left:${s.x}px;top:${s.y}px;font:600 ${s.size}px/1.2 Georgia,serif;color:#f1ead8;white-space:nowrap`;
        scene.appendChild(el);
        const r = el.getBoundingClientRect();
        return { ...s, bbox: [(r.left - base.left) * dpr, (r.top - base.top) * dpr, r.width * dpr, r.height * dpr] };
      });
      const union = (rs) => {
        const x0 = Math.min(...rs.map((r) => r[0]));
        const y0 = Math.min(...rs.map((r) => r[1]));
        const x1 = Math.max(...rs.map((r) => r[0] + r[2]));
        const y1 = Math.max(...rs.map((r) => r[1] + r[3]));
        return [x0, y0, x1 - x0, y1 - y0];
      };
      return translations.map((translation, i) => {
        const mine = read.filter((r) => r.block === i);
        const rows = [];
        for (const r of mine) {
          const same = rows.find((row) => Math.abs(row[0].y - r.y) < 4);
          if (same) same.push(r);
          else rows.push([r]);
        }
        return {
          source: mine.map((r) => r.text).join(' '),
          translation,
          bbox: union(mine.map((r) => r.bbox)),
          line_height: mine[0].bbox[3],
          colors: { background: [36, 43, 60], foreground: [241, 234, 216] },
          lines: rows.map((row) => union(row.map((r) => r.bbox))),
          ocr: mine.map((r) => ({ bbox: r.bbox, confidence: r.conf }))
        };
      });
    },
    [SOURCE, TRANSLATIONS]
  );
  await pg.evaluate((blocks) => window.__emit('moonlens://lens-live', { kind: 'blocks', blocks, translating: false, provider: 'PLaMo', via_cloud: false, language: 'ja' }), blocks);
  if (original) await pg.evaluate(() => window.__emit('moonlens://lens-peek', true));
  await wait(pg, 500);
  await pg.screenshot({ path: join(out, `${name}.png`) });
  await ctx.close();
};

await shot('off', { on: false });
await shot('on-translated');
await shot('on-original', { original: true });
await browser.close();
srv.close();
