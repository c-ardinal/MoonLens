// 診断情報の出力（開発者設定）の画面写真（確認用）。
// 使用：node scripts/ui-audit/diagnostics-shots.mjs <build> <出力先>
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { MOCK, init, launch, serve, wait } from './harness.mjs';

const [root = 'build', out = 'diagnostics-shots'] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const mock = () => {
  const m = JSON.parse(MOCK);
  for (const k of ['get_settings', 'get_default_settings']) m[k].developer = { perf_overlay: false };
  m.export_diagnostics = 'C:\\Users\\me\\Downloads\\MoonLens-diagnostics-20261203-214500.zip';
  return JSON.stringify(m);
};

const srv = await serve(root);
const browser = await launch();
const pg = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 });
await pg.addInitScript(init('main', mock()));
await pg.goto(srv.url('/settings/'));
await wait(pg, 1500);
await pg.fill('#settings-search', 'Shub-Niggurath');
await wait(pg, 400);
await pg.locator('nav .tab').last().click();
await wait(pg, 800);
await pg.screenshot({ path: join(out, 'developer-general.png') });
await pg.locator('.subtab').last().click();
await wait(pg, 800);
await pg.screenshot({ path: join(out, 'developer-diagnostics.png') });
await pg.locator('.sbtn').last().click();
await wait(pg, 900);
await pg.screenshot({ path: join(out, 'developer-diagnostics-done.png') });
await browser.close();
srv.close();
