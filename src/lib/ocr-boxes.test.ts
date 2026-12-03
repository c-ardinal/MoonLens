import { describe, expect, it } from 'vitest';
import type { LensBlock } from '$lib/ipc';
import type { Settings } from '$lib/ipc';
import { confidenceLabel, ocrBoxesOn, ocrFrames } from './ocr-boxes';

const block = (source: string, bbox: LensBlock['bbox'], ocr?: LensBlock['ocr'], extra: Partial<LensBlock> = {}): LensBlock => ({
  bbox,
  line_height: 20,
  source,
  translation: null,
  colors: null,
  ocr,
  ...extra
});

describe('ocrFrames', () => {
  it('段落枠は読取順の番号、行枠は信頼度を CSS px で返却', () => {
    const blocks = [
      block('Title', [0, 0, 200, 40], [{ bbox: [0, 0, 200, 40], confidence: 0.97 }]),
      block('Body', [0, 100, 400, 40], [
        { bbox: [0, 100, 180, 40], confidence: 0.9 },
        { bbox: [190, 100, 210, 40], confidence: 0.6 }
      ])
    ];
    const f = ocrFrames(blocks, new Set(), 2);
    expect(f.paragraphs.map((p) => p.n)).toEqual([1, 2]);
    expect(f.paragraphs[1].rect).toEqual({ left: 0, top: 50, width: 200, height: 20 });
    expect(f.readings.map((r) => r.doubtful)).toEqual([false, false, true]);
    expect(f.readings[2].rect).toEqual({ left: 95, top: 50, width: 105, height: 20 });
  });

  it('再読待ち・位置不明の段落は除外、同一言語の段落と番号は維持', () => {
    const blocks = [
      block('a', [0, 0, 10, 10]),
      block('b', [0, 20, 10, 10]),
      block('c', [0, 0, 0, 0]),
      block('d', [0, 40, 10, 10], undefined, { same_language: true })
    ];
    const f = ocrFrames(blocks, new Set([1]), 1);
    expect(f.paragraphs.map((p) => p.n)).toEqual([1, 4]);
    expect(f.readings).toEqual([]);
  });
});

describe('confidenceLabel', () => {
  it('境界値を切上げ表示しない', () => {
    expect(confidenceLabel(0.849)).toBe('0.84');
    expect(confidenceLabel(1)).toBe('1.00');
    expect(confidenceLabel(0.5)).toBe('0.50');
    expect(confidenceLabel(0.57)).toBe('0.57');
  });
});

describe('ocrBoxesOn', () => {
  it('開発者機能の一括 OFF 中は検出枠 ON でも非表示', () => {
    const at = (enabled: boolean, ocr_boxes: boolean) => ocrBoxesOn({ developer: { enabled, ocr_boxes } } as unknown as Settings);
    expect(at(true, true)).toBe(true);
    expect(at(false, true)).toBe(false);
    expect(at(true, false)).toBe(false);
    expect(ocrBoxesOn(null)).toBe(false);
  });
});
