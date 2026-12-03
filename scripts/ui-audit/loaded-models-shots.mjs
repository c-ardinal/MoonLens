// 読込済モデルの一覧（設定 › 開発者）の画面写真（確認用）。
// 使用：node scripts/ui-audit/loaded-models-shots.mjs <build> <出力先>
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { MOCK, init, launch, serve, wait } from './harness.mjs';

const [root = 'build', out = 'loaded-models-shots'] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const MB = 1_048_576;
const GPU = 'Vulkan0: NVIDIA GeForce RTX 4080';
const models = [
  {
    id: 1,
    role: 'translation',
    name: 'plamo-3-translate-2b-Q4_K_M.gguf',
    device: { gpu: GPU, layers: [33, 33], runtime: null },
    ram_bytes: 212 * MB,
    vram: { bytes: 1.6 * 1024 * MB, estimated: true },
    state: { kind: 'waiting' }
  },
  {
    id: 2,
    role: 'general',
    name: 'gemma-3-4b-it-Q4_K_M.gguf',
    device: { gpu: GPU, layers: [20, 35], runtime: null },
    ram_bytes: 1.3 * 1024 * MB,
    vram: { bytes: 1.4 * 1024 * MB, estimated: true },
    state: { kind: 'busy' }
  },
  {
    id: 3,
    role: 'speech',
    name: 'ggml-large-v3-turbo-q5_0.bin',
    device: { gpu: GPU, layers: null, runtime: null },
    ram_bytes: 96 * MB,
    vram: { bytes: 610 * MB, estimated: false },
    state: { kind: 'idle', idle_secs: 200, release_in_secs: null }
  },
  {
    id: 4,
    role: 'ocr',
    name: 'PP-OCRv6',
    device: { gpu: 'DirectML', layers: null, runtime: null },
    ram_bytes: 148 * MB,
    vram: { bytes: 240 * MB, estimated: false },
    state: { kind: 'idle', idle_secs: 185, release_in_secs: 415 }
  },
  {
    id: 5,
    role: 'align',
    name: 'LaBSE',
    device: { gpu: null, layers: null, runtime: 'ONNX Runtime' },
    ram_bytes: 512 * MB,
    vram: null,
    state: { kind: 'releasing' }
  }
];
const mock = (list) => {
  const m = JSON.parse(MOCK);
  for (const k of ['get_settings', 'get_default_settings']) m[k].developer = { perf_overlay: false };
  m.loaded_models = list;
  return JSON.stringify(m);
};

const srv = await serve(root);
const browser = await launch();
for (const [name, list, size] of [
  ['list-1280x800', models, { width: 1280, height: 800 }],
  ['list-1120x700', models, { width: 1120, height: 700 }],
  ['empty', [], { width: 1280, height: 800 }]
]) {
  const pg = await browser.newPage({ viewport: size, deviceScaleFactor: 2 });
  await pg.addInitScript(init('main', mock(list)));
  await pg.goto(srv.url('/settings/'));
  await wait(pg, 1500);
  await pg.fill('#settings-search', 'Shub-Niggurath');
  await wait(pg, 400);
  await pg.locator('nav .tab').last().click();
  await wait(pg, 600);
  await pg.locator('.subtab').last().click();
  await wait(pg, 1200);
  await pg.screenshot({ path: join(out, `${name}.png`) });
  if (list.length > 0) {
    // 後半の行：一覧を末尾まで移動し、2 行目へ選択帯を表示
    await pg.locator('.scroll').evaluate((el) => (el.scrollTop = el.scrollHeight));
    await pg.locator('[data-row="loaded-model:4"]').hover();
    await wait(pg, 400);
    await pg.screenshot({ path: join(out, `${name}-end.png`) });
  }
  await pg.close();
}
await browser.close();
srv.close();
