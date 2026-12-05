// UI 監査の共通基盤：`vite build` の出力の配信、IPC モック、ヘッドレス Chromium、違反の集計。
import { createRequire } from 'node:module';
import { createServer } from 'node:http';
import { existsSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { dirname, extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const { chromium } = createRequire(import.meta.url)('playwright');
export const HERE = dirname(fileURLToPath(import.meta.url));
export const MOCK = readFileSync(join(HERE, 'mock.json'), 'utf8');
/** 英語辞書（日本語の原文 → 英訳）。 */
/** 言語ファイル（locales/<言語コード>.json）。 */
export const dict = (lang) => JSON.parse(readFileSync(join(HERE, `../../locales/${lang}.json`), 'utf8'));
/** 表示言語の文言：操作対象の名称（ボタン名等）の指定に使用。 */
/** キー ID から指定言語の文言を取得する関数。 */
export const label = (lang) => { const d = dict(lang); return (key) => d[key] ?? key; };
export const TEXT_SIZES = ['xsmall', 'small', 'medium', 'large', 'xlarge'];

/** 引数の解析：`--key value` を取出し、残余を位置引数として返却。 */
export function args(argv = process.argv.slice(2)) {
  const rest = [...argv];
  const opt = (k) => { const i = rest.indexOf(k); return i < 0 ? null : rest.splice(i, 2)[1]; };
  return { opt, rest };
}

const MIME = { '.webm': 'video/webm', '.js': 'text/javascript', '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.pdf': 'application/pdf', '.css': 'text/css', '.html': 'text/html', '.woff2': 'font/woff2', '.json': 'application/json', '.svg': 'image/svg+xml', '.png': 'image/png' };
/** ビルド出力の配信。戻り値：URL 生成関数と停止関数。 */
export async function serve(root) {
  const srv = createServer((q, r) => {
    const path = decodeURIComponent(q.url.split('?')[0]);
    // 監査用の素材（再生画面の動画等）：`/__fixtures/<名称>`
    let f = path.startsWith('/__fixtures/') ? join(HERE, 'fixtures', path.slice(12)) : join(root, path);
    if (existsSync(f) && statSync(f).isDirectory()) f = join(f, 'index.html');
    if (!existsSync(f)) f = join(root, 'index.html');
    const body = readFileSync(f);
    const type = MIME[extname(f)] ?? 'application/octet-stream';
    // 範囲要求（動画のシーク）：asset プロトコルと同様に部分応答
    const range = /^bytes=(\d*)-(\d*)$/.exec(q.headers.range ?? '');
    if (range) {
      const start = Number(range[1] || 0);
      const end = Math.min(body.length - 1, range[2] ? Number(range[2]) : body.length - 1);
      r.writeHead(206, { 'content-type': type, 'accept-ranges': 'bytes', 'content-range': `bytes ${start}-${end}/${body.length}`, 'content-length': end - start + 1 });
      r.end(body.subarray(start, end + 1));
      return;
    }
    r.writeHead(200, { 'content-type': type, 'accept-ranges': 'bytes' });
    r.end(body);
  }).listen(0);
  await new Promise((ok) => srv.once('listening', ok));
  return { url: (p) => `http://127.0.0.1:${srv.address().port}${p}`, close: () => srv.close() };
}

/** IPC モック：invoke は表引き、listen は window.__emit で発火可能。 */
export const init = (label, mock, extra = '{}') => `(() => {
  const M = Object.assign(${mock}, ${extra});
  window.__mock = M;
  const cbs = {}; let n = 1; const listeners = [];
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: '${label}' }, currentWebview: { label: '${label}', windowLabel: '${label}' } },
    transformCallback(cb) { const id = n++; cbs[id] = cb; return id; },
    unregisterCallback(id) { delete cbs[id]; },
    convertFileSrc: (p) => p,
    async invoke(cmd, args) {
      if (cmd === 'plugin:event|listen') { listeners.push([args.event, args.handler]); return n++; }
      if (cmd.startsWith('plugin:')) return null;
      if (cmd in M) return M[cmd] instanceof ArrayBuffer ? M[cmd].slice(0) : JSON.parse(JSON.stringify(M[cmd]));
      return null;
    }
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__emit = (event, payload) => { for (const [e, h] of listeners) if (e === event) cbs[h]({ event, payload, id: 0 }); };
})();`;

/** 文字サイズ・表示言語を差替えた設定モック。 */
export const mockWith = (ts, lang = 'ja') =>
  MOCK.replace(/"text_size":\s*"medium"/g, `"text_size": "${ts}"`).replace(/"ui_language":\s*"ja"/g, `"ui_language": "${lang}"`);
/** 翻訳モデル（PLaMo 2B）を未取得とした設定モック（初期設定の許諾確認の到達用）。 */
const mockPlamoMissing = (ts, lang) => {
  const m = JSON.parse(mockWith(ts, lang));
  for (const x of m.list_llm_models.models) if (x.id === 'plamo-3-translate-2b') x.installed = false;
  m.get_system_profile = {
    profile: { os: 'windows', cpu_name: 'Ryzen 7 7840U', cpu_cores: 16, ram_total: 32 * 2 ** 30, gpus: [], disk_free: 400 * 2 ** 30, use_gpu: true },
    accelerator: null,
    recommended: {
      translate: { model: 'plamo-3-translate-2b', reason: 'setup:high_quality_and_fast_runs_comfortably_on' },
      translate_business: { model: 'hy-mt3-1.8b', reason: 'setup:commercial_use_allowed' },
      assistant: { model: 'gemma-4-e4b', reason: 'setup:high_quality_and_fast_runs_comfortably_on' },
      ocr: { model: 'ppocr', reason: '' },
      asr: { model: 'whisper-small', reason: '' }
    }
  };
  return JSON.stringify(m);
};

export const launch = (options) => chromium.launch(options);
export const wait = (pg, ms) => pg.waitForTimeout(ms);
/** タイトルバー（WindowTitleBar）の項目を押下。縦メニューへ収納中は縦メニュー経由。 */
export async function pressAction(pg, key) {
  const bar = `.wtb .tb[data-action="${key}"]:not(.off)`;
  if (await pg.locator(bar).count()) return pg.click(bar, { timeout: 2000 });
  if (!(await pg.locator('.wtb-menu').count())) await pg.click('.wtb-more:not(.off)', { timeout: 2000 });
  await pg.click(`.wtb-menu .mi[data-action="${key}"]`, { timeout: 2000 });
}
/** 状態への到達操作。失敗時は監査を中断（未到達の状態を計測済みと誤認しないため）。 */
export const reach = async (state, f) => { try { await f(); } catch (e) { throw new Error(`状態「${state}」へ未到達：${String(e.message).split('\n')[0]}`, { cause: e }); } };

/** 違反の集計：同一の違反は状態名を束ねて 1 件へ統合。 */
export function collector() {
  const found = new Map();
  return {
    record(state, rows) {
      for (const v of rows) {
        const k = `${v.rule}|${v.where}|${v.detail}|${v.value}`;
        const hit = found.get(k) ?? { ...v, states: new Set() };
        hit.states.add(state); found.set(k, hit);
      }
    },
    /** 結果を出力し、違反件数を返却。 */
    report(jsonOut) {
      const rows = [...found.values()].map((v) => ({ ...v, states: [...v.states] }));
      if (jsonOut) writeFileSync(jsonOut, JSON.stringify(rows, null, 1));
      const byRule = {};
      for (const v of rows) (byRule[v.rule] ??= []).push(v);
      for (const [rule, list] of Object.entries(byRule)) {
        console.log(`\n== ${rule}：${list.length} 件`);
        for (const v of list.sort((a, b) => a.where.localeCompare(b.where))) console.log(`  ${v.where} ｜ ${v.detail} ｜ ${v.value}px ｜ ${v.states.slice(0, 3).join(', ')}${v.states.length > 3 ? ` 他 ${v.states.length - 3}` : ''}`);
      }
      console.log(`\n違反：${rows.length} 件`);
      return rows.length;
    }
  };
}

const TRANSLATED = {
  run_translate: { task: 'translate', output: { Text: '素早い茶色の狐。\n2 行目。' }, used_provider: 'PLaMo', via_cloud: false, latency_ms: 120, fallback_reasons: [] }
};
/** 画像翻訳の応答：900×700 の画像に段落 7 件（英訳、長文を含む）。 */
const IMAGE_BLOCKS = [
  ['大規模なリニューアルを経て、「グリーンガーデンレストラン」をリニューアルオープンいたしましたので、お知らせいたします。', 'We are excited to announce the reopening of "Green Garden Restaurant" after extensive renovations. The renewed restaurant features a modern design with an expanded dining space.'],
  ['11月1日より、新たなファーム・トゥ・テーブル（地産地消）コンセプトを導入いたします。', 'Starting November 1st, we will introduce a new farm-to-table concept.'],
  ['リニューアルオープン特別特典（11月1日〜30日）', 'Grand reopening special offers (November 1st to 30th)'],
  ['新サービス：個室ダイニング利用可能（最低8名様、5日前までのご予約必須）', 'New service: private dining rooms available (minimum 8 guests, reservation required 5 days in advance)'],
  ['週末ブランチ（10:00〜15:00、要予約）', 'Weekend brunch (10:00-15:00, reservation required)'],
  ['電話：555-0123', 'Phone: 555-0123'],
  ['メール：info@greengarden.example ※料理教室参加者の方は、次回のお食事ご利用時に10%割引となります。', 'Email: info@greengarden.example *Cooking class participants receive a 10% discount on their next meal.']
].map(([source, translation], i) => ({
  source, translation, bbox: [40, 40 + i * 90, 820, 64], line_height: 28, colors: null, same_language: false, align: 'left',
  lines: [[40, 40 + i * 90, 820, 30], [40, 74 + i * 90, 600, 30]]
}));
export const IMAGE_RESULT = {
  translate_image: {
    intent: 'translate', source_text: null, source_rect: null, blocks: IMAGE_BLOCKS, image_size: [900, 700], source_language: 'ja', target_language: 'en',
    result: { task: 'translate', output: { Text: IMAGE_BLOCKS.map((b) => b.translation).join('\n') }, used_provider: 'PLaMo', via_cloud: false, latency_ms: 2140, fallback_reasons: [] }
  }
};
/**
 * PDF のページの翻訳の応答：900×700 pt のページ（`fixtures/document.pdf`、3 ページ）の描画画像
 * （長辺 2000 px）へ画像翻訳と同一の段落を配置。
 */
const PDF_SCALE = 2000 / 900;
export const PDF_RESULT = {
  pick_input_files: ['C:\\Users\\user\\Documents\\annual-report-2026-green-garden-restaurant-renewal.pdf'],
  translate_document_page: {
    ...IMAGE_RESULT.translate_image,
    image_size: [2000, 1556],
    blocks: IMAGE_BLOCKS.map((b) => ({
      ...b,
      bbox: b.bbox.map((v) => v * PDF_SCALE),
      line_height: b.line_height * PDF_SCALE,
      lines: b.lines.map((l) => l.map((v) => v * PDF_SCALE))
    }))
  }
};
/** ファイル翻訳で PDF（`fixtures/document.pdf`）を開始。内容の読込の応答をページ内で設定。 */
export const openPdfFixture = async (pg, l) => {
  await pg.evaluate(async () => { window.__mock.read_pdf_file = await (await fetch('/__fixtures/document.pdf')).arrayBuffer(); });
  await pg.getByRole('button', { name: l('file:open_file') }).first().click({ timeout: 2000 });
};
/** ファイル字幕の進行通知：長時間・長名称のファイル、字幕 12 件（長文を含む）。 */
const FILE_STATUS = { phase: 'running', name: 'conference-keynote-2026-11-27-full-recording-1080p.mp4', duration_ms: 3 * 3600_000 + 754_000, done_ms: 3600_000 + 125_000, ready_ms: 3600_000 + 120_000, cues: 12, error: null, file: 1, queued: [], finished: [] };
const FILE_UPDATES = Array.from({ length: 12 }, (_, i) => ({
  status: { ...FILE_STATUS, cues: i + 1 },
  cue: {
    start_ms: 3600_000 + i * 9_000, end_ms: 3600_000 + i * 9_000 + 8_000,
    original: i % 3 ? 'And so, my fellow Americans, ask not what your country can do for you.' : 'We are excited to announce the reopening of the restaurant after extensive renovations, with a modern design and a farm-to-table concept starting next month.',
    translated: i % 4 === 3 ? '' : 'そして、同胞であるアメリカ国民の皆さん、国が皆さんのために何を成し得るかを問うのではありません。'
  }
}));
/** ファイル字幕の再生画面：再生対象（監査用の動画）と字幕の全件。 */
const FILE_MEDIA = { file_subtitle_media: '/__fixtures/player.webm', file_subtitle_cues: [] };
/** ファイル翻訳へ画像（900×700、白地に罫線）をペースト。画像はページ内の Canvas で生成。 */
export const pasteImage = (pg) => pg.evaluate(async () => {
  const c = Object.assign(document.createElement('canvas'), { width: 900, height: 700 });
  const g = c.getContext('2d'); g.fillStyle = '#fff'; g.fillRect(0, 0, 900, 700);
  g.fillStyle = '#222'; for (let i = 0; i < 7; i++) { g.fillRect(40, 52 + i * 90, 820, 3); g.fillRect(40, 86 + i * 90, 600, 3); }
  const blob = await new Promise((done) => c.toBlob(done, 'image/png'));
  const data = new DataTransfer(); data.items.add(new File([blob], 'image.png', { type: 'image/png' }));
  document.body.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true }));
});

/**
 * メインウィンドウの全状態を巡回し、各状態で visit(page, 状態名) を実行。
 * 状態：ホーム・パレット・テキスト翻訳（結果・通知・右クリックメニュー）・
 * ファイル翻訳（空・画像の結果・PDF のページの結果・字幕の生成中・完了・出力メニュー・複数ファイルの一覧・終了済みの再表示・失敗）・
 * 履歴（音声翻訳の記録・右クリックメニュー・出力の子メニュー・通知・他の操作・確認）・初期設定（許諾確認を含む）・設定の全分類（許諾確認を含む）。
 */
export async function walkMain(browser, url, { textSize = 'medium', width = 1280, height = 800, scale = 1, lang = 'ja' } = {}, visit) {
  const l = label(lang);
  const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, reducedMotion: 'reduce' });
  await ctx.addInitScript(init('main', mockWith(textSize, lang), JSON.stringify({ ...TRANSLATED, ...IMAGE_RESULT, ...PDF_RESULT, ...FILE_MEDIA })));
  const open = async (route) => { const pg = await ctx.newPage(); await pg.goto(url(route)); await wait(pg, 1200); return pg; };
  let pg = await open('/'); await visit(pg, 'home');
  await pg.keyboard.press('Control+k'); await wait(pg, 400); await visit(pg, 'palette'); await pg.close();
  pg = await open('/translate/'); await visit(pg, 'translate');
  await pg.locator('textarea').first().fill('The quick brown fox.\nSecond line.'); await pg.keyboard.press('Control+Enter');
  await reach('translate-result', () => pg.getByText('素早い茶色の狐。').first().waitFor({ timeout: 5000 })); await visit(pg, 'translate-result');
  await reach('translate-toast', async () => { await pg.getByRole('button', { name: l('common:copy_translation') }).click({ timeout: 2000 }); await pg.locator('.toast').first().waitFor({ timeout: 2000 }); }); await visit(pg, 'translate-toast');
  await reach('context-menu', async () => { await pg.locator('textarea').first().click({ button: 'right', timeout: 2000 }); await pg.locator('.ctx-menu').waitFor({ timeout: 2000 }); }); await visit(pg, 'context-menu');
  await pg.close();
  pg = await open('/file/'); await visit(pg, 'file');
  await reach('image-result', async () => { await pasteImage(pg); await pg.getByText('Phone: 555-0123').first().waitFor({ timeout: 5000 }); await wait(pg, 300); }); await visit(pg, 'image-result');
  await pg.close();
  pg = await open('/file/');
  await reach('pdf-result', async () => { await openPdfFixture(pg, l); await pg.locator('[data-part="image-pager"]').waitFor({ timeout: 5000 }); await pg.getByText('Phone: 555-0123').first().waitFor({ timeout: 5000 }); await wait(pg, 300); }); await visit(pg, 'pdf-result');
  await pg.close();
  pg = await open('/file/');
  await reach('file-running', async () => { await pg.evaluate((updates) => updates.forEach((u) => window.__emit('moonlens://file-subtitle', u)), FILE_UPDATES); await pg.locator('ol li').nth(FILE_UPDATES.length - 1).waitFor({ timeout: 2000 }); }); await visit(pg, 'file-running');
  await reach('file-done', async () => { await pg.evaluate((u) => window.__emit('moonlens://file-subtitle', u), { status: { ...FILE_STATUS, phase: 'done', done_ms: FILE_STATUS.duration_ms, ready_ms: FILE_STATUS.duration_ms }, cue: null }); await pg.getByRole('button', { name: l('file-burn:start') }).waitFor({ timeout: 2000 }); }); await visit(pg, 'file-done');
  await reach('file-export', async () => { await pg.getByRole('button', { name: l('common:export') }).click({ timeout: 2000 }); await pg.getByRole('menuitem', { name: l('common:export_srt') }).waitFor({ timeout: 2000 }); }); await visit(pg, 'file-export');
  await pg.keyboard.press('Escape');
  await reach('file-ffmpeg', async () => { await pg.evaluate(() => { window.__mock.ffmpeg_status = { path: null, check: null }; }); await pg.getByRole('button', { name: l('file-burn:start') }).click({ timeout: 2000 }); await pg.getByText(l('file-burn:guide_place')).waitFor({ timeout: 2000 }); }); await visit(pg, 'file-ffmpeg');
  await pg.mouse.move(0, 0); await pg.evaluate(() => { window.__mock.ffmpeg_status = { path: 'C:\\Tools\\ffmpeg\\bin\\ffmpeg.exe', check: 'ok' }; });
  // 複数ファイル：対象欄のファイル名のドロップダウン（終了済み・処理中・待機中）、終了済みのファイルの再表示
  const BATCH = { ...FILE_STATUS, file: 3, cues: 12, queued: [{ file: 4, name: 'interview-part-2-long-file-name-for-layout-check.mkv' }, { file: 5, name: 'podcast-episode-47.mp3' }], finished: [{ name: 'lecture-01.mp4', file: 1, phase: 'done', cues: 248, error: null, duration_ms: 3600_000, done_ms: 3600_000 }, { name: 'clip-without-audio.mp4', file: 2, phase: 'failed', cues: 0, error: l('file-subtitle:no_audio_track'), duration_ms: null, done_ms: 0 }] };
  await reach('file-batch', async () => { await pg.evaluate(([u, cues]) => { window.__mock.file_subtitle_cues = cues; window.__emit('moonlens://file-subtitle', u); }, [{ status: BATCH, cue: null }, FILE_UPDATES.map((u) => u.cue)]); await pg.locator('[data-part="file-choice"] button').first().click({ timeout: 2000 }); await pg.getByRole('menuitem').nth(4).waitFor({ timeout: 2000 }); }); await visit(pg, 'file-batch');
  await reach('file-archived', async () => { await pg.getByRole('menuitem').filter({ hasText: 'lecture-01.mp4' }).click({ timeout: 2000 }); await pg.locator('[data-part="file-choice"]').filter({ hasText: 'lecture-01.mp4' }).waitFor({ timeout: 2000 }); await wait(pg, 300); }); await visit(pg, 'file-archived');
  await reach('file-live', async () => { await pg.locator('[data-part="file-choice"] button').first().click({ timeout: 2000 }); await pg.getByRole('menuitem').filter({ hasText: FILE_STATUS.name }).click({ timeout: 2000 }); await pg.locator('[data-part="file-choice"]').filter({ hasText: FILE_STATUS.name }).waitFor({ timeout: 2000 }); }); await visit(pg, 'file-live');
  await reach('file-failed', async () => { await pg.evaluate((u) => window.__emit('moonlens://file-subtitle', u), { status: { ...FILE_STATUS, phase: 'failed', error: l('subtitle:speech_recognition_model_not_downloaded') }, cue: null }); await pg.getByRole('alert').waitFor({ timeout: 2000 }); }); await visit(pg, 'file-failed');
  await pg.close();
  pg = await open('/history/'); await visit(pg, 'history');
  await reach('history-subtitle', async () => { await pg.locator('[role=listitem] button').filter({ hasText: l('common:audio_translation') }).first().click({ timeout: 2000 }); await pg.getByText(l('subtitle-record-detail:audio_source').split('{')[0]).first().waitFor({ timeout: 2000 }); await wait(pg, 300); }); await visit(pg, 'history-subtitle');
  await reach('history-item-menu', async () => { await pg.locator('[role=listitem] button').filter({ hasText: l('common:audio_translation') }).first().click({ button: 'right', timeout: 2000 }); await pg.locator('.ctx-menu').waitFor({ timeout: 2000 }); }); await visit(pg, 'history-item-menu');
  await reach('history-export', async () => { await pg.locator('.ctx-menu').getByRole('menuitem', { name: l('common:export_srt') }).hover({ timeout: 2000 }); await pg.locator('.ctx-menu').nth(1).waitFor({ timeout: 2000 }); await wait(pg, 200); }); await visit(pg, 'history-export');
  await reach('history-toast', async () => { await pg.locator('.ctx-menu').first().getByRole('menuitem', { name: l('common:delete'), exact: true }).click({ timeout: 2000 }); await pg.locator('.toast').first().waitFor({ timeout: 2000 }); }); await visit(pg, 'history-toast');
  await reach('history-more', async () => { await pg.getByRole('button', { name: l('history:more_actions') }).click({ timeout: 2000 }); await pg.getByRole('menuitem', { name: l('common:clear_all') }).waitFor({ timeout: 2000 }); }); await visit(pg, 'history-more');
  await reach('history-confirm', async () => { await pg.getByRole('menuitem', { name: l('common:clear_all') }).click({ timeout: 2000 }); await pg.getByRole('dialog').waitFor({ timeout: 2000 }); }); await visit(pg, 'history-confirm');
  await pg.close();
  pg = await open('/setup/'); await visit(pg, 'setup'); await pg.close();
  // 初期設定：許諾確認（取得対象に同意が必要なモデルを含む場合のみ表示される手順）
  const ctx2 = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, reducedMotion: 'reduce' });
  await ctx2.addInitScript(init('main', mockPlamoMissing(textSize, lang)));
  pg = await ctx2.newPage(); await pg.goto(url('/setup/')); await wait(pg, 1200);
  await reach('setup-usage', async () => { await pg.getByRole('radio', { name: l('setup:personal_use') }).click({ timeout: 3000 }); }); await visit(pg, 'setup-usage');
  await reach('setup-plan', async () => { await pg.getByRole('button', { name: l('setup:next') }).click({ timeout: 3000 }); await pg.getByRole('button', { name: l('setup:customize') }).waitFor({ timeout: 3000 }); }); await visit(pg, 'setup-plan');
  // カスタム：機能別タブを全件巡回
  await reach('setup-custom', async () => { await pg.getByRole('button', { name: l('setup:customize') }).click({ timeout: 3000 }); await pg.getByRole('tablist').waitFor({ timeout: 3000 }); }); await visit(pg, 'setup-custom');
  for (const key of ['common:text_recognition', 'common:explain_summarize', 'common:speech_recognition']) {
    await reach(`setup-custom-${key}`, async () => { await pg.getByRole('tab', { name: l(key) }).click({ timeout: 3000 }); }); await visit(pg, `setup-custom-${key}`);
  }
  await reach('setup-consent', async () => { await pg.getByRole('button', { name: l('setup:accept_and_download') }).click({ timeout: 3000 }); await pg.getByRole('checkbox').waitFor({ timeout: 3000 }); }); await visit(pg, 'setup-consent');
  await pg.getByRole('checkbox').check(); await wait(pg, 200); await visit(pg, 'setup-consent-checked');
  await ctx2.close();
  pg = await open('/settings/');
  const tabs = await pg.locator('.tab').count();
  for (let i = 0; i < tabs; i++) {
    await pg.locator('.tab').nth(i).click(); await wait(pg, 250);
    const subs = Math.max(1, await pg.locator('.subtab').count());
    for (let j = 0; j < subs; j++) {
      if (await pg.locator('.subtab').count()) await pg.locator('.subtab').nth(j).click();
      await wait(pg, 350); await visit(pg, `settings-${i}-${j}`);
    }
  }
  // 設定のモデル一覧：未取得モデルの取得前に表示する許諾確認
  pg = await open('/settings/#section-models');
  await reach('settings-consent', async () => {
    await pg.getByRole('radio', { name: /^PLaMo 3 Translate 0\.8B/ }).first().click({ timeout: 3000 });
    await pg.getByRole('button', { name: l('model-choice:download_and_switch') }).click({ timeout: 3000 });
    await pg.getByRole('checkbox').waitFor({ timeout: 3000 });
  }); await visit(pg, 'settings-consent'); await pg.close();
  await ctx.close();
}

const BLOCKS = [
  { source: 'The North Wind and the Sun', translation: '北風と太陽', bbox: [20, 20, 300, 28], same_language: false },
  { source: 'The North Wind and the Sun were disputing which was the stronger.', translation: '北風と太陽が、どちらが強いかで言い争っていました。', bbox: [20, 64, 400, 44], same_language: false }
];
const lensMock = (lang) => JSON.stringify({
  get_settings: { appearance: { ui_language: lang }, subtitle: { target_language: 'ja', show_original: true, font_size_px: 22 }, hotkeys: { toggle_window_operate: 'Ctrl+Shift+O', toggle_window_pause: 'Ctrl+Shift+X' } },
  list_lens_windows: [{ id: 'lens-1', target_language: 'ja' }], refresh_lens: true, subtitle_state: false,
  window_attachment: { target: null, dock: null, pinned: false },
  stream_state: { supported: true, active: false, title: null },
  set_stream: { supported: true, active: true, title: label(lang)('stream:moonlens_stream_name').replace('{name}', 'Chapter 1 — The Lighthouse') },
  list_attach_targets: [
    { id: 11, pid: 100, app: 'Game.exe', title: 'Chapter 1 — The Lighthouse', rect: { x: 0, y: 0, w: 800, h: 600 }, overlap: 0.8 },
    { id: 12, pid: 101, app: 'firefox', title: 'MoonLens docs — Mozilla Firefox', rect: { x: 0, y: 0, w: 800, h: 600 }, overlap: 0 }
  ]
});
const ATTACHED = { target: { id: 11, pid: 100, app: 'Game.exe', title: 'Chapter 1 — The Lighthouse' }, dock: 'cover' };
/**
 * メインウィンドウ以外（ウィンドウ翻訳・字幕・訳文オーバーレイ）の全状態を巡回し、各状態で visit(page, 状態名) を実行。
 * only：lens／subtitle の単独指定。lang：表示言語。
 */
/** 内容説明（LLM の Markdown 出力）の見本。 */
const EXPLAIN_MD = '## 概要\n\nイソップ寓話「**北風と太陽**」の冒頭。旅人の外套を脱がせる*力比べ*。\n\n- 北風：力ずく\n- 太陽：`穏やかな`暖かさ\n\n| 登場 | 手段 |\n|---|---|\n| 北風 | 強風 |\n| 太陽 | 日差し |\n\n> 強制より説得が有効という教訓。';

export async function walkWindows(browser, url, { only = null, lang = 'ja' } = {}, visit) {
  async function win(label, route, w, h) {
    const ctx = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 1, reducedMotion: 'reduce' });
    await ctx.addInitScript(init(label, '{}', lensMock(lang)));
    const pg = await ctx.newPage(); await pg.goto(url(route)); await wait(pg, 700);
    return pg;
  }
  async function lensWindow() {
    for (const w of [700, 420, 300, 200]) {
      const pg = await win('lens-1', '/lens/?id=lens-1', w, 320);
      await visit(pg, `lens-${w}-idle`);
      await pg.evaluate((blocks) => window.__emit('moonlens://lens-live', { kind: 'blocks', blocks, translating: false, provider: 'PLaMo', via_cloud: false }), BLOCKS);
      await wait(pg, 300); await visit(pg, `lens-${w}`);
      // タイトルバー自動非表示：非表示中（訳文・走査演出は表示）
      await pg.evaluate(() => window.__emit('moonlens://chrome-shown', false)); await wait(pg, 100); await visit(pg, `lens-${w}-chrome-off`);
      await pg.evaluate(() => window.__emit('moonlens://chrome-shown', true)); await wait(pg, 100);
      await pg.evaluate(() => window.__emit('moonlens://lens-pause', true)); await wait(pg, 100); await visit(pg, `lens-${w}-paused`);
      await pg.evaluate(() => window.__emit('moonlens://lens-pause', false)); await wait(pg, 100);
      // 読上：ON と見送り理由の案内（縦メニューへ収納中の幅は縦メニュー経由）
      await reach(`lens-${w}-speak`, async () => {
        await pressAction(pg, 'speak');
      });
      await pg.evaluate(() => window.__emit('moonlens://speech', { kind: 'skipped', reason: 'no_voice', lang: 'ko' })); await wait(pg, 100); await visit(pg, `lens-${w}-speak`);
      // 縦メニューは収納項目が有る幅のみ表示
      if (await pg.locator('.wtb-more:not(.off)').count()) { await reach(`lens-${w}-menu`, async () => { if (!(await pg.locator('.wtb-menu').count())) await pg.click('.wtb-more:not(.off)', { timeout: 2000 }); await pg.locator('.wtb-menu').waitFor({ timeout: 2000 }); }); await visit(pg, `lens-${w}-menu`); }
      // 吸着メニュー：吸着なし（候補一覧）・吸着中（配置・解除）。縦メニューへ収納中の幅は縦メニュー経由
      const attachMenu = async (state) => {
        await reach(state, async () => {
          if (await pg.locator('.am').count()) return;
          await pressAction(pg, 'attach');
          await pg.locator('.am .row').first().waitFor({ timeout: 2000 });
        });
        await visit(pg, state);
      };
      await attachMenu(`lens-${w}-attach`);
      await pg.evaluate((a) => window.__emit('moonlens://attach', a), ATTACHED);
      await wait(pg, 200); await attachMenu(`lens-${w}-attached`);
      // 配信用ウィンドウ：稼働中（切替行・取込対象の表示）
      await reach(`lens-${w}-stream`, async () => { await pg.click('.am .sw', { timeout: 2000 }); await pg.locator('.am .sw[aria-checked="true"]').waitFor({ timeout: 2000 }); });
      await visit(pg, `lens-${w}-stream`);
      await pg.context().close();
    }
    for (const placement of ['outside', 'free']) {
      const pg = await win('lens-1-text', '/lens/text/?id=lens-1', 420, 300);
      await pg.evaluate(([blocks, placement, md]) => window.__emit('moonlens://lens-text', { blocks, translation: '', source: null, explanation: placement === 'free' ? { status: 'done', text: md } : null, placement }), [BLOCKS, placement, EXPLAIN_MD]);
      await wait(pg, 300); await visit(pg, `lens-text-${placement}`);
      await pg.context().close();
    }
  }
  async function subtitleWindow() {
    for (const [w, h] of [[900, 190], [480, 160]]) {
      const pg = await win('subtitle', '/subtitle/', w, h);
      const emit = (p) => pg.evaluate((p) => window.__emit('moonlens://subtitle', { window: 'subtitle', ...p }), p);
      const m = async (n) => { await wait(pg, 200); await visit(pg, `subtitle-${w}-${n}`); };
      await m('idle');
      await emit({ kind: 'started', device: 'スピーカー (Realtek(R) Audio)', source: { kind: 'system' } }); await m('started');
      // 入力レベル：閾値未満 → 音声検出（波形・メーター・状態表記）
      const level = (bins) => pg.evaluate((bins) => window.__emit('moonlens://subtitle-level', { bins, gate_db: -50.3 }), bins);
      await level(Array(40).fill(-64)); await m('low');
      await level(Array.from({ length: 40 }, (_, i) => -34 + 12 * Math.sin(i / 3))); await m('detected');
      await emit({ kind: 'status', phase: 'recognizing' }); await m('recognizing');
      await emit({ kind: 'status', phase: 'translating' });
      await emit({ kind: 'chunk', id: 1, original: 'And so, my fellow Americans,', translated: 'そして、同胞であるアメリカ国民の皆さん、' }); await m('chunk');
      // タイトルバー自動非表示：非表示中（字幕欄の背景・処理中の表示は維持）
      await pg.evaluate(() => window.__emit('moonlens://chrome-shown', false)); await m('chrome-off');
      await pg.evaluate(() => window.__emit('moonlens://chrome-shown', true));
      await pg.mouse.move(w / 2, 20); await m('hover');
      await emit({ kind: 'candidate', phrase: 'Thank you.' }); await m('candidate');
      // タイトルバーの縦メニュー（収納項目が有る幅のみ）
      if (await pg.locator('.wtb-more:not(.off)').count()) {
        await reach(`subtitle-${w}-menu`, async () => { if (!(await pg.locator('.wtb-menu').count())) await pg.click('.wtb-more:not(.off)', { timeout: 2000 }); await pg.locator('.wtb-menu').waitFor({ timeout: 2000 }); });
        await m('menu');
        await pg.click('.wtb-more:not(.off)', { timeout: 2000 });
      }
      // 吸着メニュー：吸着なし（候補一覧）・吸着中（配置 6 種・解除）
      const attachMenu = async (n) => {
        await reach(`subtitle-${w}-${n}`, async () => {
          if (!(await pg.locator('.am').count())) await pressAction(pg, 'attach');
          await pg.locator('.am .row').first().waitFor({ timeout: 2000 });
        });
        await m(n);
      };
      await attachMenu('attach');
      await pg.evaluate((a) => window.__emit('moonlens://attach', a), { ...ATTACHED, dock: 'inside' });
      await attachMenu('attached');
      await pg.keyboard.press('Escape');
      // 読上：音源がアプリ単位の場合のみ操作可。ON と見送り理由の案内
      await emit({ kind: 'started', device: 'Visual Novel', source: { kind: 'app', pid: 4242 } });
      await reach(`subtitle-${w}-speak`, async () => { await pressAction(pg, 'speak'); });
      await pg.evaluate(() => window.__emit('moonlens://speech', { kind: 'skipped', reason: 'blocked', lang: 'ja' })); await m('speak');
      await emit({ kind: 'error', message: label(lang)('subtitle:stopped_after_repeated_speech_recognition').replace('{detail}', 'model load failed') }); await emit({ kind: 'stopped' }); await m('error');
      await pg.context().close();
    }
  }
  if (!only || only === 'lens') await lensWindow();
  if (!only || only === 'subtitle') await subtitleWindow();
}
