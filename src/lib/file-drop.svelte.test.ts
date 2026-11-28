import { beforeEach, describe, expect, it, vi } from 'vitest';
import { applyDrop, fileDrop, takeDropped } from './file-drop.svelte';

beforeEach(() => {
  fileDrop.dragging = false;
  fileDrop.pending = null;
});

describe('applyDrop', () => {
  it('shows the drag while files are over the window', () => {
    const open = vi.fn();
    applyDrop({ type: 'enter', paths: ['a.mp4'] }, open);
    expect(fileDrop.dragging).toBe(true);
    applyDrop({ type: 'leave' }, open);
    expect(fileDrop.dragging).toBe(false);
    expect(open).not.toHaveBeenCalled();
  });

  it('hands dropped files to the file page, all of them, in order', () => {
    const open = vi.fn();
    applyDrop({ type: 'over' }, open);
    applyDrop({ type: 'drop', paths: ['a.png', 'b.mp4'] }, open);
    applyDrop({ type: 'drop', paths: ['c.mp3'] }, open);
    expect(fileDrop.dragging).toBe(false);
    expect(open).toHaveBeenCalledTimes(2);
    expect(takeDropped()).toEqual(['a.png', 'b.mp4', 'c.mp3']);
    expect(takeDropped()).toBeNull();
  });

  it('ignores a drop without files', () => {
    const open = vi.fn();
    applyDrop({ type: 'drop', paths: [] }, open);
    expect(open).not.toHaveBeenCalled();
    expect(fileDrop.pending).toBeNull();
  });
});
