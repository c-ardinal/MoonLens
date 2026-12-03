import { describe, expect, it } from 'vitest';
import { deviceText, releasable, stateText } from './loaded-models';
import type { LoadedModel } from './ipc';

describe('deviceText', () => {
  it('全層 GPU：層数のみ、一部 GPU：＋CPU', () => {
    expect(deviceText({ gpu: 'Vulkan0: RTX', layers: [33, 33], runtime: null }).key).toBe('loaded-models:device_gpu_layers');
    const partial = deviceText({ gpu: 'Vulkan0: RTX', layers: [20, 33], runtime: null });
    expect(partial.key).toBe('loaded-models:device_gpu_partial');
    expect(partial.values).toEqual({ gpu: 'Vulkan0: RTX', n: 20, m: 33 });
  });
  it('層数なしの GPU、CPU（実行環境の有無）', () => {
    expect(deviceText({ gpu: 'DirectML', layers: null, runtime: null }).key).toBe('loaded-models:device_gpu');
    expect(deviceText({ gpu: null, layers: null, runtime: 'rten' })).toEqual({
      key: 'loaded-models:device_cpu_runtime',
      values: { runtime: 'rten' }
    });
    expect(deviceText({ gpu: null, layers: null, runtime: null }).key).toBe('loaded-models:device_cpu');
  });
});

describe('stateText', () => {
  it('未使用：経過分は切捨て、解放までの分は切上げ', () => {
    const s = stateText({ kind: 'idle', idle_secs: 179, release_in_secs: 421 });
    expect(s.main.values).toEqual({ n: 2 });
    expect(s.sub?.values).toEqual({ n: 8 });
  });
  it('自動解放なし：補足なし', () => {
    expect(stateText({ kind: 'idle', idle_secs: 60, release_in_secs: null }).sub).toBeNull();
  });
  it('処理中・待機中・解放予約', () => {
    expect(stateText({ kind: 'busy' }).main.key).toBe('loaded-models:state_busy');
    expect(stateText({ kind: 'waiting' }).main.key).toBe('loaded-models:state_waiting');
    expect(stateText({ kind: 'releasing' }).main.key).toBe('loaded-models:state_releasing');
  });
});

it('一括解放の対象：解放予約を除外', () => {
  const m = (id: number, kind: 'busy' | 'releasing'): LoadedModel => ({
    id,
    role: 'translation',
    name: 'x',
    device: { gpu: null, layers: null, runtime: null },
    ram_bytes: 0,
    vram: null,
    state: { kind }
  });
  expect(releasable([m(1, 'busy'), m(2, 'releasing')]).map((x) => x.id)).toEqual([1]);
});
