import { describe, expect, it } from 'vitest';
import { slantPolygon } from './slant';
import { ROTORS, SELECTED_ANGLE, SIDE_WIDTH, dialGeometry, hitTest, homeFrame, moonPart, moonRadius, plateCenter, rotorSize } from './dial';
import { homeDot, homeRegions, titleOffsets } from './home';
import { inkBounds, slabCenterOrigin } from './pix';

const points = (poly: string) =>
  poly
    .replace(/^polygon\(|\)$/g, '')
    .split(', ')
    .map((p) => p.split(' ').map((v) => Number(v.replace('px', ''))));

describe('slantPolygon', () => {
  it('上の行ほど右へずれる階段状の平行四辺形', () => {
    const pts = points(slantPolygon(100, 20, 0.3));
    const xs = pts.map(([x]) => x);
    // 頂点は全てドット格子（2px）上
    expect(pts.every(([x, y]) => x % 2 === 0 && y % 2 === 0)).toBe(true);
    // 最上段の左端 > 最下段の左端（右上がりの傾斜）
    const topLeft = Math.min(...pts.filter(([, y]) => y === 0).map(([x]) => x));
    const bottomLeft = Math.min(...pts.filter(([, y]) => y === 20).map(([x]) => x));
    expect(topLeft).toBeGreaterThan(bottomLeft);
    expect(bottomLeft).toBe(0);
    expect(Math.max(...xs)).toBeLessThanOrEqual(100);
  });

  it('傾斜 0 は矩形', () => {
    expect(points(slantPolygon(40, 10, 0))).toEqual([
      [40, 0],
      [40, 10],
      [0, 10],
      [0, 0]
    ]);
  });
});

describe('dialGeometry', () => {
  it('選択項目は常に右上へ回転', () => {
    for (const sel of [0, 2, 4]) {
      const g = dialGeometry(640, 368, 5, sel);
      expect(g.nodes[sel].angle).toBe(SELECTED_ANGLE);
      expect(g.nodes[sel].x).toBeGreaterThan(g.cx);
      expect(g.nodes[sel].y).toBeLessThan(g.cy);
    }
  });

  it('魔法陣は外周まで表示領域内、情報欄は常に魔法陣の右隣', () => {
    // 既定・横長・縦長・最小
    for (const [w, h] of [[640, 368], [1100, 368], [640, 1080], [560, 318], [960, 456]]) {
      const f = homeFrame(w, h);
      const g = dialGeometry(w, h, 4, 0);
      const outer = g.r + (20 * g.r) / 158;
      expect(g.cx + outer).toBeLessThanOrEqual(f.side);
      expect(g.cx - outer).toBeGreaterThanOrEqual(0);
      expect(g.cy + outer).toBeLessThanOrEqual(h);
      expect(g.cy - outer).toBeGreaterThanOrEqual(0);
      expect(f.side + SIDE_WIDTH).toBeLessThanOrEqual(w);
    }
  });

  it('構図の比率は縦横比によらず一定（余剰は余白）', () => {
    const base = homeFrame(640, 368);
    for (const [w, h] of [[1100, 368], [640, 1080], [900, 500]]) {
      const f = homeFrame(w, h);
      expect(f.r).toBe(base.r);
      // 魔法陣の中心から情報欄までの距離も一定
      expect(f.side - f.cx).toBe(base.side - base.cx);
      // 1 組で中央配置
      expect(Math.abs(f.cx - (base.cx / 640) * 640 - (w - 640) / 2)).toBeLessThanOrEqual(1);
    }
  });
});

describe('銘板', () => {
  it('外周ルーン環上、ノードの延長線上', () => {
    const g = dialGeometry(640, 368, 4, 0);
    for (let i = 0; i < 4; i++) {
      const c = plateCenter(g, i);
      expect(Math.abs(Math.hypot(c.x - g.cx, c.y - g.cy) - g.r)).toBeLessThanOrEqual(1);
      const n = g.nodes[i];
      const cross = (n.x - g.cx) * (c.y - g.cy) - (n.y - g.cy) * (c.x - g.cx);
      expect(Math.abs(cross) / (g.r * g.r)).toBeLessThan(0.02);
    }
  });
});

describe('hitTest', () => {
  const g = dialGeometry(640, 368, 5, 1);
  it('ノード中心は該当項目', () => {
    g.nodes.forEach((n, i) => expect(hitTest(g, n.x + 3, n.y - 3)).toBe(i));
  });
  it('中心・余白は該当なし（中心の決定は廃止、項目クリックで即起動）', () => {
    expect(hitTest(g, g.cx, g.cy)).toBeNull();
    expect(hitTest(g, 2, 2)).toBeNull();
  });
});

describe('homeDot', () => {
  it('既定寸法は 2 倍表示（構図 640×368）', () => {
    expect(homeDot(1280, 736, 1)).toBe(2);
    expect(homeDot(1280, 736, 2)).toBe(2);
  });
  it('既定の構図が収まる最大の倍率（小数可、比率維持）', () => {
    // 1106×633（高さ 700px 未満）：高さ基準 633 / 368
    expect(homeDot(1106, 633, 1)).toBeCloseTo(633 / 368);
    // 横長 2212×633：高さ基準
    expect(homeDot(2212, 633, 1)).toBeCloseTo(633 / 368);
    // 縦長 1106×1811：幅基準
    expect(homeDot(1106, 1811, 1)).toBeCloseTo(1106 / 640);
    // 2354×1475：幅基準
    expect(homeDot(2354, 1475, 1)).toBeCloseTo(2354 / 640);
    // 拡大率 150%：CSS 寸法は端末画素の倍率で換算
    expect(homeDot(1280, 608, 1.5)).toBeCloseTo(608 / 368);
  });
  it('下限は 1 端末画素', () => {
    expect(homeDot(400, 300, 1)).toBe(1);
    expect(homeDot(300, 200, 2)).toBe(0.5);
  });
});

describe('回転体', () => {
  it('寸法は奇数（中心画素＝回転中心）、外周ほど大きい', () => {
    for (const r of [120, 158, 171]) {
      const sizes = ROTORS.map((o) => rotorSize(o.id, r));
      expect(sizes.every((n) => n % 2 === 1)).toBe(true);
      expect(sizes[0]).toBeGreaterThan(sizes[1]);
      expect(sizes[1]).toBeGreaterThan(sizes[2]);
    }
  });
});

describe('中心の月', () => {
  it('左側が明部の三日月、右上は影、円外は対象外', () => {
    const r = moonRadius(158);
    expect(moonPart(-r + 1, 0, r)).toBe('lit');
    expect(moonPart(0, r - 1, r)).toBe('lit');
    expect(moonPart(Math.round(r / 2), -Math.round(r / 2), r)).toBe('shade');
    expect(moonPart(0, 0, r)).toBe('shade');
    expect(moonPart(r + 2, 0, r)).toBeNull();
  });
  it('枠環を含め、回転体（正方形）の頂点より内側へ収まる', () => {
    for (const r of [120, 158, 171]) {
      const corner = (rotorSize('core-b', r) - 1) / 2 - 12;
      expect(moonRadius(r) + 3).toBeLessThan(corner);
    }
  });
});

describe('帯内の字面配置', () => {
  /** 幅 w・高さ h の画素列（指定範囲のみ不透明）。 */
  const bitmap = (w: number, h: number, x0: number, y0: number, x1: number, y1: number) => {
    const d = new Uint8ClampedArray(w * h * 4);
    for (let j = y0; j <= y1; j++) for (let i = x0; i <= x1; i++) d[(j * w + i) * 4 + 3] = 255;
    return d;
  };
  it('打点範囲：斜体は上の行ほど右へ拡大、打点なしは null', () => {
    expect(inkBounds(bitmap(10, 10, 2, 3, 5, 6), 10, 10)).toEqual({ x0: 2, y0: 3, x1: 5, y1: 6 });
    // k=0.5：行 3 は +3、行 6 は +1
    expect(inkBounds(bitmap(10, 10, 2, 3, 5, 6), 10, 10, 0.5)).toEqual({ x0: 3, y0: 3, x1: 8, y1: 6 });
    expect(inkBounds(new Uint8ClampedArray(400), 10, 10)).toBeNull();
  });
  it('字面の上下・左右の余白は均等（差は 1 ドット以内）', () => {
    const ink = { x0: 3, y0: 5, x1: 40, y1: 20 };
    const slab = { x: 0, y: 0, w: 60, h: 32, k: 0 };
    const o = slabCenterOrigin(ink, slab);
    const top = o.y + ink.y0 - slab.y,
      bottom = slab.y + slab.h - 1 - (o.y + ink.y1);
    const left = o.x + ink.x0 - slab.x,
      right = slab.x + slab.w - 1 - (o.x + ink.x1);
    expect(Math.abs(top - bottom)).toBeLessThanOrEqual(1);
    expect(Math.abs(left - right)).toBeLessThanOrEqual(1);
  });
});

describe('titleOffsets', () => {
  it('切替前の機能名は回転方向へ退場、切替後は反対側から同時に入場', () => {
    const start = titleOffsets(0, 1, 0);
    expect(start.leave).toBe(0);
    expect(start.enter).toBeGreaterThanOrEqual(62);
    const mid = titleOffsets(0.5, 1, 0);
    expect(mid.leave).toBeLessThan(0);
    expect(mid.enter).toBeGreaterThan(0);
    // 両者の間隔は一定：重複なしで連続移動
    expect(mid.enter - mid.leave!).toBe(start.enter - start.leave!);
    expect(titleOffsets(1, 1, 0)).toEqual({ enter: 0, leave: -62 });
  });
  it('逆回転は上下反転', () => {
    expect(titleOffsets(0.5, -1, 0)).toEqual({ enter: -titleOffsets(0.5, 1, 0).enter, leave: -titleOffsets(0.5, 1, 0).leave! });
  });
  it('演出途中の再切替：退場側は途中位置から開始', () => {
    expect(titleOffsets(0, 1, 20).leave).toBe(20);
    expect(titleOffsets(1, 1, 20).leave).toBe(-62);
  });
  it('退場側なし（同一項目への復帰）は入場側のみ', () => {
    expect(titleOffsets(1, 1)).toEqual({ enter: 0, leave: null });
  });
});

describe('homeRegions', () => {
  it('見出し帯の操作領域は魔法陣の項目・番号表示と非重複', () => {
    for (const [w, h] of [
      [560, 318],
      [640, 368],
      [960, 540]
    ]) {
      const b = homeRegions(w, h).title;
      expect(b.x + b.w).toBeLessThanOrEqual(w - 44);
      for (let s = 0; s < 4; s++)
        for (const n of dialGeometry(w, h, 4, s).nodes) {
          const inside = n.x >= b.x - 16 && n.x < b.x + b.w + 16 && n.y >= b.y - 16 && n.y < b.y + b.h + 16;
          expect(inside).toBe(false);
        }
    }
  });
});
