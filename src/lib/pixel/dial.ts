/**
 * ホームの魔法陣メニュー：幾何計算（純関数）と描画。
 * 寸法は UI 第5案のモック（論理 640×368、外周ルーン環 半径 158）を基準に比例配分。
 * 選択中の項目は常に右上（-54 度）へ回転し、見出し帯と接続。
 * 描画は 4 種：静止層（drawDial）、動作層（drawDialMotion：光点・波紋・中心核の円）、中心の月（drawMoon）、
 * 回転体（drawRotor：ルーン環・中心核の正方形。CSS で等速回転）。
 * 動作層・回転体は静止層の下へ重ね、再描画しても文字の 2 値化処理を伴わない軽量構成。
 */
import { type Color, Pix } from './pix';
import { ICONS, MINI_RUNES, RUNES, type IconName } from './glyphs';

export interface DialItem {
  /** 魔法陣上の名札。 */
  label: string;
  /** 見出し帯の機能名。省略時は label。 */
  title?: string;
  icon: IconName;
  /** 実行不可。破線枠と赤い × 印で表示。 */
  locked?: boolean;
}

export interface DialGeometry {
  cx: number;
  cy: number;
  /** 外周ルーン環の半径。 */
  r: number;
  /** 各項目ノードの中心（items と同順）。 */
  nodes: { x: number; y: number; angle: number }[];
}

/** 選択項目の向き（度）。右上の見出し帯側。 */
export const SELECTED_ANGLE = -54;
/** 右側の情報欄の幅（論理画素）。 */
export const SIDE_WIDTH = 324;
export const NODE_HIT_RADIUS = 26;

/** 外周の外縁（光点の周回・点線環）の半径比。r + 20q（q = r / 158）。 */
const OUTER = 1 + 20 / 158;
/** 魔法陣の幅に対する外周ルーン環の半径比（左右の余白を含む区画幅 = r / RADIUS_RATIO）。 */
const RADIUS_RATIO = 0.44;
/** 既定の構図（論理 640×368）の半径。拡大は homeDot の倍率で行い、構図の比率を維持。 */
const DESIGN_R = Math.floor((640 - SIDE_WIDTH) * RADIUS_RATIO);
/** 魔法陣の上下の余白（論理画素）。 */
const DIAL_PAD = 6;

/**
 * ホームの骨格：魔法陣の中心・半径と、右側の情報欄の左端（side）。
 * 魔法陣と情報欄（幅 reserve）を 1 組として中央へ配置し、情報欄は常に魔法陣の右側。
 * 半径は既定の構図（DESIGN_R）が上限：拡大は homeDot の倍率で行い、構図の比率を維持。
 * 論理寸法が既定未満の場合のみ、外周まで表示領域へ収まる寸法へ縮小。
 */
export function homeFrame(w: number, h: number, reserve = SIDE_WIDTH): { cx: number; cy: number; r: number; side: number } {
  const free = Math.max(160, w - reserve);
  const r = Math.max(40, Math.floor(Math.min(free * RADIUS_RATIO, (h - DIAL_PAD * 2) / (2 * OUTER), DESIGN_R)));
  const slot = Math.min(free, Math.ceil(r / RADIUS_RATIO));
  const left = Math.max(0, Math.floor((w - slot - reserve) / 2));
  return { cx: left + Math.round(slot / 2), cy: Math.round(h / 2), r, side: left + slot };
}

/**
 * 論理解像度 w×h の配置（homeFrame 準拠）。
 * selected は小数も可（回転演出の途中経過）。外周は情報欄の手前で完結。
 */
export function dialGeometry(w: number, h: number, count: number, selected: number, reserve = SIDE_WIDTH): DialGeometry {
  const { cx, cy, r } = homeFrame(w, h, reserve);
  const step = 360 / Math.max(1, count);
  const rn = r * 0.76;
  const nodes = Array.from({ length: count }, (_, i) => {
    const angle = SELECTED_ANGLE + (i - selected) * step;
    const t = (angle * Math.PI) / 180;
    return { x: Math.round(cx + rn * Math.cos(t)), y: Math.round(cy + rn * Math.sin(t)), angle };
  });
  return { cx, cy, r, nodes };
}

/** 座標に該当する項目番号。該当なしは null。 */
export function hitTest(geo: DialGeometry, x: number, y: number): number | null {
  let best: number | null = null;
  let bestD = NODE_HIT_RADIUS;
  geo.nodes.forEach((n, i) => {
    const d = Math.hypot(n.x - x, n.y - y);
    if (d <= bestD) {
      best = i;
      bestD = d;
    }
  });
  return best;
}

/** 銘板の中心：外周ルーン環（半径 r）上、ノードの角度の延長線上。 */
export function plateCenter(geo: DialGeometry, i: number): { x: number; y: number } {
  const t = (geo.nodes[i].angle * Math.PI) / 180;
  return { x: Math.round(geo.cx + geo.r * Math.cos(t)), y: Math.round(geo.cy + geo.r * Math.sin(t)) };
}

/** 銘板の高さ（論理画素）。 */
const PLATE_H = 20;

/**
 * 銘板：黒地・魔法陣と同色の枠線、両端へノードと同形の菱形。番号｜名称の 1 行。
 * 中心 (x, y) 基準、右端は limit まで。下層のルーン環を黒地で遮蔽し、環へ埋め込む形。
 */
function plate(p: Pix, x: number, y: number, num: string, label: string, hov: boolean, lock: boolean, limit: number) {
  const nw = p.textW(num);
  const w = nw + p.textW(label) + 22 + (lock ? 16 : 0);
  // 表示領域・情報欄の手前へ収める（回転演出中の左右端の位置を含む）
  const px = Math.max(4, Math.min(limit - w, Math.round(x - w / 2))),
    py = Math.max(4, Math.min(p.h - PLATE_H - 4, Math.round(y - PLATE_H / 2)));
  const fc = hov ? 9 : lock ? 3 : 5;
  p.rect(px - 2, py - 2, w + 4, PLATE_H + 4, 0);
  p.hl(px, py, w, fc);
  p.hl(px, py + PLATE_H - 1, w, fc);
  p.vl(px, py, PLATE_H, fc);
  p.vl(px + w - 1, py, PLATE_H, fc);
  p.diamond(px, py + PLATE_H / 2, 3, fc, 0);
  p.diamond(px + w - 1, py + PLATE_H / 2, 3, fc, 0);
  p.text(num, px + 6, py + 2, hov ? 9 : lock ? 3 : 4);
  p.vl(px + 10 + nw, py + 4, PLATE_H - 8, 3);
  p.text(label, px + 15 + nw, py + 2, hov ? 9 : lock ? 3 : 6);
  if (lock) {
    const ex = px + w - 18;
    p.line(ex, py + 6, ex + 8, py + 14, 7);
    p.line(ex + 8, py + 6, ex, py + 14, 7);
  }
}

function runeRing(p: Pix, cx: number, cy: number, r: number, n: number, set: readonly (readonly string[])[], c: Color) {
  const w = set[0][0].length,
    h = set[0].length;
  for (let i = 0; i < n; i++) {
    const t = ((i / n) * 360 - 90) * (Math.PI / 180);
    p.icon(set[i % set.length], Math.round(cx + r * Math.cos(t) - w / 2), Math.round(cy + r * Math.sin(t) - h / 2), c);
  }
}

/** 名札の高さ（論理画素）：文字 16 ＋上下 2（表示 4px）。 */
export const CHIP_H = 20;
/** 名札の標識（正方形）の一辺と、文字との間隔（論理画素。表示 16px・8px）。 */
const MARK = 8;
const MARK_GAP = 4;

/** 斜めの名札（背景つき）。戻り値は幅。mark 指定時は文字の左へ正方形の標識を描画。 */
export function chip(p: Pix, x: number, y: number, s: string, fg: Color, bg: Color, mark = false, pad = 8, k = 0.3) {
  const lead = mark ? MARK + MARK_GAP : 0;
  const w = p.textW(s) + lead + pad * 2;
  p.slab(x, y, w, CHIP_H, k, bg);
  if (mark) p.rect(x + pad + 3, y + (CHIP_H - MARK) / 2, MARK, MARK, fg);
  p.text(s, x + pad + 3 + lead, y + 2, fg);
  return w;
}

export interface DialState {
  items: DialItem[];
  selected: number;
  hover: number | null;
  /** 回転演出中の表示位置（小数可）。省略時は selected。 */
  turn?: number;
  /** 見出し帯の左端（論理座標）。選択ノードから接続線を描画。 */
  anchor?: { x: number; y: number };
}

const geometryOf = (p: Pix, s: DialState, reserve: number) =>
  dialGeometry(p.w, p.h, s.items.length, s.turn ?? s.selected, reserve);

/**
 * 回転体：外周・内周のルーン環と中心核の 2 枚の正方形。
 * 各回転体は専用の小型 Canvas へ 1 度だけ描画し、表示側の CSS 回転（線形・等速）で回す。
 * 毎フレームのドット再配置（ルーン単位の段階的な移動）を避け、滑らかな回転を実現。
 * degPerSec：回転速度（負値は反時計回り）、start：初期角度。
 */
export const ROTORS = [
  { id: 'outer', degPerSec: 3, start: 0 },
  { id: 'inner', degPerSec: -8, start: 6 },
  { id: 'core-a', degPerSec: 24, start: 0 },
  { id: 'core-b', degPerSec: -36, start: 45 }
] as const;
export type RotorId = (typeof ROTORS)[number]['id'];

const coreRadius = (q: number) => Math.round(34 * Math.min(1, q + 0.15));

/** 中心の月の半径（論理画素）。回転体（正方形）の頂点が枠環の外側へ出る寸法。 */
export const moonRadius = (r: number) => Math.round(coreRadius(r / 158) * 0.47);

/**
 * 月面の区分（アプリアイコンと同形）：左側が明部の三日月、残余は影。円外は null。
 * x・y は月の中心基準。
 */
export function moonPart(x: number, y: number, r: number): 'lit' | 'shade' | null {
  if (x * x + y * y > r * r + r) return null;
  const k = 0.42;
  return (x - r * k) ** 2 + (y + r * k * 0.55) ** 2 > (r * 0.92) ** 2 ? 'lit' : 'shade';
}

/** 月の枠環の半径と、月の Canvas 寸法（論理画素、奇数：中心画素を魔法陣の中心と一致）。 */
const moonRing = (r: number) => moonRadius(r) + 3;
export const moonSize = (r: number) => moonRing(r) * 2 + 1;

/**
 * 中心の月：黒地の円盤と枠環、淡琥珀の三日月、網点の影。p は moonSize 四方。
 * 専用の Canvas へ 1 度だけ描画し、回転体（正方形）の背面へ配置。
 */
export function drawMoon(p: Pix, r: number) {
  const c = (p.w - 1) / 2;
  const m = moonRadius(r);
  p.clear();
  p.fcircle(c, c, m + 3, 0);
  p.circle(c, c, m + 3, 5);
  for (let y = -m; y <= m; y++)
    for (let x = -m; x <= m; x++) {
      const part = moonPart(x, y, m);
      if (part === 'lit') p.px(c + x, c + y, 6);
      else if (part === 'shade') p.dither(c + x, c + y, 1, 1, 0, 3, 5 / 16);
    }
}

/** 回転体の Canvas 寸法（論理画素、奇数：中心画素を回転中心と一致）。 */
export function rotorSize(id: RotorId, r: number): number {
  const q = r / 158;
  const half = id === 'outer' ? r + 6 : id === 'inner' ? Math.round(r * 0.456) - 4 : coreRadius(q);
  return half * 2 + 1;
}

/** 回転体の描画（角度 0、Canvas 中心が回転中心）。p は rotorSize 四方。 */
export function drawRotor(p: Pix, id: RotorId, r: number) {
  const q = r / 158;
  const c = (p.w - 1) / 2;
  p.clear();
  if (id === 'outer') runeRing(p, c, c, r, Math.round(52 * q), RUNES, 5);
  else if (id === 'inner') runeRing(p, c, c, Math.round(r * 0.456) - 11, 30, MINI_RUNES, 4);
  else {
    const cr = coreRadius(q);
    const rad = id === 'core-a' ? cr - 6 : cr - 12;
    const pts = [0, 1, 2, 3].map((i) => {
      const a = (i * 90 * Math.PI) / 180;
      return [c + rad * Math.cos(a), c + rad * Math.sin(a)] as const;
    });
    pts.forEach((a, i) => p.line(a[0], a[1], pts[(i + 1) % 4][0], pts[(i + 1) % 4][1], id === 'core-a' ? 5 : 4));
  }
}

/**
 * 動作層：背景円・外周の光点・選択ノードの波紋・中心核の円と核。
 * ルーン環と正方形は回転体（drawRotor）として別層で回転。t は経過秒（静止表示は 0）。
 */
export function drawDialMotion(p: Pix, s: DialState, t: number, reserve = SIDE_WIDTH) {
  const geo = geometryOf(p, s, reserve);
  const { cx, cy, r } = geo;
  const q = r / 158;
  p.clear();
  p.fcircle(cx, cy, Math.round(r + 20 * q), 0);

  // 外周の光点：二重円の隙間を周回し、尾を引く
  const ro = r + 16 * q;
  const TAIL = [9, 6, 6, 5, 5, 4, 4, 3, 3];
  const head = t * 40;
  TAIL.forEach((c, k) => {
    const a = ((head - k * 1.4 - 90) * Math.PI) / 180;
    p.px(Math.round(cx + ro * Math.cos(a)), Math.round(cy + ro * Math.sin(a)), c);
  });

  // 中心核：円（正方形は回転体、月は専用層）
  const cr = coreRadius(q);
  p.circle(cx, cy, cr, 3);
  p.circle(cx, cy, cr - 3, 5, [1, 3]);

  // 選択ノードの波紋：菱形が外側へ広がり減光（回転演出中は省略）
  const sel = geo.nodes[s.selected];
  if (sel && s.turn === undefined) {
    const f = (t / 1.2) % 1;
    p.diamond(sel.x, sel.y, 31 + Math.round(f * 12), f < 0.5 ? 5 : 3, null, f > 0.66 ? [2, 2] : undefined);
  }
  return geo;
}

/** 静止層：目盛り・星形・ノード・名札・接続線。動作層の上へ重ねる（背景は透明）。 */
export function drawDial(p: Pix, s: DialState, reserve = SIDE_WIDTH) {
  const geo = geometryOf(p, s, reserve);
  const { cx, cy, r } = geo;
  const q = r / 158; // モック比
  p.clear();

  // 外周：ルーン環の枠と目盛り（ルーン本体は動作層）
  p.circle(cx, cy, Math.round(r + 19 * q), 3, [1, 2]);
  p.circle(cx, cy, Math.round(r + 13 * q), 3);
  p.circle(cx, cy, Math.round(r + 10 * q), 5);
  p.circle(cx, cy, Math.round(r - 10 * q), 5);
  const tick = Math.round(r - 13 * q);
  p.circle(cx, cy, tick, 3);
  for (let i = 0; i < 72; i++) {
    const t = ((i * 5 - 90) * Math.PI) / 180,
      l = i % 6 === 0 ? 6 : 2;
    p.line(cx + tick * Math.cos(t), cy + tick * Math.sin(t), cx + (tick - l) * Math.cos(t), cy + (tick - l) * Math.sin(t), i % 6 === 0 ? 5 : 3);
  }

  // 四角形と対角線（項目数 4）・五芒星（5）・六芒星（6）・多角形（その他）
  const N = geo.nodes;
  const path = (ids: number[]) => ids.reduce((a, b) => (p.line(N[a].x, N[a].y, N[b].x, N[b].y, 4), b));
  if (N.length === 4) {
    path([0, 1, 2, 3, 0]);
    path([0, 2]);
    path([1, 3]);
  }
  else if (N.length === 5) path([0, 2, 4, 1, 3, 0]);
  else if (N.length === 6) {
    path([0, 2, 4, 0]);
    path([1, 3, 5, 1]);
  }
  else N.forEach((n, i) => p.line(n.x, n.y, N[(i + 1) % N.length].x, N[(i + 1) % N.length].y, 4));

  // 内周（小ルーンは動作層）
  const ri = Math.round(r * 0.456);
  p.circle(cx, cy, ri, 5);
  p.circle(cx, cy, ri - 3, 3);
  p.circle(cx, cy, ri - 19, 3);
  // 中心の月（背面の専用層）の範囲は透過：星形の線を月へ重ねない
  p.hole(cx, cy, moonRing(r));
  // 星の谷間の紋章
  N.forEach((n, i) => {
    const t = ((n.angle + 180 / N.length) * Math.PI) / 180;
    p.icon(RUNES[(i * 3) % RUNES.length], Math.round(cx + r * 0.595 * Math.cos(t) - 3), Math.round(cy + r * 0.595 * Math.sin(t) - 4), 4);
  });

  // 選択線：見出し帯へ 3 本の平行線、中心核から破線
  const sel = N[s.selected];
  if (sel && s.turn === undefined) {
    if (s.anchor) for (let d = -2; d <= 2; d += 2) p.line(sel.x + d, sel.y - 4 + d, s.anchor.x + d, s.anchor.y + d, d === 0 ? 9 : 5);
    const a = Math.atan2(sel.y - cy, sel.x - cx);
    p.line(cx + 40 * Math.cos(a), cy + 40 * Math.sin(a), sel.x - 34 * Math.cos(a), sel.y - 34 * Math.sin(a), 5, [3, 2]);
  }

  // ノード
  s.items.forEach((item, i) => {
    const { x, y } = N[i];
    const on = i === s.selected,
      hov = s.hover === i,
      lock = !!item.locked;
    if (on) {
      p.diamond(x, y, 30, 9, 1);
      p.diamond(x, y, 25, 5, 5);
    } else {
      p.diamond(x, y, 21, hov ? 9 : lock ? 3 : 5, hov ? 2 : 0, lock ? [2, 2] : undefined);
      if (!lock) p.diamond(x, y, 17, 3);
    }
    p.icon(ICONS[item.icon], x - 8, y - 8, on ? 0 : lock ? 3 : hov ? 9 : 5, 2);
  });
  // 銘板：番号と名称を外周ルーン環の上、各ノードの延長線上へ配置（選択項目は見出し帯が兼務）
  const side = homeFrame(p.w, p.h, reserve).side + 6; // 情報欄へ食込まない右端
  s.items.forEach((item, i) => {
    if (i === s.selected) return;
    const { x, y } = plateCenter(geo, i);
    plate(p, x, y, String(i + 1), item.label, s.hover === i, !!item.locked, side);
  });
  return geo;
}
