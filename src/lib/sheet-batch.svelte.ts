/**
 * ファイル翻訳の一括翻訳：一覧の全項目（画像・PDF のページ）を先頭から順次翻訳。
 *
 * 表示中の項目の要求を優先し、以降は未翻訳の項目を先頭から処理（前ページの訳文を文脈へ使用）。
 * 翻訳の実処理・結果の保持は呼出し側（`BatchDeps`）。中止後も表示中の項目の要求は処理。
 */

/** 一括翻訳の実処理（呼出し側で注入）。 */
export interface BatchDeps<R> {
  /**
   * 項目の翻訳（描画・読込・翻訳・結果の保持を含む）。`run`：進行通知の実行番号
   * （0：表示側の通知の対象外）、`bytes`：表示中の描画画像（再描画の省略）。
   */
  translate(index: number, target: string, run: number, bytes?: Uint8Array): Promise<R>;
  /** 項目の翻訳済み（訳文言語・現在の回転で完了）の判定。 */
  done(index: number, target: string): boolean;
  /** 項目の現在の入力の識別（回転等）。識別の異なる処理中の翻訳は表示の要求と非共有。 */
  variant?(index: number): string | number;
  /** 項目の保留（ファイル単位の中止）：一括翻訳の対象外、表示の要求のみ処理。 */
  held?(index: number): boolean;
}

type Waiter<R> = { ok: (r: R) => void; fail: (e: unknown) => void };
type Request<R> = {
  index: number;
  target: string;
  variant: string | number;
  run: number;
  bytes?: Uint8Array;
  waiters: Waiter<R>[];
};

export class SheetBatch<R> {
  /** 項目数（0：一括翻訳なし）。 */
  total = $state(0);
  /** 現在の訳文言語で翻訳済みの項目数。 */
  finished = $state(0);
  /** 失敗した項目数（表示時に再試行）。 */
  failed = $state(0);
  /** 処理中。 */
  running = $state(false);
  /** 利用者の中止（表示中の項目の要求のみ処理）。 */
  stopped = $state(false);

  #deps: BatchDeps<R>;
  #target = $state<string | null>(null);
  #generation = 0;
  #requests: Request<R>[] = [];
  #current: Request<R> | null = null;
  /** 完了待機（`drain`）の通知先：処理の終了時に完了の可否を通知。 */
  #drains: ((complete: boolean) => void)[] = [];
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（件数は failed へ反映）
  #failures = new Set<number>();

  /** 現在の訳文言語（最初の要求まで null）。 */
  get target(): string | null {
    return this.#target;
  }

  constructor(deps: BatchDeps<R>) {
    this.#deps = deps;
  }

  /** 一覧の入替：処理中の結果は破棄し、新しい一覧で待機（開始は最初の要求時）。 */
  reset(total: number) {
    this.#generation++;
    for (const r of this.#requests) r.waiters.forEach((w) => w.fail(new BatchReset()));
    this.#requests = [];
    if (this.#current) this.#current.waiters.forEach((w) => w.fail(new BatchReset()));
    this.#current = null;
    this.#settleDrains(false);
    this.#failures.clear();
    this.#target = null;
    this.total = total;
    this.finished = 0;
    this.failed = 0;
    this.stopped = false;
    this.running = false;
  }

  /** 一覧への追加（`total`：追加後の項目数）：翻訳済みの結果を維持し、未翻訳の項目を継続して処理。 */
  extend(total: number) {
    this.total = total;
    this.#count();
    if (this.#target != null && !this.stopped) this.#kick();
  }

  /** 項目の翻訳の失敗（現在の訳文言語）。 */
  failedAt(index: number): boolean {
    return this.#failures.has(index);
  }

  /**
   * 表示中の訳文言語（翻訳済みの表示を含む）。変更時は全項目を新しい言語で再開
   * （出力・進捗も新しい言語）。
   */
  use(target: string) {
    if (this.#retarget(target)) this.#kick();
  }

  /** 訳文言語の切替（変更の有無を返却）。 */
  #retarget(target: string): boolean {
    if (target === this.#target) return false;
    this.#target = target;
    this.#failures.clear();
    this.failed = 0;
    this.#count();
    return true;
  }

  #variant(index: number): string | number {
    return this.#deps.variant?.(index) ?? 0;
  }

  /** 表示中の項目の翻訳を要求（最優先）。訳文言語の変更時は全項目を新しい言語で再開。 */
  request(index: number, target: string, run: number, bytes?: Uint8Array): Promise<R> {
    this.#retarget(target);
    const variant = this.#variant(index);
    return new Promise<R>((ok, fail) => {
      const cur = this.#current;
      if (cur && cur.index === index && cur.target === target && cur.variant === variant) {
        cur.waiters.push({ ok, fail });
        return;
      }
      this.#requests = this.#requests.filter((r) => {
        if (r.index !== index) return true;
        // 同一項目の従前の要求（表示の再要求）：新しい要求へ統合
        r.waiters.forEach((w) => w.fail(new BatchReset()));
        return false;
      });
      this.#requests.unshift({ index, target, variant, run, bytes, waiters: [{ ok, fail }] });
      this.#count();
      this.#kick();
    });
  }

  /** 中止：処理中の項目の完了後に停止。 */
  stop() {
    this.stopped = true;
  }

  /** 範囲（`from`〜`to` の前）の失敗の解除と処理の再開（ファイル単位の再開・再試行）。 */
  retry(from: number, to: number) {
    for (let i = from; i < to; i++) this.#failures.delete(i);
    this.failed = this.#failures.size;
    if (this.#target != null && !this.stopped) this.#kick();
  }

  /**
   * 範囲（`from`〜`to` の前）の項目の一覧からの除外：当該項目の要求・失敗は破棄、
   * 後続の項目の番号は詰めて維持（`total`：除外後の項目数）。
   */
  remove(from: number, to: number, total: number) {
    const count = to - from;
    const shift = (i: number) => (i >= to ? i - count : i);
    const gone = (i: number) => i >= from && i < to;
    this.#requests = this.#requests.filter((r) => {
      if (!gone(r.index)) return true;
      r.waiters.forEach((w) => w.fail(new BatchReset()));
      return false;
    });
    for (const r of this.#requests) r.index = shift(r.index);
    const cur = this.#current;
    if (cur) {
      if (gone(cur.index)) {
        // 処理中の除外項目：結果は破棄（失敗の記録も対象外）
        cur.waiters.forEach((w) => w.fail(new BatchReset()));
        cur.waiters = [];
        cur.index = -1;
      } else cur.index = shift(cur.index);
    }
    const failures = [...this.#failures].filter((i) => !gone(i)).map(shift);
    this.#failures.clear();
    failures.forEach((i) => this.#failures.add(i));
    this.failed = this.#failures.size;
    this.total = total;
    this.#count();
  }

  /** 再開：未翻訳の項目を先頭から処理。 */
  resume() {
    this.stopped = false;
    this.#failures.clear();
    this.failed = 0;
    this.#kick();
  }

  /**
   * 全項目の翻訳の完了待機（出力前の翻訳）：中止中・失敗済みの項目を含めて再開し、処理の終了まで待機。
   * 返却：完了（true）、中止・一覧の入替・訳文言語の未確定（false）。失敗の残存は `failed` で判定。
   */
  drain(): Promise<boolean> {
    // 訳文言語の未確定（表示の最初の要求の前）：翻訳対象なし、完了扱い不可
    if (this.#target == null) return Promise.resolve(false);
    this.resume();
    if (!this.running) return Promise.resolve(true);
    return new Promise<boolean>((ok) => this.#drains.push(ok));
  }

  #settleDrains(complete: boolean) {
    const drains = this.#drains;
    this.#drains = [];
    drains.forEach((ok) => ok(complete));
  }

  /** 翻訳済みの項目数の再集計（回転・訳文言語の変更時）。 */
  recount() {
    this.#count();
  }

  #count() {
    if (this.#target == null) return;
    let n = 0;
    for (let i = 0; i < this.total; i++) if (this.#deps.done(i, this.#target)) n++;
    this.finished = n;
  }

  /** 次の処理対象：要求の先頭、無い場合（中止中を除く）は未翻訳・未失敗の先頭の項目。 */
  #next(): Request<R> | null {
    const asked = this.#requests.shift();
    if (asked) return asked;
    const target = this.#target;
    if (this.stopped || target == null) return null;
    for (let i = 0; i < this.total; i++) {
      if (this.#deps.held?.(i)) continue;
      if (!this.#failures.has(i) && !this.#deps.done(i, target)) return { index: i, target, variant: this.#variant(i), run: 0, waiters: [] };
    }
    return null;
  }

  /** 失敗の記録（現在の訳文言語の要求のみ、切替前の言語の結果は対象外）。 */
  #settle(req: Request<R>, ok: boolean) {
    if (req.target !== this.#target || req.index < 0) return;
    if (ok) this.#failures.delete(req.index);
    else this.#failures.add(req.index);
  }

  #kick() {
    if (this.running) return;
    this.running = true;
    void this.#loop(this.#generation);
  }

  async #loop(generation: number) {
    try {
      for (;;) {
        if (generation !== this.#generation) return;
        const req = this.#next();
        if (!req) return;
        this.#current = req;
        try {
          const r = await this.#deps.translate(req.index, req.target, req.run, req.bytes);
          if (generation !== this.#generation) return;
          // 未翻訳のブロックが残る結果（途中の失敗）は失敗扱い（表示は部分結果、再開時に再試行）
          this.#settle(req, req.index >= 0 && this.#deps.done(req.index, req.target));
          req.waiters.forEach((w) => w.ok(r));
        } catch (e) {
          if (generation !== this.#generation) return;
          this.#settle(req, false);
          req.waiters.forEach((w) => w.fail(e));
        } finally {
          if (this.#current === req) this.#current = null;
        }
        this.failed = this.#failures.size;
        this.#count();
      }
    } finally {
      if (generation === this.#generation) {
        this.running = false;
        this.#settleDrains(!this.stopped);
      }
    }
  }
}

/** 一覧の入替・同一項目の再要求による要求の破棄（表示側は無視）。 */
export class BatchReset extends Error {
  constructor() {
    super('batch reset');
    this.name = 'BatchReset';
  }
}
