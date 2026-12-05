import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, waitFor } from '@testing-library/svelte';

const ipc = vi.hoisted(() => ({
  alignTexts: vi.fn(),
  onAlignModelChanged: vi.fn(async () => () => {})
}));
vi.mock('$lib/ipc', () => ipc);

import AlignedText from './AlignedText.svelte';
import { Alignment } from '$lib/align.svelte';

function mount(a: Alignment) {
  const s = render(AlignedText, { props: { alignment: a, side: 'source' } });
  const t = render(AlignedText, { props: { alignment: a, side: 'target' } });
  const unit = (root: HTMLElement, text: string) =>
    Array.from(root.querySelectorAll<HTMLElement>('.ph')).find((e) => e.textContent === text)!;
  return { s: s.container, t: t.container, unit };
}

describe('AlignedText', () => {
  it('highlights the linked phrase on the other side while hovering', async () => {
    // "study" ↔ "勉" + "強"
    ipc.alignTexts.mockResolvedValue([
      [2, 7, 5, 6],
      [2, 7, 6, 7]
    ]);
    const a = new Alignment('I study', '私は英語を勉強します');
    const { s, t, unit } = mount(a);
    await fireEvent.pointerEnter(s.querySelector('.aligned')!);
    await waitFor(() => expect(a.links).not.toBeNull());
    const study = unit(s, 'study');
    await fireEvent.pointerOver(study);
    expect(study.classList.contains('self')).toBe(true);
    const target = Array.from(t.querySelectorAll('.ph.link')).map((e) => e.textContent);
    expect(target).toEqual(['勉強します']);
    await fireEvent.pointerLeave(s.querySelector('.aligned')!);
    expect(t.querySelectorAll('.ph.link')).toHaveLength(0);
  });

  it('keeps a clicked phrase highlighted until it is clicked again', async () => {
    ipc.alignTexts.mockResolvedValue([[0, 4, 0, 2]]);
    const a = new Alignment('Save', '保存');
    const { s, t, unit } = mount(a);
    await fireEvent.pointerEnter(s.querySelector('.aligned')!);
    await waitFor(() => expect(a.links).not.toBeNull());
    await fireEvent.click(unit(s, 'Save'));
    await fireEvent.pointerLeave(s.querySelector('.aligned')!);
    expect(t.querySelectorAll('.ph.link')).toHaveLength(1);
    await fireEvent.click(unit(s, 'Save'));
    expect(t.querySelectorAll('.ph.link')).toHaveLength(0);
  });

  it('asks for links kept with the history entry it shows', async () => {
    ipc.alignTexts.mockResolvedValue([[0, 4, 0, 2]]);
    const a = new Alignment('Keep', '保持', 42);
    const { s } = mount(a);
    await fireEvent.pointerEnter(s.querySelector('.aligned')!);
    await waitFor(() => expect(a.links).not.toBeNull());
    expect(ipc.alignTexts).toHaveBeenLastCalledWith('Keep', '保持', 42);
  });

  it('stays plain text without the model', async () => {
    ipc.alignTexts.mockResolvedValue(null);
    const a = new Alignment('Load', '読込');
    const { s, t, unit } = mount(a);
    await fireEvent.pointerEnter(s.querySelector('.aligned')!);
    await fireEvent.pointerOver(unit(s, 'Load'));
    expect(a.links).toBeNull();
    expect(t.textContent).toBe('読込');
    expect(s.querySelectorAll('.self, .link')).toHaveLength(0);
  });
});
