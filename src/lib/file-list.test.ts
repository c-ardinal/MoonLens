import { describe, expect, it } from 'vitest';
import { IDLE, type FileSubtitleStatus } from './file-subtitle';
import { fileEntries, mediaEntryId, sheetEntryId, type FileEntry, type SheetFile } from './file-list';

const countLabel = (e: FileEntry) => (!e.count ? '' : e.count.kind === 'pages' ? `${e.count.done}/${e.count.total}` : `${e.count.n}`);
const entryLabel = (e: FileEntry) => [e.name, e.mark ?? '-', countLabel(e)].join(' ');

const sheet = (over: Partial<SheetFile>): SheetFile => ({
  path: '/d/a.png',
  name: 'a.png',
  first: 0,
  pages: 1,
  translated: 0,
  failed: 0,
  ...over
});
const ended = (file: number, name: string, phase: 'done' | 'failed' | 'cancelled' = 'done', refused = false) => ({
  name,
  file,
  phase,
  cues: refused ? 0 : 4,
  error: refused ? 'no audio' : null,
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
      finished: [ended(1, 'a.mp4'), ended(2, 'bad.mp4', 'failed', true)],
      queued: [{ file: 4, name: 'd.mp4' }]
    };
    const list = fileEntries([sheet({}), sheet({ path: '/d/b.pdf', name: 'b.pdf', first: 1, pages: 3 })], status);
    expect(list.map((e) => e.name)).toEqual(['a.png', 'b.pdf', 'a.mp4', 'bad.mp4', 'c.mp4', 'd.mp4']);
    expect(list.map((e) => e.id)).toContain(sheetEntryId('/d/b.pdf'));
    expect(list.map((e) => e.id)).toContain(mediaEntryId(3));
    // 全項目を通番で識別（開始不可・待機中を含む）
    const media = list.filter((e) => e.kind === 'media');
    expect(media.map((e) => e.id)).toEqual([1, 2, 3, 4].map(mediaEntryId));
    expect(media.map(entryLabel)[1]).toBe('bad.mp4 failed ');
    expect(media[1].note).toBe('no audio');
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
      'a.png running ',
      'b.png done ',
      'c.png failed ',
      'd.pdf failed 3/10'
    ]);
  });

  it('shows no mark for a paused file until every page is translated', () => {
    const list = fileEntries(
      [
        sheet({ held: true }),
        sheet({ path: '/d/b.pdf', name: 'b.pdf', pages: 4, translated: 2, held: true }),
        sheet({ path: '/d/c.png', name: 'c.png', translated: 1, held: true })
      ],
      IDLE
    );
    expect(list.map(entryLabel)).toEqual(['a.png - ', 'b.pdf - 2/4', 'c.png done ']);
  });

  it('shows why a media file could not open', () => {
    const status: FileSubtitleStatus = {
      ...IDLE,
      phase: 'done',
      name: 'a.mp4',
      file: 1,
      finished: [ended(1, 'a.mp4'), ended(2, 'bad.mp4', 'failed', true)]
    };
    expect(fileEntries([], status).map(entryLabel)).toEqual(['a.mp4 done 4', 'bad.mp4 failed ']);
  });

  it('shows no mark for a paused media file', () => {
    const status: FileSubtitleStatus = { ...IDLE, phase: 'cancelled', name: 'a.mp4', file: 1, finished: [ended(1, 'a.mp4', 'cancelled')] };
    expect(fileEntries([], status).map(entryLabel)).toEqual(['a.mp4 - 4']);
  });

  it('shows media states with their subtitle counts', () => {
    const status: FileSubtitleStatus = {
      ...IDLE,
      phase: 'running',
      name: 'b.mp4',
      file: 2,
      cues: 1,
      finished: [ended(1, 'a.mp4')],
      queued: [{ file: 3, name: 'c.mp4' }]
    };
    expect(fileEntries([], status).map(entryLabel)).toEqual([
      'a.mp4 done 4',
      'b.mp4 running 1',
      'c.mp4 queued '
    ]);
  });
});
