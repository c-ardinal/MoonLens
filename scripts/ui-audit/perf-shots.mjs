// 性能表示と開発者設定の画面写真（確認用）。
// 使用：node scripts/ui-audit/perf-shots.mjs <build> <出力先>
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { MOCK, init, launch, serve, wait } from './harness.mjs';

const [root = 'build', out = 'perf-shots'] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const MB = 1_048_576;
const sample = (gpu) => ({
  cpu_percent: 23.6,
  app_bytes: 182 * MB,
  model_bytes: 1240 * MB,
  webview_bytes: 296 * MB,
  gpu_percent: gpu ? 41 : null,
  vram_bytes: gpu ? 2.4 * 1024 * MB : null
});
const mock = (on, gpu = true) => {
  const m = JSON.parse(MOCK);
  for (const k of ['get_settings', 'get_default_settings']) m[k].developer = { ...m[k].developer, perf_overlay: k === 'get_settings' && on };
  m.perf_sample = sample(gpu);
  return JSON.stringify(m);
};

const srv = await serve(root);
const browser = await launch();
const shot = async (name, path, { on = true, gpu = true, query = null } = {}) => {
  const pg = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 });
  await pg.addInitScript(init('main', mock(on, gpu)));
  await pg.goto(srv.url(path));
  await wait(pg, 1500);
  if (query != null) {
    await pg.fill('#settings-search', query);
    await wait(pg, 600);
  }
  await pg.screenshot({ path: join(out, `${name}.png`) });
  await pg.close();
};

await shot('home-overlay', '/');
await shot('home-overlay-nogpu', '/', { gpu: false });
await shot('settings-word-partial', '/settings/', { on: false, query: 'Shub-Niggurat' });
await shot('settings-word-exact', '/settings/', { on: false, query: 'Shub-Niggurath' });
// 開発者の分類を選択（表示 ON）
{
  const pg = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 });
  await pg.addInitScript(init('main', mock(true)));
  await pg.goto(srv.url('/settings/'));
  await wait(pg, 1500);
  await pg.fill('#settings-search', 'Shub-Niggurath');
  await wait(pg, 400);
  await pg.locator('nav .tab').last().click();
  await wait(pg, 800);
  await pg.screenshot({ path: join(out, 'settings-developer.png') });
  // 通知の退避：仮の通知を挿入して位置を確認
  await pg.evaluate(() => {
    const el = document.querySelector('.toaster');
    const t = document.createElement('div');
    t.className = 'toast';
    t.style.cssText = 'pointer-events:auto;background:var(--ml-px-black);color:var(--ml-px-cream);padding:12px 16px;border:2px solid var(--ml-px-amber)';
    t.textContent = '通知';
    el.appendChild(t);
  });
  await wait(pg, 300);
  await pg.screenshot({ path: join(out, 'toast-above.png') });
  await pg.close();
}
await browser.close();
srv.close();
