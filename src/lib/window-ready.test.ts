import { describe, expect, it } from 'vitest';
import { holdReady, readyHolds } from './window-ready';

describe('holdReady', () => {
  it('全保留の解除まで待機（待機中の追加分も対象）', async () => {
    const first = holdReady();
    let done = false;
    const wait = readyHolds().then(() => (done = true));
    const second = holdReady();
    first();
    await new Promise((ok) => setTimeout(ok, 10));
    expect(done).toBe(false);
    second();
    await wait;
    expect(done).toBe(true);
  });
});
