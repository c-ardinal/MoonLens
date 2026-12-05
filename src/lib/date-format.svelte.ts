/** 日時の書式設定の現在値。`applyAppearance` が設定の読込・保存の都度に更新。 */
import { formatDate as format, type DateFormat } from './date-format';

export const dateFormat = $state<{ value: DateFormat }>({ value: 'ymd_slash' });

/** 設定中の書式での日時の文字列。`created` は UNIX 秒。 */
export const formatDate = (created: number): string => format(created, dateFormat.value);
