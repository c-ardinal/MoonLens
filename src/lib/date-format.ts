/**
 * 日時の書式設定（`appearance.date_format`）。表示言語と独立：年月日の順序を利用者が選択。
 * 現在の設定値の保持：`date-format.svelte.ts`。
 */
export type DateFormat = 'ymd_slash' | 'ymd_dash' | 'mdy' | 'dmy';

export const DATE_FORMATS: readonly DateFormat[] = ['ymd_slash', 'ymd_dash', 'mdy', 'dmy'];

/** 未知の値は既定（年/月/日）。 */
export function toDateFormat(v: unknown): DateFormat {
  return DATE_FORMATS.includes(v as DateFormat) ? (v as DateFormat) : 'ymd_slash';
}

const pad = (n: number) => String(n).padStart(2, '0');

/** 日時の文字列（時刻は 24 時間制 HH:MM）。`created` は UNIX 秒。 */
export function formatDate(created: number, format: DateFormat): string {
  const d = new Date(created * 1000);
  const y = d.getFullYear();
  const m = pad(d.getMonth() + 1);
  const day = pad(d.getDate());
  const time = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  switch (format) {
    case 'ymd_dash':
      return `${y}-${m}-${day} ${time}`;
    case 'mdy':
      return `${m}/${day}/${y} ${time}`;
    case 'dmy':
      return `${day}/${m}/${y} ${time}`;
    default:
      return `${y}/${m}/${day} ${time}`;
  }
}
