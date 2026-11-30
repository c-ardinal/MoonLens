/**
 * Helpers for the image translation page (translate an image file the
 * user opened, pasted or dropped). Free of DOM / Tauri for unit tests.
 */

/** Extensions the backend decodes (see `capture::image_file_png`). */
export const IMAGE_EXTENSIONS = ['png', 'jpg', 'jpeg', 'webp'];
export const IMAGE_ACCEPT = '.png,.jpg,.jpeg,.webp,image/png,image/jpeg,image/webp';
/** Same limit as `capture::MAX_IMAGE_FILE_BYTES`. */
export const MAX_IMAGE_BYTES = 40 * 1024 * 1024;

/** True for a file name / path with a supported image extension. */
export function isImageName(name: string): boolean {
  const m = /\.([a-z0-9]+)$/i.exec(name.trim());
  return !!m && IMAGE_EXTENSIONS.includes(m[1].toLowerCase());
}

/** First supported image among dropped paths, or null. */
export function firstImagePath(paths: string[]): string | null {
  return paths.find(isImageName) ?? null;
}

/** First pasted / picked file that is a supported image, or null. */
export function firstImageFile(files: ArrayLike<File> | null | undefined): File | null {
  if (!files) return null;
  for (let i = 0; i < files.length; i++) {
    const f = files[i];
    if (/^image\/(png|jpeg|webp)$/.test(f.type) || isImageName(f.name)) return f;
  }
  return null;
}

/** Base name of a path, for the page header ("menu.jpg"). */
export function baseName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

/**
 * 枠（room）へ収まる最大の等比寸法。拡大は原寸の limit 倍まで（既定は原寸）。
 * 原寸・枠の寸法が未確定（0）の間は 0。
 */
export function containSize(
  natural: { w: number; h: number },
  room: { w: number; h: number },
  limit = 1
): { w: number; h: number } {
  if (natural.w <= 0 || natural.h <= 0 || room.w <= 0 || room.h <= 0) return { w: 0, h: 0 };
  const k = Math.min(room.w / natural.w, room.h / natural.h, limit);
  return { w: Math.floor(natural.w * k), h: Math.floor(natural.h * k) };
}

/** 表示倍率の段階（1：枠へ収まる寸法）。 */
export const ZOOM_STEPS = [1, 1.25, 1.5, 2, 3, 4, 6, 8];
export const ZOOM_MIN = ZOOM_STEPS[0];
export const ZOOM_MAX = ZOOM_STEPS[ZOOM_STEPS.length - 1];

/** 次の段階の倍率（`dir`：1 拡大、-1 縮小）。段階外の倍率は隣接の段階へ。 */
export function nextZoom(zoom: number, dir: 1 | -1): number {
  if (dir > 0) return ZOOM_STEPS.find((z) => z > zoom + 1e-6) ?? ZOOM_MAX;
  return [...ZOOM_STEPS].reverse().find((z) => z < zoom - 1e-6) ?? ZOOM_MIN;
}

/** 画像表示のキー操作。 */
export type ViewKey = 'previous' | 'next' | 'zoom-in' | 'zoom-out' | 'fit';

/** キー（`KeyboardEvent.key`）から画像表示の操作を判定。対象外は null。 */
export function viewKey(key: string, ctrl: boolean): ViewKey | null {
  switch (key) {
    case 'ArrowLeft':
    case 'PageUp':
      return ctrl ? null : 'previous';
    case 'ArrowRight':
    case 'PageDown':
      return ctrl ? null : 'next';
    case '+':
    case '=':
      return 'zoom-in';
    case ';':
      // JIS 配列の Ctrl＋「;+」キー
      return ctrl ? 'zoom-in' : null;
    case '-':
      return 'zoom-out';
    case '0':
      return 'fit';
    default:
      return null;
  }
}
