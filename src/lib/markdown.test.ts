import { describe, expect, it } from 'vitest';
import { parseInline, parseMarkdown, type Block, type Inline } from './markdown';

const text = (t: string): Inline => ({ type: 'text', text: t });

describe('parseInline', () => {
  it('強調・斜体・取消線・行内コード', () => {
    expect(parseInline('a **b** *c* ~~d~~ `e*f*`')).toEqual([
      text('a '),
      { type: 'strong', children: [text('b')] },
      text(' '),
      { type: 'em', children: [text('c')] },
      text(' '),
      { type: 'del', children: [text('d')] },
      text(' '),
      { type: 'code', text: 'e*f*' }
    ]);
  });

  it('強調の入れ子と三重記号', () => {
    expect(parseInline('**太字の*斜体***')).toEqual([
      {
        type: 'strong',
        children: [text('太字の'), { type: 'em', children: [text('斜体')] }]
      }
    ]);
    expect(parseInline('***両方***')).toEqual([
      { type: 'strong', children: [{ type: 'em', children: [text('両方')] }] }
    ]);
  });

  it('閉じ記号の無い記号・語中の _ ・空白前後の * は文字のまま', () => {
    expect(parseInline('2 * 3 = 6')).toEqual([text('2 * 3 = 6')]);
    expect(parseInline('snake_case_name')).toEqual([text('snake_case_name')]);
    expect(parseInline('**未完')).toEqual([text('**未完')]);
    expect(parseInline('\\*記号\\*')).toEqual([text('*記号*')]);
  });

  it('リンクは表示文字のみ、改行は改行', () => {
    expect(parseInline('[公式](https://example.com)\n次')).toEqual([
      { type: 'link', children: [text('公式')] },
      { type: 'break' },
      text('次')
    ]);
  });

  it('HTML は文字列のまま', () => {
    expect(parseInline('<script>alert(1)</script>')).toEqual([text('<script>alert(1)</script>')]);
  });
});

describe('parseMarkdown', () => {
  it('Gemma 風の説明文：見出し・箇条書き・段落', () => {
    const md = [
      '## 概要',
      'これは**ゲーム**の設定画面です。',
      '',
      '* **音量**：BGM の大きさ',
      '* **言語**：表示言語',
      '    * 日本語',
      '    * 英語',
      '',
      '1. 保存',
      '2. 終了'
    ].join('\n');
    expect(parseMarkdown(md)).toEqual<Block[]>([
      { type: 'heading', level: 2, children: [text('概要')] },
      {
        type: 'paragraph',
        children: [text('これは'), { type: 'strong', children: [text('ゲーム')] }, text('の設定画面です。')]
      },
      {
        type: 'list',
        ordered: false,
        start: 1,
        items: [
          [{ type: 'paragraph', children: [{ type: 'strong', children: [text('音量')] }, text('：BGM の大きさ')] }],
          [
            { type: 'paragraph', children: [{ type: 'strong', children: [text('言語')] }, text('：表示言語')] },
            {
              type: 'list',
              ordered: false,
              start: 1,
              items: [
                [{ type: 'paragraph', children: [text('日本語')] }],
                [{ type: 'paragraph', children: [text('英語')] }]
              ]
            }
          ]
        ]
      },
      {
        type: 'list',
        ordered: true,
        start: 1,
        items: [[{ type: 'paragraph', children: [text('保存')] }], [{ type: 'paragraph', children: [text('終了')] }]]
      }
    ]);
  });

  it('項目間の空行は同一の箇条書き、番号の開始値を保持', () => {
    const blocks = parseMarkdown('3. a\n\n4. b');
    expect(blocks).toHaveLength(1);
    expect(blocks[0]).toMatchObject({ type: 'list', ordered: true, start: 3 });
    expect((blocks[0] as Extract<Block, { type: 'list' }>).items).toHaveLength(2);
  });

  it('コードブロック・引用・区切り線', () => {
    expect(parseMarkdown('```js\nconst a = **1**;\n```\n> 引用\n> 続き\n\n---')).toEqual<Block[]>([
      { type: 'code', text: 'const a = **1**;' },
      {
        type: 'quote',
        children: [{ type: 'paragraph', children: [text('引用'), { type: 'break' }, text('続き')] }]
      },
      { type: 'rule' }
    ]);
  });

  it('表（揃え・セル内の書式）', () => {
    expect(parseMarkdown('| 項目 | 値 |\n|:--|--:|\n| **HP** | 100 |\n| MP |')).toEqual<Block[]>([
      {
        type: 'table',
        align: ['left', 'right'],
        head: [[text('項目')], [text('値')]],
        rows: [
          [[{ type: 'strong', children: [text('HP')] }], [text('100')]],
          [[text('MP')], []]
        ]
      }
    ]);
  });

  it('記法の無い文章は段落（改行を保持）', () => {
    expect(parseMarkdown('一行目\n二行目\n\n次の段落')).toEqual<Block[]>([
      { type: 'paragraph', children: [text('一行目'), { type: 'break' }, text('二行目')] },
      { type: 'paragraph', children: [text('次の段落')] }
    ]);
  });
});
