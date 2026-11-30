import { describe, expect, it } from 'vitest';
import { PDFDocument } from 'pdf-lib';
import { buildPdf, pointsOfPixels, translatedPdfName } from './pdf-export';

// 1×1 画素の JPEG（白）
const JPEG = Uint8Array.from(
  atob(
    '/9j/4AAQSkZJRgABAQEASABIAAD/2wBDAP//////////////////////////////////////////////////////////////////////////////////////wgALCAABAAEBAREA/8QAFBABAAAAAAAAAAAAAAAAAAAAAP/aAAgBAQABPxA='
  ),
  (c) => c.charCodeAt(0)
);

describe('buildPdf', () => {
  it('places one image per page at the given size', async () => {
    const bytes = await buildPdf(
      [
        { jpeg: JPEG, width: 595, height: 842 },
        { jpeg: JPEG, width: 842, height: 595 }
      ],
      'report'
    );
    const doc = await PDFDocument.load(bytes);
    expect(doc.getPageCount()).toBe(2);
    expect(doc.getPage(0).getSize()).toEqual({ width: 595, height: 842 });
    expect(doc.getPage(1).getSize()).toEqual({ width: 842, height: 595 });
    expect(doc.getTitle()).toBe('report');
  });
});

describe('pointsOfPixels', () => {
  it('converts at 96 dpi', () => {
    expect(pointsOfPixels(800, 600)).toEqual([600, 450]);
  });
});

describe('translatedPdfName', () => {
  it('replaces the extension with the target language and .pdf', () => {
    expect(translatedPdfName('C:\\docs\\report.pdf', 'ja')).toBe('report.ja.pdf');
    expect(translatedPdfName('/tmp/shot.png', 'en')).toBe('shot.en.pdf');
    expect(translatedPdfName('', 'ja')).toBe('document.ja.pdf');
  });
});
