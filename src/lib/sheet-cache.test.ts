import { describe, expect, it, vi } from 'vitest';
import { SheetCache } from './sheet-cache';

const bytes = (n: number) => new Uint8Array(n);
const flush = () => new Promise((ok) => setTimeout(ok, 0));

describe('SheetCache', () => {
  it('reuses a finished or in-flight result for the same key', async () => {
    const cache = new SheetCache<Uint8Array>(100, (v) => v.byteLength);
    const load = vi.fn(async () => bytes(10));
    const a = cache.get('1', load);
    const b = cache.get('1', load);
    expect(await a).toBe(await b);
    await cache.get('1', load);
    expect(load).toHaveBeenCalledTimes(1);
  });

  it('drops a failed result so the next request loads again', async () => {
    const cache = new SheetCache<Uint8Array>(100, (v) => v.byteLength);
    await expect(cache.get('1', () => Promise.reject(new Error('x')))).rejects.toThrow('x');
    await flush();
    expect(cache.has('1')).toBe(false);
    expect(await cache.get('1', async () => bytes(1))).toHaveLength(1);
  });

  it('evicts the least recently used results over the limit, keeping the newest', async () => {
    const cache = new SheetCache<Uint8Array>(25, (v) => v.byteLength);
    await cache.get('1', async () => bytes(10));
    await cache.get('2', async () => bytes(10));
    await cache.get('1', async () => bytes(10)); // 1 is now the most recent
    await cache.get('3', async () => bytes(10));
    await flush();
    expect(cache.has('2')).toBe(false);
    expect(cache.has('1')).toBe(true);
    expect(cache.has('3')).toBe(true);
    await cache.get('4', async () => bytes(100));
    await flush();
    expect([...['1', '3', '4']].map((k) => cache.has(k))).toEqual([false, false, true]);
  });

  it('registers an alias for a finished result and clears everything', async () => {
    const cache = new SheetCache<Uint8Array>(100, (v) => v.byteLength);
    const v = await cache.get('auto', async () => bytes(5));
    cache.alias('90', v);
    const load = vi.fn(async () => bytes(5));
    expect(await cache.get('90', load)).toBe(v);
    expect(load).not.toHaveBeenCalled();
    cache.clear();
    expect(cache.size).toBe(0);
  });

  it('drops the matching keys, including one still being made', async () => {
    const cache = new SheetCache<string>(100, (v) => v.length);
    await cache.get('0|/a.png', async () => 'aaaa');
    await cache.get('0|/b.png', async () => 'bbbb');
    let finish!: (v: string) => void;
    const pending = cache.get('90|/a.png', () => new Promise<string>((ok) => (finish = ok)));
    cache.drop((key) => key.endsWith('|/a.png'));
    finish('cc');
    await pending;
    expect(cache.has('0|/a.png')).toBe(false);
    expect(cache.has('90|/a.png')).toBe(false);
    expect(cache.has('0|/b.png')).toBe(true);
    expect(cache.size).toBe(1);
  });
});
