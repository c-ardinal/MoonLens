<script lang="ts">
  import StatusDetail from '$lib/components/StatusDetail.svelte';
  import { statusMark } from '$lib/status';
  import { t } from '$lib/i18n';
  import { onDestroy, onMount } from 'svelte';
  import { goto } from '$app/navigation';
  import PixelTitle from '$lib/components/PixelTitle.svelte';
  import LicenseConsent from '$lib/components/LicenseConsent.svelte';
  import MirrorPuzzle from '$lib/components/MirrorPuzzle.svelte';
  import { Download, Pause, Play, X } from 'lucide-svelte';
  import { LICENSES } from '$lib/licenses';
  import { slant } from '$lib/pixel/slant';
  import { replay, wheelStep, type Effect } from '$lib/pixel/transition';
  import {
    cancelAsrDownload,
    cancelLlmDownload,
    completeSetup,
    installAsrModel,
    installLlmModel,
    installOcrModels,
    listAsrModels,
    listLlmModels,
    ocrModelsStatus,
    onAsrProgress,
    onLlmProgress,
    onModelProgress,
    selectAsrModel,
    selectLlmModel,
    type AsrModels,
    type LlmModels,
    type OcrModelsStatus,
    type Recommendation
  } from '$lib/ipc';
  import { systemProfile } from '$lib/system-profile.svelte';
  import {
    buildFeatures,
    downloadQueue,
    FEATURE_TITLES,
    formatBytes,
    hardwareLines,
    pendingConsents,
    totalBytes,
    type DownloadItem,
    type Feature,
    type FeaturePlan,
    type Usage
  } from '$lib/model-setup';
  import { errorText } from '$lib/errors';
  import { setupGate } from '$lib/setup-gate.svelte';

  /** plan（推奨構成）・custom（機能別の選択）は手順表示上「モデル選定」。 */
  type Step = 'check' | 'plan' | 'custom' | 'consent' | 'download';
  type ItemState = 'wait' | 'run' | 'done' | 'error' | 'cancel' | 'pause';

  /** title は文言のキー ID（表示時に `t()` で取得）。 */
  const STEPS: { id: Exclude<Step, 'plan' | 'custom'> | 'select'; title: string }[] = [
    { id: 'check', title: 'setup:hardware_check' },
    { id: 'select', title: 'setup:choose_models' },
    { id: 'consent', title: 'setup:licence' },
    { id: 'download', title: 'setup:download' }
  ];

  const USAGES: { id: Usage; title: string }[] = [
    { id: 'personal', title: 'setup:personal_use' },
    { id: 'business', title: 'setup:business_use' }
  ];
  /** 画面の並び順（切替アニメーションの方向判定）。 */
  const ORDER: Step[] = ['check', 'plan', 'custom', 'consent', 'download'];

  let step = $state<Step>('check');
  const shownStep = $derived(step === 'plan' || step === 'custom' ? 'select' : step);
  /** 利用用途（診断中に選択、未選択では次へ不可）。 */
  let usage = $state<Usage | null>(null);
  /** カスタム画面の表示中の機能タブ。 */
  let tab = $state<Feature>('translate');
  /** 取得状況の一覧（用途の選択後に選択肢を構築）。 */
  let lists: { llm: LlmModels; asr: AsrModels; ocr: OcrModelsStatus } | null = null;
  /** 選択肢の構築時の用途（同一用途での再訪時は選択内容を保持）。 */
  let builtFor: Usage | null = null;
  let loadError = $state<string | null>(null);
  let features = $state<FeaturePlan[]>([]);
  /** 同意済みのライセンス id（取得前の許諾確認の要否判定）。 */
  let accepted = $state<string[]>([]);
  let queue = $state<DownloadItem[]>([]);
  let states = $state<Record<string, ItemState>>({});
  let fractions = $state<Record<string, number>>({});
  let errors = $state<Record<string, string>>({});
  let running = $state(false);
  /** 取得失敗後の選定復帰で再読込中（確定操作を無効化）。 */
  let reloading = $state(false);
  let current = $state<DownloadItem | null>(null);
  /** 待ち時間用パズルの浮動パネル（任意機能：利用者の操作時のみ表示）。 */
  let gameOpen = $state(false);
  let gameDialog = $state<HTMLElement>();
  let gameInvite = $state<HTMLElement>();
  // ミニゲームの表示中：操作対象をパネル内へ限定（背景は inert）、開閉時に焦点を移動・復帰
  let gameWasOpen = false;
  /** パネル内のキー操作：Esc で閉じる、Tab の焦点移動はパネル内で循環。 */
  function gameKey(e: KeyboardEvent) {
    if (e.key === 'Escape') gameOpen = false;
    if (e.key !== 'Tab' || !gameDialog) return;
    const items = [...gameDialog.querySelectorAll<HTMLElement>('button:not([disabled]), [tabindex]:not([tabindex="-1"])')];
    if (!items.length) return;
    const first = items[0];
    const last = items[items.length - 1];
    const at = document.activeElement;
    if (e.shiftKey && (at === first || at === gameDialog)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && at === last) {
      e.preventDefault();
      first.focus();
    }
  }
  $effect(() => {
    const open = gameOpen;
    if (open) gameDialog?.focus();
    else if (gameWasOpen) gameInvite?.focus();
    gameWasOpen = open;
  });
  /** 一括取得の一時停止中（取得途中の分は再開時に続きから取得）。 */
  let paused = $state(false);
  const unlisteners: (() => void)[] = [];

  const report = $derived(systemProfile.report);
  const lines = $derived(report ? hardwareLines(report) : []);
  const planned = $derived(downloadQueue(features));
  const pending = $derived(pendingConsents(planned, accepted));
  const total = $derived(totalBytes(planned));
  const free = $derived(report?.profile.disk_free ?? null);
  /** 取得後も 1 GB の余裕を確保（バックエンドの容量検査と同等）。 */
  const short = $derived(free != null && total + 1_073_741_824 > free);
  const finished = $derived(queue.length > 0 && queue.every((d) => states[keyOf(d)] === 'done'));
  const failed = $derived(queue.some((d) => ['error', 'cancel'].includes(states[keyOf(d)])));
  /** 必須機能（翻訳・OCR）のモデルは取得済み：任意モデルの取得失敗時も開始可。 */
  const requiredReady = $derived(
    queue.every(
      (d) => states[keyOf(d)] === 'done' || !d.features.some((f) => features.find((p) => p.feature === f)?.required)
    )
  );

  const keyOf = (d: DownloadItem) => `${d.kind}:${d.id}`;
  /** 全体の取得割合（容量で加重）：一覧の先頭行とミニゲームの下段の進捗表示用。 */
  const overall = $derived.by(() => {
    const sum = queue.reduce((a, d) => a + d.size, 0);
    if (!sum) return 0;
    const got = queue.reduce((a, d) => {
      const st = states[keyOf(d)];
      return a + d.size * (st === 'done' ? 1 : st === 'run' || st === 'pause' ? (fractions[keyOf(d)] ?? 0) : 0);
    }, 0);
    return got / sum;
  });
  const choiceOf = (f: FeaturePlan) => f.choices.find((c) => c.id === f.selected);
  const stepMotion = (a: Step, b: Step): Effect => (ORDER.indexOf(b) >= ORDER.indexOf(a) ? 'slide-left' : 'slide-right');
  const tabMotion = (a: Feature, b: Feature): Effect =>
    features.findIndex((f) => f.feature === b) >= features.findIndex((f) => f.feature === a) ? 'slide-left' : 'slide-right';

  /** 取得状況の読込。用途の選択済みなら選択肢を再構築。 */
  async function load() {
    loadError = null;
    try {
      const [llm, asr, ocr] = await Promise.all([listLlmModels(), listAsrModels(), ocrModelsStatus()]);
      const r = await systemProfile.reload();
      lists = { llm, asr, ocr };
      accepted = llm.accepted_licenses;
      if (usage) build(usage, r?.recommended ?? null);
    } catch (e) {
      loadError = errorText(e);
    }
  }

  function build(u: Usage, rec: Recommendation | null) {
    if (!lists) return;
    features = buildFeatures(lists.llm, lists.asr, lists.ocr, rec, u);
    builtFor = u;
  }

  /** 機能別タブの移動（ホイール操作）。 */
  function wheelTab(delta: 1 | -1) {
    const i = features.findIndex((f) => f.feature === tab);
    const next = features[i + delta];
    if (next) tab = next.feature;
  }

  onMount(async () => {
    load();
    const set = (k: string, f: number) => (fractions = { ...fractions, [k]: f });
    unlisteners.push(await onLlmProgress((p) => set(`llm:${p.id}`, p.fraction)));
    unlisteners.push(await onAsrProgress((p) => set(`asr:${p.id}`, p.fraction)));
    unlisteners.push(await onModelProgress((p) => set('ocr:ppocr', p.fraction ?? 0))); // i18n-ignore（項目の識別子）
  });
  onDestroy(() => unlisteners.forEach((u) => u()));

  async function fetchOne(d: DownloadItem) {
    if (d.kind === 'llm') await installLlmModel(d.id);
    else if (d.kind === 'asr') await installAsrModel(d.id);
    else await installOcrModels();
  }

  /** 選択内容を設定へ反映（取得済みの選択のみ。未取得の機能は既存選択を維持）。 */
  async function applySelection(done: Set<string>) {
    for (const f of features) {
      if (!f.enabled || f.feature === 'ocr') continue;
      const c = f.choices.find((x) => x.id === f.selected);
      const kind = f.feature === 'asr' ? 'asr' : 'llm';
      if (!c || !(c.installed || done.has(`${kind}:${c.id}`))) continue;
      if (f.feature === 'asr') await selectAsrModel(c.id);
      else await selectLlmModel(c.id, f.feature === 'assistant' ? 'assistant' : 'translate');
    }
  }

  /** 承認後の一括取得。失敗・中止分は再試行で続行。 */
  async function run() {
    if (step !== 'download') {
      queue = planned;
      states = Object.fromEntries(queue.map((d) => [keyOf(d), 'wait' as ItemState]));
      step = 'download';
    }
    running = true;
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
    const done = new Set(queue.filter((d) => states[keyOf(d)] === 'done').map(keyOf));
    for (const d of queue) {
      const k = keyOf(d);
      if (states[k] === 'done') continue;
      current = d;
      states = { ...states, [k]: 'run' };
      try {
        await fetchOne(d);
        states = { ...states, [k]: 'done' };
        done.add(k);
        // 文字認識の取得中の一時停止：完了直後に停止（途中停止の仕組みが無いため予約）
        if (paused) break;
      } catch (e) {
        const cancelled = String(e).includes('cancelled');
        states = { ...states, [k]: cancelled ? (paused ? 'pause' : 'cancel') : 'error' };
        if (!cancelled) errors = { ...errors, [k]: errorText(e) };
        // 一時停止の要求中：失敗時も後続の取得を開始せず停止
        if (paused) break;
      }
    }
    current = null;
    // 一時停止時も取得済みの選択は反映（開始の押下で設定を完了するため）
    try {
      await applySelection(done);
    } catch (e) {
      errors = { ...errors, apply: errorText(e) };
    }
    running = false;
  }

  /** モデル選定の確定：同意が必要なライセンスが有れば許諾確認、無ければ取得開始。 */
  function approve() {
    if (pending.length) step = 'consent';
    else run();
  }

  /** 同意の保存後：全ライセンスの同意が揃った時点で一括取得。 */
  function onAccepted(id: string) {
    accepted = [...accepted, id];
    if (!pending.length) run();
  }

  /** 推奨構成へ移行：空き容量を再取得（診断後の容量変化を反映）。用途の変更時のみ選択肢を再構築。 */
  async function toPlan() {
    if (!usage) return;
    const r = await systemProfile.reload();
    if (builtFor !== usage) build(usage, r?.recommended ?? null);
    step = 'plan';
  }

  /** 一括取得の一時停止：取得中のモデルを中断（途中までの分は保持）。文字認識は完了直後に停止。 */
  function pause() {
    const d = current;
    if (!d) return;
    paused = true;
    if (d.kind === 'llm') cancelLlmDownload(d.id);
    else if (d.kind === 'asr') cancelAsrDownload(d.id);
  }

  /** 一時停止・失敗からの再開：未完了のモデルの続きから取得（再試行を兼用）。 */
  function resume() {
    paused = false;
    errors = {};
    run();
  }

  /** 取得失敗後のモデル選定への復帰：取得状況を再読込（取得済みの選択は反映済み）。 */
  async function backToSelect() {
    // 取得段階から先に離脱（キューの消去で「完了」表示・開始ボタンが一時的に出現するのを防止）。
    step = 'plan';
    paused = false;
    gameOpen = false;
    reloading = true;
    queue = [];
    states = {};
    errors = {};
    try {
      await load();
    } finally {
      reloading = false;
    }
  }

  async function finish() {
    await completeSetup().catch(() => {});
    setupGate.locked = false;
    goto('/');
  }

  /** 各行の取得割合（完了：100%、待機：取得済みの割合＝通常 0%）。 */
  const fractionOf = (d: DownloadItem) => (states[keyOf(d)] === 'done' ? 1 : (fractions[keyOf(d)] ?? 0));

  /** 取得状況の図標と割合（全状態で割合を表示）。失敗の原因は図標の説明へ格納（行の高さを固定）。 */
  const stateMark = (d: DownloadItem) => {
    const s = states[keyOf(d)] ?? 'wait';
    const pct = `${Math.round(fractionOf(d) * 100)}%`;
    if (s === 'run') return statusMark('running', t('setup:downloading_pct', { pct }), pct);
    const [kind, key] = (
      {
        wait: ['queued', 'setup:waiting'],
        pause: ['paused', 'setup:pause'],
        done: ['done', 'setup:done'],
        error: ['failed', 'setup:failed'],
        cancel: ['cancelled', 'common:cancel']
      } as const
    )[s];
    const err = errors[keyOf(d)];
    return statusMark(kind, err ? `${t(key)}: ${err}` : t(key), pct);
  };
</script>

<div class="setup">
  <header class="head" inert={gameOpen}>
    <div class="page-title"><PixelTitle text={t('common:setup')} tag="h1" height={40} fit /></div>
    <ol class="steps" aria-label={t('setup:steps')}>
      {#each STEPS as s, i (s.id)}
        <li aria-current={shownStep === s.id ? 'step' : undefined}>{i + 1} {t(s.title)}</li>
      {/each}
    </ol>
  </header>

  <main inert={gameOpen} class="body scrollbar-minimal" class:framed={step === 'plan' || step === 'custom' || step === 'download'} use:replay={{ key: step, effect: stepMotion }}>
    {#if loadError}
      <p class="px-win error" role="alert">{t('setup:could_not_load_loaderror', { loadError })}</p>
    {:else if step === 'check'}
      <div class="check">
        <section class="px-win panel" aria-labelledby="hw-title">
          <span class="px-win-title px-chip" data-tone="amber" id="hw-title" use:slant>{t('setup:this_pc')}</span>
          {#if !report}
            <p class="muted">{t('setup:checking')}</p>
          {:else}
            <dl class="hw">
              {#each lines as l (l.label)}
                <dt>{l.label}</dt>
                <dd>
                  {#each l.items as parts, i (i)}
                    <span class="parts">
                      {#each parts as part, j (j)}<span class:sub={j > 0}>{part}</span>{/each}
                    </span>
                  {/each}
                </dd>
              {/each}
            </dl>
          {/if}
        </section>
        <section class="px-win panel" aria-labelledby="use-title">
          <span class="px-win-title px-chip" data-tone="amber" id="use-title" use:slant>{t('setup:usage')}</span>
          <div role="radiogroup" aria-labelledby="use-title" class="usage">
            {#each USAGES as u (u.id)}
              <button class="spick choice" role="radio" aria-checked={usage === u.id} onclick={() => (usage = u.id)}>
                <span class="sradio" aria-hidden="true"></span>
                <span class="name">{t(u.title)}</span>
              </button>
            {/each}
          </div>
        </section>
      </div>
      {#if report && !report.profile.cpu_supported}
        <p class="px-win error" role="alert">{t('user-error:unsupported_cpu_avx2_and_fma_required')}</p>
      {/if}
    {:else if step === 'plan'}
      <section class="px-win panel plan-panel" aria-labelledby="plan-title">
        <span class="px-win-title px-chip" data-tone="amber" id="plan-title" use:slant>{t('setup:recommended_setup')}</span>
        <ul class="plan">
          {#each features as f (f.feature)}
            {@const c = choiceOf(f)}
            <li class:off={!f.enabled}>
              <span class="feat">{t(f.title)}</span>
              <span class="name">{c?.label ?? ''}</span>
              <span class="size">{#if c?.installed}<StatusDetail detail={statusMark('done', t('common:downloaded'))} />{:else if c}{formatBytes(c.size)}{/if}</span>
            </li>
          {/each}
        </ul>
      </section>
    {:else if step === 'custom'}
      {@const f = features.find((x) => x.feature === tab) ?? features[0]}
      <section class="tabbed" aria-label={t('setup:choose_models')}>
        <div class="frame" aria-hidden="true"></div>
        <div class="subtabs" role="tablist" aria-label={t('setup:choose_models')} use:wheelStep={wheelTab}>
          {#each features as x (x.feature)}
            <button class="subtab" role="tab" aria-selected={x.feature === f?.feature} onclick={() => (tab = x.feature)}>
              {t(x.title)}
            </button>
          {/each}
        </div>
        <div class="scroll scrollbar-minimal" role="tabpanel">
          {#if f}
            <div use:replay={{ key: f.feature, effect: tabMotion }}>
              <div class="fhead">
                <p class="muted">{f.reason ? t('setup:why_recommended_reason', { reason: t(f.reason) }) : ''}</p>
                {#if !f.required}
                  <label class="opt">
                    <input type="checkbox" bind:checked={f.enabled} />
                    {t('setup:download_now')}
                  </label>
                {/if}
              </div>
              <div role="radiogroup" aria-label={t(f.title)} class:off={!f.enabled}>
                {#each f.choices as c (c.id)}
                  <button
                    class="spick choice"
                    role="radio"
                    aria-checked={f.selected === c.id}
                    disabled={!f.enabled}
                    onclick={() => (f.selected = c.id)}
                  >
                    <span class="sradio" aria-hidden="true"></span>
                    <span class="name">{c.label}</span>
                    {#if c.id === f.recommended}<span class="stag rec">{t('common:recommended')}</span>{/if}
                    <span class="size">{#if c.installed}<StatusDetail detail={statusMark('done', t('common:downloaded'))} />{:else}{formatBytes(c.size)}{/if}</span>
                  </button>
                {/each}
              </div>
              {#if !f.enabled}
                <p class="muted">{t('setup:you_can_download_it_later_from_the')}</p>
              {/if}
            </div>
          {/if}
        </div>
      </section>
    {:else if step === 'consent'}
      {#each pending as id (id)}
        <section class="px-win panel" aria-labelledby="lc-{id}">
          <span class="px-win-title px-chip" data-tone="amber" id="lc-{id}" use:slant>{t('common:licence_agreement')}</span>
          <LicenseConsent
            license={id}
            cancelLabel={t('setup:back')}
            onaccepted={() => onAccepted(id)}
            oncancel={() => (step = 'plan')}
          />
        </section>
      {/each}
    {:else}
      <section class="px-win panel dlp" aria-labelledby="dl-title">
        <span class="px-win-title px-chip" data-tone="amber" id="dl-title" use:slant>{t('setup:download')}</span>
        {#if queue.length === 0}
          <p>{t('setup:nothing_to_download_every_selected_model_is')}</p>
        {/if}
        {#if queue.length > 0}
          <!-- 全体の進捗と一時停止・再開：一括取得の全体操作のため一覧の先頭へ配置 -->
          <div class="summary">
            <span class="total" class:done={finished} aria-hidden="true"><span style="width: {(overall * 100).toFixed(1)}%"></span></span>
            <span class="pct">{Math.floor(overall * 100)}%</span>
            {#if running}
              <!-- 停止の予約中（文字認識の完了待ち）は無効 -->
              <button class="sbtn icon neutral bare" title={t('setup:pause')} aria-label={t('setup:pause')} disabled={paused} onclick={pause}>
                <Pause class="h-3.5 w-3.5" />
              </button>
            {:else if paused || failed}
              <button class="sbtn icon neutral bare" title={t('setup:resume')} aria-label={t('setup:resume')} onclick={resume}>
                <Play class="h-3.5 w-3.5" />
              </button>
            {:else}
              <!-- 完了時：操作列の幅を保持（割合の位置を固定） -->
              <span class="ctl-slot" aria-hidden="true"></span>
            {/if}
          </div>
        {/if}
        <ul class="dl">
          {#each queue as d (keyOf(d))}
            {@const k = keyOf(d)}
            <li data-state={states[k]}>
              <span class="name">{d.label}</span>
              <span class="muted feats">{#each d.features as x (x)}<span>{t(FEATURE_TITLES[x])}</span>{/each}</span>
              <span class="size">{formatBytes(d.size)}</span>
              <span class="st"><StatusDetail detail={stateMark(d)} /></span>
              <!-- 全体の行の操作列と同幅：割合の列を全体の行と縦に揃える -->
              <span class="ctl-slot" aria-hidden="true"></span>
              <!-- 進捗棒：区切り線と分離した行内の 2 段目（全行で常時表示、行の高さを固定） -->
              <span class="pbar" aria-hidden="true"><span style="width: {(fractionOf(d) * 100).toFixed(1)}%"></span></span>
            </li>
          {/each}
        </ul>
        {#if errors.apply}<p class="err">{errors.apply}</p>{/if}
      </section>
      <!-- 任意機能の誘導：取得と無関係のため枠外の右下へ文言のみで控えめに配置（ホームの通知の誘導と同じ文言リンクの外観） -->
      <div class="invite">
        <button class="link" bind:this={gameInvite} onclick={() => (gameOpen = true)}>{t('setup:mini_game_invite')}<span class="px-tri" aria-hidden="true"></span></button>
      </div>
    {/if}
  </main>

  {#if step === 'download'}
    <!-- 待ち時間用のパズル：取得一覧の上へ浮動表示（取得は並行で継続、閉じても進行状況を保持） -->
    <div class="float-back" role="presentation" hidden={!gameOpen}>
      <div
        class="px-win panel float"
        role="dialog"
        aria-modal="true"
        aria-labelledby="mp-title"
        tabindex="-1"
        bind:this={gameDialog}
        onkeydown={gameKey}
      >
        <span class="px-win-title px-chip" data-tone="amber" id="mp-title" use:slant>{t('setup:mini_game')}</span>
        <MirrorPuzzle>
          {#snippet tail()}
            <button class="close" title={t('common:close')} aria-label={t('common:close')} onclick={() => (gameOpen = false)}>
              <X />
            </button>
          {/snippet}
        </MirrorPuzzle>
        {#if queue.length > 0}
          <!-- 下端：全体の取得進捗（棒と割合の数値） -->
          <div class="float-foot">
            <Download class="dl-ico" aria-hidden="true" />
            <span class="total" class:done={finished} aria-hidden="true"><span style="width: {(overall * 100).toFixed(1)}%"></span></span>
            <span class="pct">{Math.floor(overall * 100)}%</span>
          </div>
        {/if}
      </div>
    </div>
  {/if}

  <footer class="actions" inert={gameOpen}>
    {#if step === 'check'}
      <button class="px-btn primary" disabled={!report || !usage || report.profile.cpu_supported === false} onclick={toPlan}>{t('setup:next')}</button>
    {:else if step === 'plan' || step === 'custom'}
      <p class="sum" class:warn={short}>
        {free != null
          ? t('setup:total_total_free_free', { total: formatBytes(total), free: formatBytes(free) })
          : t('setup:total_total', { total: formatBytes(total) })}{short ? t('setup:not_enough_free_space') : ''}
      </p>
      <button class="px-btn" onclick={() => (step = step === 'custom' ? 'plan' : 'check')}>{t('setup:back')}</button>
      {#if step === 'plan'}
        <button class="px-btn" onclick={() => (step = 'custom')}>{t('setup:customize')}</button>
      {/if}
      <button class="px-btn primary" disabled={short || reloading} onclick={approve}>
        {planned.length ? t('setup:accept_and_download') : t('setup:apply')}
      </button>
    {:else if step === 'consent'}
      <p class="sum">{t('setup:names_the_download_starts_once_you_agree', { names: pending.map((id) => (LICENSES[id] ? t(LICENSES[id].title) : id)).join(t('common:list_separator')) })}</p>
    {:else}
      <!-- 操作欄は手順の移動のみ。前画面：一時停止中・失敗後のみ（取得中の移動は不可）。
           開始：完了時、または必須機能のモデルの取得済みで有効 -->
      {#if !running && (paused || failed)}
        <button class="px-btn" onclick={backToSelect}>{t('setup:back')}</button>
      {/if}
      <button class="px-btn primary" disabled={running || !(finished || queue.length === 0 || requiredReady)} onclick={finish}>{t('setup:start')}</button>
    {/if}
  </footer>
</div>

<style>
  .setup {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
    gap: var(--ml-sp-4);
    height: calc(100vh - var(--ml-nav-h, 64px));
    padding: var(--ml-page-y) var(--ml-page-x);
    box-sizing: border-box;
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--ml-sp-6);
    flex-wrap: wrap;
  }
  .steps {
    display: flex;
    gap: var(--ml-sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .steps li {
    padding: 0 var(--ml-sp-3);
    border: 2px solid var(--ml-px-dim);
    color: var(--ml-px-mid);
    white-space: nowrap;
  }
  .steps li[aria-current='step'] {
    border-color: var(--ml-px-bone);
    background: var(--ml-px-bone);
    color: var(--ml-px-black);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: var(--ml-sp-9);
    min-height: 0;
    overflow-y: auto;
    padding: var(--ml-sp-6) var(--ml-sp-2) var(--ml-sp-2) var(--ml-sp-1);
  }
  .panel {
    padding-top: var(--ml-sp-7);
  }
  /* 推奨構成・カスタム：枠を固定し、内容のみスクロール（枠の見切れ防止） */
  .body.framed {
    overflow: hidden;
  }
  .plan {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr) max-content;
    column-gap: var(--ml-sp-6);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .plan li {
    display: grid;
    grid-column: 1 / -1;
    grid-template-columns: subgrid;
    align-items: center;
    min-height: var(--ml-sp-12);
    border-bottom: 2px dotted var(--ml-px-dim);
  }
  .plan li:last-child {
    border-bottom: 0;
  }
  .plan .feat {
    color: var(--ml-px-amber);
  }
  .plan .name {
    color: var(--ml-px-cream);
  }
  .plan .size {
    color: var(--ml-px-mid);
    text-align: right;
    white-space: nowrap;
  }
  .tabbed {
    position: relative;
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
    flex: 1;
    min-height: 0;
    /* 枠線（.frame）の領域を確保：内部の余白を枠線の内側から計測 */
    border: 2px solid transparent;
  }
  .frame {
    position: absolute;
    inset: -2px;
    background: var(--ml-px-black);
    border-top: 2px solid var(--ml-px-bone);
    border-left: 2px solid var(--ml-px-bone);
    border-right: 2px solid var(--ml-px-dim);
    border-bottom: 2px solid var(--ml-px-dim);
  }
  .subtabs {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    gap: var(--ml-sp-1);
    padding: var(--ml-sp-3) var(--ml-sp-7) 0;
    border-bottom: 2px solid var(--ml-px-dim);
  }
  .subtab {
    padding: 0 var(--ml-sp-4);
    line-height: var(--ml-sp-10);
    color: var(--ml-px-mid);
    white-space: nowrap;
  }
  .subtab:hover {
    background: var(--ml-px-dim);
    color: var(--ml-px-cream);
  }
  .subtab[aria-selected='true'] {
    background: var(--ml-px-amber);
    color: var(--ml-px-black);
  }
  .scroll {
    position: relative;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    padding: var(--ml-sp-3) var(--ml-sp-7) var(--ml-sp-4);
  }
  /* 構成診断：診断結果と利用用途を横並び（既定寸法で本文のスクロールを回避） */
  .check {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(max-content, 30%);
    align-items: start;
    gap: var(--ml-sp-6);
  }
  .muted {
    margin: 0;
    color: var(--ml-px-mid);
  }
  .hw {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: var(--ml-sp-2) var(--ml-sp-6);
    margin: 0;
  }
  .hw dt {
    color: var(--ml-px-amber);
  }
  .hw dd {
    display: flex;
    flex-direction: column;
    gap: var(--ml-sp-1);
    margin: 0;
    color: var(--ml-px-cream);
    overflow-wrap: anywhere;
  }
  .hw .parts {
    display: flex;
    flex-wrap: wrap;
    column-gap: var(--ml-sp-4);
  }
  .hw .sub {
    color: var(--ml-px-mid);
  }
  .fhead {
    display: flex;
    align-items: center;
    gap: var(--ml-sp-4);
    margin-bottom: var(--ml-sp-2);
  }
  .fhead .muted {
    flex: 1;
  }
  .opt {
    display: inline-flex;
    align-items: center;
    gap: var(--ml-sp-2);
    color: var(--ml-px-cream);
    white-space: nowrap;
    cursor: pointer;
  }
  .opt input {
    width: 24px;
    height: 24px;
    accent-color: var(--ml-px-amber);
  }
  .choice {
    width: 100%;
    min-height: var(--ml-sp-12);
    border-bottom: 2px dotted var(--ml-px-dim);
  }
  .choice:last-child {
    border-bottom: 0;
  }
  .choice:hover:not(:disabled) .name {
    color: var(--ml-px-amber);
  }
  .choice .name {
    color: var(--ml-px-cream);
  }
  .choice .size {
    margin-left: auto;
    color: var(--ml-px-mid);
    white-space: nowrap;
  }
  .off {
    opacity: 0.4;
  }
  /* 待ち時間用パズル：取得一覧の上へ浮動表示 */
  .float-back {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: grid;
    place-items: center;
    padding: var(--ml-sp-8);
    background: color-mix(in srgb, var(--ml-px-black) 70%, transparent);
  }
  .float-back[hidden] {
    display: none;
  }
  .float {
    position: relative;
    display: flex;
    flex-direction: column;
    width: min(960px, 100%);
    height: min(600px, 100%);
    box-shadow: 4px 4px 0 var(--ml-px-dim);
  }
  .float > :global(.mp) {
    flex: 1;
    min-height: 0;
  }
  .float-foot {
    display: flex;
    align-items: center;
    gap: var(--ml-sp-3);
    padding-top: var(--ml-sp-3);
    margin-top: var(--ml-sp-3);
    border-top: 2px solid var(--ml-px-dim);
    color: var(--ml-px-mid);
  }
  .float-foot :global(.dl-ico) {
    width: var(--ml-sp-6);
    height: var(--ml-sp-6);
    flex-shrink: 0;
  }
  /* 全体の取得進捗：一覧の進捗棒と同色 */
  .total {
    flex: 1;
    height: var(--ml-sp-2);
    background: var(--ml-px-dim);
  }
  .total > span {
    display: block;
    height: 100%;
    background: var(--ml-px-cream);
  }
  .total.done > span {
    background: var(--ml-px-amber);
  }
  .pct {
    min-width: 4ch;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  /* 割合の列（全体の行と各行で共通の幅、右揃え） */
  .summary .pct,
  .dl .st {
    flex-shrink: 0;
    width: var(--dl-st-w);
  }
  .pct {
    color: var(--ml-px-cream);
    font-variant-numeric: tabular-nums;
  }
  .float .close {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: var(--ml-sp-10);
    height: var(--ml-sp-10);
    color: var(--ml-px-mid);
  }
  .float .close:hover {
    color: var(--ml-px-cream);
  }
  .float .close :global(svg) {
    width: var(--ml-sp-6);
    height: var(--ml-sp-6);
  }
  /* 列：モデル名、機能、容量、状態、操作列（全行で縦に揃える、全体の行と右側の 2 列を共有） */
  .dl {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr) max-content var(--dl-st-w) 44px;
    column-gap: var(--ml-sp-4);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .dl li {
    position: relative;
    display: grid;
    grid-column: 1 / -1;
    grid-template-columns: subgrid;
    align-items: center;
    padding: var(--ml-sp-1) 0 var(--ml-sp-2);
    border-bottom: 2px dotted var(--ml-px-dim);
  }
  .dl li:last-child {
    padding-bottom: 0;
    border-bottom: 0;
  }
  .dl .name {
    color: var(--ml-px-cream);
  }
  .dl .feats {
    display: flex;
    column-gap: var(--ml-sp-3);
  }
  .dl .size {
    text-align: right;
    color: var(--ml-px-mid);
  }
  /* 全体の一時停止・再開：枠無しの図標（進捗の行へ溶け込む操作） */
  .sbtn.bare {
    height: var(--ml-sp-7);
    border-color: transparent;
    background: transparent;
  }
  .sbtn.bare:hover {
    border-color: transparent;
    color: var(--ml-px-cream);
  }
  .ctl-slot {
    flex-shrink: 0;
    width: 44px;
  }
  .summary {
    display: flex;
    align-items: center;
    gap: var(--ml-sp-4);
    min-height: var(--ml-sp-7);
    padding-bottom: 0;
    border-bottom: 2px solid var(--ml-px-dim);
  }
  /* 行の操作列（右端）と分離：行の操作との誤認防止のため左寄せ */
  /* 一括取得：枠は内容の高さまで、超過時は一覧のみスクロール（誘導文言を常時表示） */
  .dlp {
    /* 状態列：最大幅の表示（図標＋「100%」）に一致（図標 h-3.5、間隔 sp-1、数字 4 文字） */
    --dl-st-w: calc(0.875rem + var(--ml-sp-1) + 4ch);
    display: flex;
    flex-direction: column;
    flex: 0 1 auto;
    min-height: 0;
    padding-bottom: var(--ml-sp-2);
  }
  .dlp .dl {
    min-height: 0;
    overflow-y: auto;
  }
  /* 枠の直下へ寄せる（本文の段落間隔より狭く） */
  .invite {
    display: flex;
    justify-content: flex-end;
    margin-top: calc(var(--ml-sp-8) * -1);
    line-height: 1;
  }
  .link {
    display: inline-flex;
    align-items: center;
    gap: var(--ml-sp-2);
    color: var(--ml-px-amber);
  }
  .link:hover {
    color: var(--ml-px-cream);
  }
  /* 状態列の内部：図標は左端、割合は右端で全行の位置を統一 */
  .dl .st :global(.part) {
    width: 100%;
    justify-content: space-between;
  }
  .dl .st {
    display: flex;
    justify-content: flex-end;
    text-align: right;
    color: var(--ml-px-mid);
    font-variant-numeric: tabular-nums;
  }
  .dl li[data-state='run'] .st {
    color: var(--ml-px-amber);
  }
  .dl li[data-state='done'] .st {
    color: var(--ml-px-cream);
  }
  .dl li:is([data-state='error'], [data-state='cancel']) .st,
  .err {
    color: var(--ml-px-red);
  }
  .err {
    flex-basis: 100%;
    margin: 0;
  }
  .pbar {
    grid-column: 1 / -1;
    height: var(--ml-sp-1);
    margin-top: var(--ml-sp-1);
    background: var(--ml-px-dim);
  }
  .pbar > span {
    display: block;
    height: 100%;
    background: var(--ml-px-cream);
  }
  .actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: var(--ml-sp-2);
    padding-top: var(--ml-sp-2);
    border-top: 2px solid var(--ml-px-dim);
  }
  .sum {
    flex: 1;
    margin: 0;
    color: var(--ml-px-cream);
  }
  .sum.warn {
    color: var(--ml-px-red);
  }
  .px-btn {
    flex-shrink: 0;
    height: var(--ml-sp-12);
    padding: 0 var(--ml-sp-4);
    border: 2px solid var(--ml-px-dim);
    background: var(--ml-px-black);
    color: var(--ml-px-mid);
  }
  .px-btn:hover {
    color: var(--ml-px-cream);
    border-color: var(--ml-px-faint);
  }
  .px-btn.primary {
    border-color: var(--ml-px-amber);
    background: var(--ml-px-amber);
    color: var(--ml-px-black);
  }
  .px-btn:disabled {
    opacity: 0.4;
  }
</style>
