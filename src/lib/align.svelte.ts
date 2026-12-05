/**
 * 原文・訳文の語句対応の表示状態：対応の取得（初回ホバー時、結果は共有の保持領域へ保存、履歴の項目は記録）と、
 * 注目中の語句（ホバー・クリックで固定）。原文側・訳文側の表示部品（AlignedText）で 1 個を共有。
 */

import { alignTexts, onAlignModelChanged } from './ipc';
import { pairRanges, phraseUnits, unitLinks, type PairRange, type Span, type TokenLink } from './align';

export type Side = 'source' | 'target';
export interface Focus {
  side: Side;
  unit: number;
}

/** 保持する対応結果の上限（組数）。 */
const CACHE_LIMIT = 500;
// eslint-disable-next-line svelte/prefer-svelte-reactivity -- 描画に無関係の保持領域
const cache = new Map<string, Promise<TokenLink[] | null>>();
let watching = false;

/** モデルの取得・削除時は保持結果を破棄（未取得時の null を含む）。 */
function watchModel() {
  if (watching) return;
  watching = true;
  onAlignModelChanged(() => cache.clear()).catch(() => {
    watching = false;
  });
}

function fetchLinks(source: string, target: string, historyId: number | null): Promise<TokenLink[] | null> {
  const key = `${historyId ?? ''}\u0000${source}\u0000${target}`;
  let p = cache.get(key);
  if (!p) {
    p = alignTexts(source, target, historyId).catch(() => null);
    cache.set(key, p);
    if (cache.size > CACHE_LIMIT) cache.delete(cache.keys().next().value as string);
  }
  return p;
}

const inside = (u: Span, r: Span) => u.start >= r.start && u.end <= r.end;

export class Alignment {
  readonly sourceUnits: Span[];
  readonly targetUnits: Span[];
  readonly #pairs: PairRange[];
  /** 語句同士の対応。未取得・モデル未取得時は null。 */
  links = $state<[number, number][] | null>(null);
  focus = $state<Focus | null>(null);
  pinned = $state<Focus | null>(null);
  #loading = false;

  /** `historyId`：履歴の項目（照合結果を記録・再利用）。 */
  constructor(
    readonly source: string,
    readonly target: string,
    readonly historyId: number | null = null
  ) {
    this.#pairs = pairRanges(source, target);
    this.sourceUnits = this.#pairs.flatMap((p) => phraseUnits(source, p.source));
    this.targetUnits = this.#pairs.flatMap((p) => phraseUnits(target, p.target));
  }

  units(side: Side): Span[] {
    return side === 'source' ? this.sourceUnits : this.targetUnits;
  }

  /** 対応の取得（初回のみ）。 */
  load() {
    if (this.#loading || this.links || !this.#pairs.length) return;
    this.#loading = true;
    watchModel();
    void Promise.all(
      this.#pairs.map(async (pair) => {
        const links = await fetchLinks(
          this.source.slice(pair.source.start, pair.source.end),
          this.target.slice(pair.target.start, pair.target.end),
          this.historyId
        );
        if (!links) return null;
        const su = this.sourceUnits.filter((u) => inside(u, pair.source));
        const tu = this.targetUnits.filter((u) => inside(u, pair.target));
        const offS = this.sourceUnits.indexOf(su[0]);
        const offT = this.targetUnits.indexOf(tu[0]);
        return unitLinks(su, tu, pair, links).map(([i, j]) => [i + offS, j + offT] as [number, number]);
      })
    ).then((all) => {
      this.#loading = false;
      // モデル未取得：次回のホバーで再確認（取得後に有効化）。
      if (all.some((x) => x === null)) return;
      this.links = all.flat() as [number, number][];
    });
  }

  hover(side: Side, unit: number | null) {
    this.focus = unit == null ? null : { side, unit };
  }

  /** クリック：語句の強調を固定。同一語句の再クリックで解除。 */
  toggle(side: Side, unit: number) {
    const p = this.pinned;
    this.pinned = p && p.side === side && p.unit === unit ? null : { side, unit };
  }

  /** 注目中の語句（固定を優先）と、その対応先の語句番号。 */
  readonly active = $derived.by(() => {
    const f = this.pinned ?? this.focus;
    if (!f || !this.links) return null;
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 算出毎に新規生成（変更無し）
    const linked = new Set<number>();
    for (const [i, j] of this.links) {
      if (f.side === 'source' && i === f.unit) linked.add(j);
      if (f.side === 'target' && j === f.unit) linked.add(i);
    }
    return { focus: f, linked };
  });

  /** 語句の強調：`self`（注目中）、`link`（対応先）、null。 */
  mark(side: Side, unit: number): 'self' | 'link' | null {
    const a = this.active;
    if (!a) return null;
    if (a.focus.side === side) return a.focus.unit === unit ? 'self' : null;
    return a.linked.has(unit) ? 'link' : null;
  }
}

/** 表示中の組の状態：同一の原文・訳文へは同一の状態（再描画で注目・固定を維持）。 */
// eslint-disable-next-line svelte/prefer-svelte-reactivity -- 描画に無関係の保持領域
const instances = new Map<string, Alignment>();

export function alignmentFor(
  source: string | null | undefined,
  target: string | null | undefined,
  historyId: number | null = null
): Alignment | null {
  if (!source?.trim() || !target?.trim()) return null;
  const key = `${historyId ?? ''}\u0000${source}\u0000${target}`;
  let a = instances.get(key);
  if (!a) {
    a = new Alignment(source, target, historyId);
    instances.set(key, a);
    if (instances.size > CACHE_LIMIT) instances.delete(instances.keys().next().value as string);
  }
  return a;
}
