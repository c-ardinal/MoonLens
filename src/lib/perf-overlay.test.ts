import { describe, expect, it } from 'vitest';
import { perfBytes, perfPercent, perfRows } from './perf-overlay';

const base = {
  cpu_percent: 12.4,
  app_bytes: 420 * 1_048_576,
  model_bytes: 0,
  webview_bytes: 310 * 1_048_576,
  gpu_percent: null,
  vram_bytes: null
};

describe('perf overlay rows', () => {
  it('lists app, model and web view; GPU only when reported', () => {
    expect(perfRows(base).map((r) => r.kind)).toEqual(['app', 'model', 'webview']);
    const gpu = perfRows({ ...base, gpu_percent: 35, vram_bytes: 2 * 1_073_741_824 });
    expect(gpu.map((r) => r.kind)).toEqual(['app', 'model', 'webview', 'gpu']);
    expect(gpu[3]).toEqual({ kind: 'gpu', load: 35, bytes: 2 * 1_073_741_824 });
  });

  it('puts the CPU load on the app row only', () => {
    const rows = perfRows(base);
    expect(rows[0].load).toBe(12.4);
    expect(rows[1].load).toBeNull();
    expect(rows[2].load).toBeNull();
  });

  it('formats numbers', () => {
    expect(perfBytes(0)).toBe('0 MB');
    expect(perfBytes(420 * 1_048_576)).toBe('420 MB');
    expect(perfBytes(1.25 * 1_073_741_824)).toBe('1.3 GB');
    expect(perfPercent(12.4)).toBe('12%');
    expect(perfPercent(140)).toBe('100%');
    expect(perfPercent(-1)).toBe('0%');
  });
});
