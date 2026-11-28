import { describe, expect, it } from 'vitest';
import { renderMarkdown } from './markdown';

describe('renderMarkdown', () => {
  it('renders the syntax LLM explanations use', () => {
    const html = renderMarkdown(
      '## Title\n\n**bold** and *em* and `code`\n\n- one\n- two\n\n1. first\n\n> quote\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```\nx < y\n```'
    );
    expect(html).toContain('<h2>Title</h2>');
    expect(html).toContain('<strong>bold</strong>');
    expect(html).toContain('<em>em</em>');
    expect(html).toContain('<code>code</code>');
    expect(html).toContain('<ul>');
    expect(html).toContain('<ol>');
    expect(html).toContain('<blockquote>');
    expect(html).toContain('<table>');
    expect(html).toContain('<pre><code>x &lt; y\n</code></pre>');
  });

  it('keeps single line breaks', () => {
    expect(renderMarkdown('a\nb')).toBe('<p>a<br>\nb</p>\n');
  });

  it('never emits raw HTML', () => {
    const html = renderMarkdown('<script>alert(1)</script>\n\nx <img src=x onerror=alert(1)> y');
    expect(html).not.toMatch(/<script|<img/);
    expect(html).toContain('&lt;script&gt;');
  });

  it('shows link text without a link', () => {
    const html = renderMarkdown('[site](https://example.com) <https://example.com> [x](javascript:alert(1))');
    expect(html).not.toMatch(/<a\b|href/);
    expect(html).toContain('site');
  });

  it('shows image alt text without loading the image', () => {
    const html = renderMarkdown('![a **moon**](https://example.com/m.png)');
    expect(html).not.toMatch(/<img|example\.com/);
    expect(html).toContain('a <strong>moon</strong>');
  });

  it('escapes HTML inside image alt text', () => {
    const html = renderMarkdown('![<img src=x onerror=alert(1)>](unused) ![a ![b](c)](d)');
    expect(html).not.toMatch(/<img/);
    expect(html).toContain('&lt;img src=x onerror=alert(1)&gt;');
  });

  it('copes with syntax cut off mid-generation', () => {
    for (const partial of ['**bol', '```py\nprint(', '| a | b |\n|--', '- one\n- ', '[link](http', '![al']) {
      expect(() => renderMarkdown(partial)).not.toThrow();
      expect(renderMarkdown(partial)).not.toMatch(/<a\b|<img/);
    }
    expect(renderMarkdown('**bol')).toBe('<p>**bol</p>\n');
  });
});
