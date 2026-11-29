import { describe, expect, it } from 'vitest';
import { formatDate, toDateFormat } from './date-format';

// 2026-11-29 08:05 (local time)
const at = new Date(2026, 10, 29, 8, 5).getTime() / 1000;

describe('formatDate', () => {
  it('orders the date parts by the chosen format', () => {
    expect(formatDate(at, 'ymd_slash')).toBe('2026/11/29 08:05');
    expect(formatDate(at, 'ymd_dash')).toBe('2026-11-29 08:05');
    expect(formatDate(at, 'mdy')).toBe('11/29/2026 08:05');
    expect(formatDate(at, 'dmy')).toBe('29/11/2026 08:05');
  });

  it('falls back to year/month/day for unknown values', () => {
    expect(toDateFormat('bogus')).toBe('ymd_slash');
    expect(toDateFormat(undefined)).toBe('ymd_slash');
    expect(toDateFormat('dmy')).toBe('dmy');
  });
});
