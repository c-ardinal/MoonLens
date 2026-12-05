// README 用の画像の生成：ロゴ（ホーム左上・スプラッシュと同一の描画）と画面写真。
// 使用：npm run build && node scripts/readme-assets.mjs [build]
// 出力：docs/images/readme/（logo.png、<画面>.<言語>.png）
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { HERE, serve, init, mockWith, launch, wait, walkMain } from './ui-audit/harness.mjs';

const OUT = join(HERE, '../../docs/images/readme');
/** ロゴの拡大率（1 ドット＝表示 2px の整数倍）。 */
const LOGO_SCALE = 6;
/** 保存対象の状態（walkMain の状態名 → 出力名）。 */
const SHOTS = { home: 'home', 'translate-result': 'text', 'image-result': 'file-image' };

const root = process.argv[2] ?? 'build';
mkdirSync(OUT, { recursive: true });
const srv = await serve(root);
const browser = await launch();

// ロゴ：PixelLogo の canvas を等倍で取得し、最近傍補間で拡大（余白は字面の外接矩形で除去）
{
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  await ctx.addInitScript(init('main', mockWith('medium', 'ja')));
  const pg = await ctx.newPage();
  await pg.goto(srv.url('/'));
  await wait(pg, 2000);
  const url = await pg.evaluate((k) => {
    const src = document.querySelector('.logo canvas');
    const px = src.getContext('2d').getImageData(0, 0, src.width, src.height).data;
    let x0 = src.width, y0 = src.height, x1 = -1, y1 = -1;
    for (let y = 0; y < src.height; y++)
      for (let x = 0; x < src.width; x++)
        if (px[(y * src.width + x) * 4 + 3]) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
    const w = x1 - x0 + 1, h = y1 - y0 + 1;
    const dst = document.createElement('canvas');
    dst.width = w * k;
    dst.height = h * k;
    const c = dst.getContext('2d');
    c.imageSmoothingEnabled = false;
    c.drawImage(src, x0, y0, w, h, 0, 0, w * k, h * k);
    return dst.toDataURL('image/png');
  }, LOGO_SCALE);
  writeFileSync(join(OUT, 'logo.png'), Buffer.from(url.split(',')[1], 'base64'));
  await ctx.close();
}

// 画面写真：UI 監査と同一の IPC モックで主要画面を巡回
for (const lang of ['ja', 'en']) {
  await walkMain(browser, srv.url, { width: 1280, height: 800, scale: 1, lang }, async (pg, state) => {
    if (SHOTS[state]) await pg.screenshot({ path: join(OUT, `${SHOTS[state]}.${lang}.png`) });
  });
}

await browser.close();
srv.close();
console.log(`出力：${OUT}`);
