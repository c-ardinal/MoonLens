// ホーム画面：複数のウィンドウ寸法での撮影（魔法陣と情報欄の配置確認）。
import { serve, init, MOCK, launch, wait } from './harness.mjs';
const out = process.argv[2];
const SIZES = (process.argv[3] ?? '1106x693,2212x693,1106x1871,1280x800,1120x700,800x600,1920x1040,1000x500,2560x1400,700x1100').split(',');
const srv = await serve('build');
const browser = await launch();
for (const s of SIZES) {
  const [w, h] = s.split('x').map(Number);
  const ctx = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 1, reducedMotion: 'reduce' });
  await ctx.addInitScript(init('main', MOCK));
  const pg = await ctx.newPage();
  await pg.goto(srv.url('/'));
  await wait(pg, 1500);
  await pg.screenshot({ path: `${out}/home-${s}.png` });
  await ctx.close();
}
await browser.close();
srv.close();
