export const ssr = false;
export const prerender = true;
export const trailingSlash = 'always';

/**
 * 初回描画の前に表示言語の言語ファイルを読込（読込は表示言語の分のみ、`$lib/i18n`）。
 * 描画後の言語切替では、一度だけ算出する文言（一覧の項目名等）が基準の言語のまま残存。
 */
export async function load() {
  const [{ applyLocale, localeReady }, { getSettings }] = await Promise.all([
    import('$lib/i18n'),
    import('$lib/ipc')
  ]);
  await localeReady;
  await getSettings()
    .then(applyLocale)
    .catch(() => {});
}
