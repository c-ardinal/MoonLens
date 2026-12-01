/**
 * ウィンドウ内描画のツールチップ（`title` 属性の代替）。
 *
 * `title` 属性のツールチップは WebView2 が別プロセスの別ウィンドウとして表示し、
 * 翻訳ウィンドウのキャプチャ除外（`lens_shield`）の対象外。ウィンドウ翻訳の読取領域内に
 * 出現すると新規テキストとして読取られ、再翻訳が発生する。本部品はウィンドウ内の DOM 要素として
 * 描画するため、ウィンドウと同時にキャプチャから除外。
 *
 * 使用法：`<button use:tooltip={t('common:close')}>`、説明付きは
 * `use:tooltip={{ head: 名称, body: 概要 }}`（本文は改行対応）。表示位置は要素の直下
 * （不足時は直上）で、ウィンドウ内へ補正。
 */

/** 見出し 1 行と本文（任意、複数行）。文字列は見出しのみ。 */
export type TipContent =
  | string
  | { head: string; body?: string }
  | null
  | undefined;

interface Tip {
  head: string;
  body: string;
}

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** ホバーから表示までの待機時間（ms）。 */
export const SHOW_DELAY_MS = 500;
/** ウィンドウ端との最小間隔（px）。 */
const EDGE = 4;
/** 要素との間隔（px）。 */
const GAP = 6;

function normalize(c: TipContent): Tip | null {
  if (!c) return null;
  const tip =
    typeof c === "string"
      ? { head: c, body: "" }
      : { head: c.head, body: c.body ?? "" };
  return tip.head.trim() || tip.body.trim() ? tip : null;
}

/**
 * 表示位置（左上、ウィンドウ座標）。要素の直下・中央揃えを基本とし、下側の不足時は直上、
 * 上下とも不足時は下端揃え。左右・上下ともウィンドウ内へ補正。
 */
export function placeTip(
  anchor: Box,
  size: { width: number; height: number },
  view: { width: number; height: number },
): { left: number; top: number } {
  const clamp = (v: number, max: number) =>
    Math.max(EDGE, Math.min(v, max - EDGE));
  const left = clamp(
    anchor.left + anchor.width / 2 - size.width / 2,
    view.width - size.width,
  );
  const below = anchor.top + anchor.height + GAP;
  const above = anchor.top - GAP - size.height;
  let top: number;
  if (below + size.height <= view.height - EDGE) top = below;
  else if (above >= EDGE) top = above;
  else top = view.height - EDGE - size.height;
  return { left, top: Math.max(EDGE, top) };
}

/** 文書内で唯一の表示要素（同時表示は 1 件）。 */
let host: HTMLDivElement | null = null;
let owner: HTMLElement | null = null;
let timer: ReturnType<typeof setTimeout> | null = null;

function hostOf(doc: Document): HTMLDivElement {
  if (host && host.ownerDocument === doc && host.isConnected) return host;
  host = doc.createElement("div");
  host.className = "ml-tip";
  host.id = "ml-tip";
  host.setAttribute("role", "tooltip");
  host.hidden = true;
  doc.body.appendChild(host);
  return host;
}

function render(el: HTMLDivElement, tip: Tip) {
  el.replaceChildren();
  const doc = el.ownerDocument;
  if (tip.head.trim()) {
    const h = doc.createElement("div");
    h.className = "ml-tip-head";
    h.textContent = tip.head;
    el.appendChild(h);
  }
  if (tip.body.trim()) {
    const b = doc.createElement("div");
    b.className = "ml-tip-body";
    b.textContent = tip.body;
    el.appendChild(b);
  }
}

function cancel() {
  if (timer !== null) clearTimeout(timer);
  timer = null;
}

/** 表示中のツールチップを消去。 */
export function hideTip() {
  cancel();
  if (owner) owner.removeAttribute("aria-describedby");
  owner = null;
  if (host) host.hidden = true;
}

function show(node: HTMLElement, tip: Tip) {
  cancel();
  if (!node.isConnected) return;
  const el = hostOf(node.ownerDocument);
  render(el, tip);
  el.hidden = false;
  el.style.left = "0px";
  el.style.top = "0px";
  const r = node.getBoundingClientRect();
  const view = node.ownerDocument.documentElement;
  const at = placeTip(
    { left: r.left, top: r.top, width: r.width, height: r.height },
    { width: el.offsetWidth, height: el.offsetHeight },
    {
      width: view.clientWidth || window.innerWidth,
      height: view.clientHeight || window.innerHeight,
    },
  );
  el.style.left = `${Math.round(at.left)}px`;
  el.style.top = `${Math.round(at.top)}px`;
  owner = node;
  node.setAttribute("aria-describedby", el.id);
}

/** 文書単位の消去契機（ウィンドウ外へのポインタ移動・フォーカス喪失・スクロール）。 */
const wired = new WeakSet<Document>();
function wire(doc: Document) {
  if (wired.has(doc)) return;
  wired.add(doc);
  const win = doc.defaultView;
  doc.documentElement.addEventListener("mouseleave", hideTip);
  doc.addEventListener("scroll", hideTip, true);
  doc.addEventListener("keydown", (e) => {
    if (e.key === "Escape") hideTip();
  });
  win?.addEventListener("blur", hideTip);
}

/**
 * Svelte アクション：ホバー（`SHOW_DELAY_MS` 後）とキーボードフォーカスで表示、離脱・押下で消去。
 * 要素に読上用の名称が無い場合（アイコンのみのボタン等）は見出しを `aria-label` へ設定。
 */
export function tooltip(node: HTMLElement, content: TipContent) {
  let tip = normalize(content);
  wire(node.ownerDocument);
  // 読上用の名称の無い要素（アイコンのみ）：見出しを名称として設定
  const unnamed =
    !node.getAttribute("aria-label") &&
    node.getAttribute("role") !== "presentation" &&
    !node.textContent?.trim();
  function label() {
    if (!unnamed) return;
    if (tip?.head) node.setAttribute("aria-label", tip.head);
    else node.removeAttribute("aria-label");
  }
  label();

  const enter = (e: PointerEvent) => {
    if (e.pointerType === "touch" || !tip) return;
    const t = tip;
    cancel();
    timer = setTimeout(() => show(node, t), SHOW_DELAY_MS);
  };
  const leave = () => {
    if (owner === node || timer !== null) hideTip();
  };
  const focus = () => {
    if (tip && node.matches(":focus-visible")) show(node, tip);
  };
  node.addEventListener("pointerenter", enter);
  node.addEventListener("pointerleave", leave);
  node.addEventListener("pointerdown", hideTip);
  node.addEventListener("focusin", focus);
  node.addEventListener("focusout", leave);

  return {
    update(next: TipContent) {
      tip = normalize(next);
      label();
      if (owner !== node) return;
      if (tip) show(node, tip);
      else hideTip();
    },
    destroy() {
      if (owner === node) hideTip();
      node.removeEventListener("pointerenter", enter);
      node.removeEventListener("pointerleave", leave);
      node.removeEventListener("pointerdown", hideTip);
      node.removeEventListener("focusin", focus);
      node.removeEventListener("focusout", leave);
    },
  };
}
