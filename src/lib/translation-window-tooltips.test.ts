import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

/**
 * 翻訳ウィンドウ（ウィンドウ翻訳・音声翻訳）での `title` 属性の使用禁止。`title` 属性のツールチップは
 * WebView2 の別ウィンドウとして表示され、キャプチャ除外の対象外のため、ウィンドウ翻訳の読取領域内で
 * 再翻訳を誘発。代替：`$lib/tooltip`（`use:tooltip`）。
 */
const FILES = [
  "routes/lens/+page.svelte",
  "routes/lens/text/+page.svelte",
  "routes/subtitle/+page.svelte",
  "lib/components/WindowTitleBar.svelte",
  "lib/components/LensActions.svelte",
  "lib/components/AttachMenu.svelte",
  "lib/components/LensText.svelte",
  "lib/components/FlowText.svelte",
  "lib/components/AsideText.svelte",
  "lib/components/Switch.svelte",
];

describe("翻訳ウィンドウの title 属性", () => {
  it.each(FILES)("%s：title 属性なし", (file) => {
    const src = readFileSync(
      fileURLToPath(new URL(`../${file}`, import.meta.url)),
      "utf8",
    );
    const markup = src
      .replace(/<script[\s\S]*?<\/script>/g, "")
      .replace(/<style[\s\S]*?<\/style>/g, "");
    expect(markup.match(/\stitle=["{]/g) ?? []).toEqual([]);
  });
});
