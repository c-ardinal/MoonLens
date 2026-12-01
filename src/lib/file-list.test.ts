import { describe, expect, it } from 'vitest';
import { IDLE, type FileSubtitleStatus } from './file-subtitle';
import { fileEntries, mediaEntryId, sheetEntryId, type FileEntry, type SheetFile } from './file-list';

const entryLabel = (e: FileEntry) => `${e.name}・${e.state}`;

const sheet = (over: Partial<SheetFile>): SheetFile => ({
  path: '/d/a.png',
  name: 'a.png',
  first: 0,
  pages: 1,
  translated: 0,
  failed: 0,
  ...over
});
const ended = (file: number | null, name: string, phase: 'done' | 'failed' | 'cancelled' = 'done') => ({
  name,
  file,
  phase,
  cues: file == null ? 0 : 4,
  error: file == null ? 'no audio' : null,
  duration_ms: null,
  done_ms: 0
});

describe('fileEntries', () => {
  it('lists images and PDFs first, then media in processing order', () => {
    const status: FileSubtitleStatus = {
      ...IDLE,
      phase: 'running',
      name: 'c.mp4',
      file: 3,
      cues: 2,
      finished: [ended(1, 'a.mp4'), ended(null, 'bad.mp4', 'failed')],
      queued: ['d.mp4']
    };
    const list = fileEntries([sheet({}), sheet({ path: '/d/b.pdf', name: 'b.pdf', first: 1, pages: 3 })], status);
    expect(list.map((e) => e.name)).toEqual(['a.png', 'b.pdf', 'a.mp4', 'bad.mp4', 'c.mp4', 'd.mp4']);
    expect(list.map((e) => e.id)).toContain(sheetEntryId('/d/b.pdf'));
    expect(list.map((e) => e.id)).toContain(mediaEntryId(3));
    const media = list.filter((e) => e.kind === 'media');
    expect(media.map((e) => e.kind === 'media' && e.selectable)).toEqual([true, false, true, false]);
  });

  it('does not repeat the ended job file', () => {
    const status: FileSubtitleStatus = {
      ...IDLE,
      phase: 'done',
      name: 'a.mp4',
      file: 1,
      finished: [ended(1, 'a.mp4')]
    };
    expect(fileEntries([], status).map((e) => e.id)).toEqual([mediaEntryId(1)]);
  });

  it('shows the translation state of each file', () => {
    const list = fileEntries(
      [
        sheet({}),
        sheet({ path: '/d/b.png', name: 'b.png', translated: 1 }),
        sheet({ path: '/d/c.png', name: 'c.png', failed: 1 }),
        sheet({
          path: '/d/d.pdf',
          name: 'd.pdf',
          pages: 10,
          translated: 3,
          failed: 1
        })
      ],
      IDLE
    );
    expect(list.map(entryLabel)).toEqual([
      'a.png・未翻訳',
      'b.png・翻訳済',
      'c.png・失敗',
      'd.pdf・翻訳 3／10・失敗 1'
    ]);
  });

  it('shows why a media file could not open', () => {
    const status: FileSubtitleStatus = {
      ...IDLE,
      phase: 'done',
      name: 'a.mp4',
      file: 1,
      finished: [ended(1, 'a.mp4'), ended(null, 'bad.mp4', 'failed')]
    };
    expect(fileEntries([], status).map(entryLabel)).toEqual(['a.mp4・完了・字幕 4 件', 'bad.mp4・no audio']);
  });

  it('shows media states with their subtitle counts', () => {
    const status: FileSubtitleStatus = {
      ...IDLE,
      phase: 'running',
      name: 'b.mp4',
      file: 2,
      cues: 1,
      finished: [ended(1, 'a.mp4')],
      queued: ['c.mp4']
    };
    expect(fileEntries([], status).map(entryLabel)).toEqual([
      'a.mp4・完了・字幕 4 件',
      'b.mp4・生成中・字幕 1 件',
      'c.mp4・待機中'
    ]);
  });
});
