import { beforeEach, describe, expect, it, vi } from 'vitest';

const openExternalUrl = vi.fn();
const show = vi.fn();
vi.mock('$lib/ipc', () => ({ openExternalUrl: (u: string) => openExternalUrl(u) }));
vi.mock('$lib/toast.svelte', () => ({ show: (o: unknown) => show(o) }));

const { externalLink } = await import('./external-link');

function link(href: string) {
  const a = document.createElement('a');
  a.href = href;
  document.body.append(a);
  return { a, action: externalLink(a) };
}

describe('externalLink', () => {
  beforeEach(() => {
    openExternalUrl.mockReset();
    show.mockReset();
  });

  it('opens the link in the default browser instead of the WebView', () => {
    openExternalUrl.mockResolvedValue(undefined);
    const { a } = link('https://example.com/license');
    const ev = new MouseEvent('click', { bubbles: true, cancelable: true });
    a.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
    expect(openExternalUrl).toHaveBeenCalledWith('https://example.com/license');
  });

  it('shows an error notice when the browser cannot be opened', async () => {
    openExternalUrl.mockRejectedValue('failed');
    const { a } = link('https://example.com/');
    a.click();
    await vi.waitFor(() => expect(show).toHaveBeenCalledWith(expect.objectContaining({ kind: 'error' })));
  });

  it('stops handling clicks after destroy', () => {
    const { a, action } = link('https://example.com/');
    action.destroy();
    a.dispatchEvent(new MouseEvent('click', { cancelable: true }));
    expect(openExternalUrl).not.toHaveBeenCalled();
  });
});
