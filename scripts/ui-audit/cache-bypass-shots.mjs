// 訳文キャッシュの不使用（開発者設定）の画面写真（確認用）。
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { MOCK, init, launch, serve, wait } from './harness.mjs';

const [root = 'build', out = 'cache-bypass-shots'] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const srv = await serve(root);
const browser = await launch();
for (const [name, dev, on] of [['dev-off', false, true], ['dev-on-off', true, false], ['dev-on-on', true, true]]) {
  const m = JSON.parse(MOCK);
  for (const k of ['get_settings', 'get_default_settings']) m[k].developer = { enabled: k === 'get_settings' && dev };
  m.translation_cache_bypassed = on;
  const pg = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 });
  await pg.addInitScript(init('main', JSON.stringify(m)));
  await pg.goto(srv.url('/settings/'));
  await wait(pg, 1500);
  await pg.fill('#settings-search', 'Shub-Niggurath');
  await wait(pg, 400);
  await pg.locator('nav .tab').last().click();
  await wait(pg, 800);
  await pg.locator('[data-row="session.translation_cache_bypass"]').hover();
  await wait(pg, 600);
  await pg.screenshot({ path: join(out, `${name}.png`) });
  await pg.close();
}
await browser.close();
srv.close();
