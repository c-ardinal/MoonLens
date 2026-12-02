import { describe, expect, it } from 'vitest';
import { BatchReset, SheetBatch } from './sheet-batch.svelte';

/** 翻訳の模擬：呼出し順を記録、`hold` の項目は解除まで保留。 */
function fake(total: number, failing: number[] = [], skip?: (index: number) => boolean) {
  const calls: string[] = [];
  const turns = new Map<number, number>();
  const done = new Set<string>();
  const held = new Map<number, () => void>();
  const hold = new Set<number>();
  const batch = new SheetBatch<string>({
    translate: async (index, target, run) => {
      calls.push(`${index}:${target}:${run}`);
      if (hold.has(index)) await new Promise<void>((ok) => held.set(index, ok));
      if (failing.includes(index)) throw new Error(`fail ${index}`);
      done.add(`${target}|${index}`);
      return `${index}-${target}`;
    },
    done: (index, target) => done.has(`${target}|${index}`),
    variant: (index) => turns.get(index) ?? 0,
    held: skip
  });
  batch.reset(total);
  return { batch, calls, done, hold, held, turns };
}
const settle = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve();
};

describe('SheetBatch', () => {
  it('translates the asked item first, then every other item in order', async () => {
    const { batch, calls } = fake(4);
    expect(await batch.request(2, 'ja', 7)).toBe('2-ja');
    await settle();
    expect(calls).toEqual(['2:ja:7', '0:ja:0', '1:ja:0', '3:ja:0']);
    expect(batch.finished).toBe(4);
    expect(batch.running).toBe(false);
  });

  it('puts a newly shown item ahead of the remaining ones', async () => {
    const { batch, calls, hold, held } = fake(5);
    hold.add(0);
    void batch.request(0, 'ja', 1);
    await settle();
    const third = batch.request(3, 'ja', 2);
    held.get(0)!();
    expect(await third).toBe('3-ja');
    await settle();
    expect(calls).toEqual(['0:ja:1', '3:ja:2', '1:ja:0', '2:ja:0', '4:ja:0']);
  });

  it('shares the running translation with a request for the same item', async () => {
    const { batch, calls, hold, held } = fake(2);
    hold.add(0);
    const first = batch.request(0, 'ja', 1);
    await settle();
    const again = batch.request(0, 'ja', 2);
    held.get(0)!();
    expect(await first).toBe('0-ja');
    expect(await again).toBe('0-ja');
    await settle();
    expect(calls.filter((c) => c.startsWith('0:'))).toHaveLength(1);
  });

  it('stops after the running item but still serves shown items, and resumes', async () => {
    const { batch, calls, hold, held } = fake(4);
    hold.add(0);
    void batch.request(0, 'ja', 1);
    await settle();
    batch.stop();
    held.get(0)!();
    await settle();
    expect(calls).toEqual(['0:ja:1']);
    await batch.request(2, 'ja', 3);
    await settle();
    expect(calls).toEqual(['0:ja:1', '2:ja:3']);
    expect(batch.finished).toBe(2);
    batch.resume();
    await settle();
    expect(calls).toEqual(['0:ja:1', '2:ja:3', '1:ja:0', '3:ja:0']);
  });

  it('skips failed items in the run, counts them, and retries on resume', async () => {
    const { batch, calls } = fake(3, [1]);
    await batch.request(0, 'ja', 1);
    await settle();
    expect(calls).toEqual(['0:ja:1', '1:ja:0', '2:ja:0']);
    expect(batch.failed).toBe(1);
    expect(batch.finished).toBe(2);
    batch.resume();
    await settle();
    expect(calls.at(-1)).toBe('1:ja:0');
  });

  it('starts over in a new target language', async () => {
    const { batch, calls } = fake(2);
    await batch.request(0, 'ja', 1);
    await settle();
    await batch.request(1, 'en', 2);
    await settle();
    expect(calls).toEqual(['0:ja:1', '1:ja:0', '1:en:2', '0:en:0']);
    expect(batch.target).toBe('en');
  });

  it('drops pending work and rejects waiters when the list is replaced', async () => {
    const { batch, calls, hold, held } = fake(3);
    hold.add(0);
    const first = batch.request(0, 'ja', 1);
    await settle();
    batch.reset(1);
    await expect(first).rejects.toBeInstanceOf(BatchReset);
    held.get(0)!();
    await settle();
    expect(calls).toEqual(['0:ja:1']);
    expect(batch.total).toBe(1);
  });

  it('does not share a running translation of another rotation', async () => {
    const { batch, calls, hold, held, turns } = fake(1);
    hold.add(0);
    void batch.request(0, 'ja', 1);
    await settle();
    turns.set(0, 90);
    hold.delete(0);
    const rotated = batch.request(0, 'ja', 2);
    held.get(0)!();
    expect(await rotated).toBe('0-ja');
    expect(calls).toEqual(['0:ja:1', '0:ja:2']);
  });

  it('follows a target shown from cache, for progress, export and background work', async () => {
    const { batch, calls, done } = fake(2);
    await batch.request(0, 'en', 1);
    await settle();
    done.add('ja|0');
    batch.use('ja');
    expect(batch.target).toBe('ja');
    await settle();
    expect(calls.at(-1)).toBe('1:ja:0');
    expect(batch.finished).toBe(2);
  });

  it('counts an incomplete result as failed instead of retrying it forever', async () => {
    const calls: string[] = [];
    const batch = new SheetBatch<string>({
      translate: async (index) => {
        calls.push(String(index));
        return 'partial';
      },
      done: () => false
    });
    batch.reset(2);
    expect(await batch.request(0, 'ja', 1)).toBe('partial');
    await settle();
    expect(calls).toEqual(['0', '1']);
    expect(batch.failed).toBe(2);
    expect(batch.running).toBe(false);
  });

  it('does not let a failure in the previous language skip the item in the new one', async () => {
    const { batch, calls, hold, held } = fake(3, [1]);
    hold.add(1);
    await batch.request(0, 'ja', 1);
    await settle();
    expect(calls.at(-1)).toBe('1:ja:0');
    batch.use('en');
    hold.delete(1);
    held.get(1)!();
    await settle();
    expect(calls.filter((c) => c.endsWith(':en:0')).sort()).toEqual(['0:en:0', '1:en:0', '2:en:0']);
  });

  it('drains every item left after a stop before an export', async () => {
    const { batch, calls, hold, held } = fake(4);
    hold.add(1);
    await batch.request(0, 'ja', 1);
    await settle();
    batch.stop();
    held.get(1)!();
    await settle();
    expect(batch.running).toBe(false);
    expect(batch.finished).toBe(2);
    expect(await batch.drain()).toBe(true);
    expect(calls).toEqual(['0:ja:1', '1:ja:0', '2:ja:0', '3:ja:0']);
    expect(batch.finished).toBe(4);
  });

  it('retries failed items once when draining and reports the ones still failing', async () => {
    const { batch, calls } = fake(3, [1]);
    await batch.request(0, 'ja', 1);
    await settle();
    expect(batch.failed).toBe(1);
    expect(await batch.drain()).toBe(true);
    expect(calls.filter((c) => c === '1:ja:0')).toHaveLength(2);
    expect(batch.failed).toBe(1);
  });

  it('ends a drain as incomplete on a stop or a new list', async () => {
    const { batch, hold, held } = fake(3);
    hold.add(1);
    await batch.request(0, 'ja', 1);
    await settle();
    const stopped = batch.drain();
    batch.stop();
    held.get(1)!();
    expect(await stopped).toBe(false);
    hold.add(2);
    const replaced = batch.drain();
    await settle();
    batch.reset(5);
    expect(await replaced).toBe(false);
  });

  it('resolves a drain at once when every item is done', async () => {
    const { batch } = fake(2);
    await batch.request(0, 'ja', 1);
    await settle();
    expect(batch.finished).toBe(2);
    expect(await batch.drain()).toBe(true);
  });

  it('does not complete a drain before the first request sets the language', async () => {
    const { batch, calls } = fake(3);
    expect(batch.target).toBeNull();
    expect(await batch.drain()).toBe(false);
    expect(calls).toEqual([]);
  });

  it('keeps finished items and goes on with the added ones', async () => {
    const { batch, calls } = fake(2);
    await batch.request(0, 'ja', 1);
    await settle();
    expect(batch.finished).toBe(2);
    batch.extend(4);
    expect(batch.total).toBe(4);
    await settle();
    expect(calls).toEqual(['0:ja:1', '1:ja:0', '2:ja:0', '3:ja:0']);
    expect(batch.finished).toBe(4);
  });

  it('does not start added items after a stop', async () => {
    const { batch, calls } = fake(1);
    await batch.request(0, 'ja', 1);
    await settle();
    batch.stop();
    batch.extend(3);
    await settle();
    expect(calls).toEqual(['0:ja:1']);
    expect(batch.finished).toBe(1);
  });

  it('tells which items failed', async () => {
    const { batch } = fake(3, [1]);
    await batch.request(0, 'ja', 1);
    await settle();
    expect([0, 1, 2].map((i) => batch.failedAt(i))).toEqual([false, true, false]);
  });

  it('skips held items but serves them when shown, and takes them up once released', async () => {
    const skip = new Set([1, 2]);
    const { batch, calls } = fake(4, [], (i) => skip.has(i));
    await batch.request(0, 'ja', 1);
    await settle();
    expect(calls).toEqual(['0:ja:1', '3:ja:0']);
    await batch.request(2, 'ja', 2);
    await settle();
    expect(calls).toEqual(['0:ja:1', '3:ja:0', '2:ja:2']);
    skip.clear();
    batch.retry(1, 2);
    await settle();
    expect(calls.at(-1)).toBe('1:ja:0');
    expect(batch.finished).toBe(4);
  });

  it('retries the failures of one range only', async () => {
    const failing = [0, 2];
    const { batch, calls } = fake(3, failing);
    await batch.request(1, 'ja', 1);
    await settle();
    expect(batch.failed).toBe(2);
    failing.length = 0;
    batch.retry(0, 1);
    await settle();
    expect(calls.at(-1)).toBe('0:ja:0');
    expect(batch.failedAt(0)).toBe(false);
    expect(batch.failedAt(2)).toBe(true);
    expect(batch.failed).toBe(1);
  });

  it('drops a removed range and keeps the later items under their new numbers', async () => {
    const names = ['a', 'b', 'c', 'd'];
    const seen: string[] = [];
    const done = new Set<string>();
    const gates = new Map<string, () => void>();
    const batch = new SheetBatch<string>({
      translate: async (index) => {
        const name = names[index];
        seen.push(name);
        if (name === 'b') await new Promise<void>((ok) => gates.set(name, ok));
        done.add(name);
        return name;
      },
      done: (index) => done.has(names[index])
    });
    batch.reset(4);
    await batch.request(0, 'ja', 1);
    await settle();
    expect(seen).toEqual(['a', 'b']);
    // b（処理中）・c を除外
    const shown = batch.request(2, 'ja', 2);
    names.splice(1, 2);
    batch.remove(1, 3, 2);
    await expect(shown).rejects.toBeInstanceOf(BatchReset);
    gates.get('b')!();
    await settle();
    expect(seen).toEqual(['a', 'b', 'd']);
    expect(batch.total).toBe(2);
    expect(batch.finished).toBe(2);
    expect(batch.failed).toBe(0);
  });
});
