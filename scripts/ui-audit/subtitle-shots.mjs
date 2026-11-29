// 音声翻訳の記録の画面保存：詳細・右クリックメニュー（出力の子メニュー）を 2 寸法で保存。
// 使用：node scripts/ui-audit/subtitle-shots.mjs build [--out .shots]
import { args, serve, init, MOCK, launch, wait } from './harness.mjs';

const { opt, rest } = args();
const out = opt('--out') ?? '.shots';
const root = rest[0] ?? 'build';
const srv = await serve(root);
const browser = await launch();
for (const [w, h] of [[1280, 800], [720, 480]]) {
  const ctx = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 2, reducedMotion: 'reduce' });
  await ctx.addInitScript(init('main', MOCK));
  const pg = await ctx.newPage();
  await pg.goto(srv.url('/history/')); await wait(pg, 1200);
  const item = pg.locator('li button').filter({ hasText: '音声翻訳' }).first();
  await item.click();
  await pg.getByText('音源：').first().waitFor(); await wait(pg, 300);
  await pg.screenshot({ path: `${out}/record-${w}x${h}.png` });
  await item.click({ button: 'right' });
  await pg.locator('.ctx-menu').getByRole('menuitem', { name: 'SRT 出力' }).hover();
  await pg.locator('.ctx-menu').nth(1).waitFor(); await wait(pg, 200);
  await pg.screenshot({ path: `${out}/menu-${w}x${h}.png` });
  await ctx.close();
}
await browser.close(); srv.close();
