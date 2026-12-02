/**
 * ファイル翻訳の表示画像の保持（画像・PDF のページ）：作成済み・作成中の結果をキー単位で保持し、
 * 再表示・先読みの重複作成を回避。容量（バイト数）の上限超過時は最終使用の古い順に破棄。
 */

interface Entry<T> {
  value: Promise<T>;
  /** 作成済みの容量（作成中は 0）。 */
  size: number;
}

export class SheetCache<T> {
  #entries = new Map<string, Entry<T>>();
  #total = 0;

  /**
   * @param limit 容量の上限（バイト数）。最新の 1 件は上限超過でも保持。
   * @param sizeOf 作成結果の容量。
   */
  constructor(
    private readonly limit: number,
    private readonly sizeOf: (value: T) => number
  ) {}

  /** 保持中の件数。 */
  get size(): number {
    return this.#entries.size;
  }

  /** 保持の有無（作成中を含む）。 */
  has(key: string): boolean {
    return this.#entries.has(key);
  }

  /** キーの結果（未保持の場合は `load` で作成）。作成の失敗時は保持せず、次回に再作成。 */
  get(key: string, load: () => Promise<T>): Promise<T> {
    const kept = this.#entries.get(key);
    if (kept) {
      // 最終使用の順へ更新
      this.#entries.delete(key);
      this.#entries.set(key, kept);
      return kept.value;
    }
    const entry: Entry<T> = { value: load(), size: 0 };
    this.#entries.set(key, entry);
    entry.value.then(
      (value) => {
        if (this.#entries.get(key) !== entry) return;
        entry.size = this.sizeOf(value);
        this.#total += entry.size;
        this.#trim(key);
      },
      () => {
        if (this.#entries.get(key) === entry) this.#entries.delete(key);
      }
    );
    return entry.value;
  }

  /**
   * 作成済みの結果を別キーへも登録（自動判定の回転を確定値のキーで再利用）。
   * 容量は登録ごとに計上（共有の結果も個別に計上し、上限を安全側へ）。
   */
  alias(key: string, value: T): void {
    if (this.#entries.has(key)) return;
    const size = this.sizeOf(value);
    this.#entries.set(key, { value: Promise.resolve(value), size });
    this.#total += size;
    this.#trim(key);
  }

  /** 条件に一致するキーの破棄（作成中の結果も保持対象外）。 */
  drop(match: (key: string) => boolean): void {
    for (const [key, entry] of this.#entries) {
      if (!match(key)) continue;
      this.#entries.delete(key);
      this.#total -= entry.size;
    }
  }

  /** 全件の破棄。 */
  clear(): void {
    this.#entries.clear();
    this.#total = 0;
  }

  #trim(keep: string) {
    for (const [key, entry] of this.#entries) {
      if (this.#total <= this.limit) return;
      if (key === keep) continue;
      this.#entries.delete(key);
      this.#total -= entry.size;
    }
  }
}
