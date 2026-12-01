import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SHOW_DELAY_MS, hideTip, placeTip, tooltip } from "./tooltip";

const view = { width: 400, height: 300 };

describe("placeTip", () => {
  it("要素の直下・中央揃え", () => {
    expect(
      placeTip(
        { left: 100, top: 0, width: 40, height: 32 },
        { width: 80, height: 20 },
        view,
      ),
    ).toEqual({
      left: 80,
      top: 38,
    });
  });

  it("ウィンドウ右端・左端の内側へ補正", () => {
    expect(
      placeTip(
        { left: 380, top: 0, width: 20, height: 32 },
        { width: 120, height: 20 },
        view,
      ).left,
    ).toBe(276);
    expect(
      placeTip(
        { left: 0, top: 0, width: 20, height: 32 },
        { width: 120, height: 20 },
        view,
      ).left,
    ).toBe(4);
  });

  it("下側の不足時は直上", () => {
    expect(
      placeTip(
        { left: 100, top: 260, width: 40, height: 32 },
        { width: 80, height: 40 },
        view,
      ).top,
    ).toBe(214);
  });

  it("上下とも不足時はウィンドウ内の下端揃え", () => {
    expect(
      placeTip(
        { left: 100, top: 20, width: 40, height: 32 },
        { width: 80, height: 290 },
        view,
      ).top,
    ).toBe(6);
  });
});

describe("tooltip", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => {
    hideTip();
    document.body.replaceChildren();
    vi.useRealTimers();
  });

  const tip = () => document.querySelector<HTMLDivElement>(".ml-tip");
  const hover = (el: Element) =>
    el.dispatchEvent(
      new PointerEvent("pointerenter", { pointerType: "mouse" }),
    );

  function button(text = "") {
    const b = document.createElement("button");
    b.textContent = text;
    document.body.appendChild(b);
    return b;
  }

  it("ホバーの待機後に見出しと本文を文書内へ表示し、離脱で消去", () => {
    const b = button();
    const action = tooltip(b, {
      head: "読取方式",
      body: "字幕：会話を文脈付きで翻訳\nUI：表示単位で翻訳",
    });
    hover(b);
    expect(tip()?.hidden ?? true).toBe(true);
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(tip()?.hidden).toBe(false);
    expect(tip()?.querySelector(".ml-tip-head")?.textContent).toBe("読取方式");
    expect(tip()?.querySelector(".ml-tip-body")?.textContent).toContain("\n");
    expect(b.getAttribute("aria-describedby")).toBe("ml-tip");
    b.dispatchEvent(new PointerEvent("pointerleave"));
    expect(tip()?.hidden).toBe(true);
    expect(b.hasAttribute("aria-describedby")).toBe(false);
    action.destroy();
  });

  it("待機中の離脱・押下では非表示", () => {
    const b = button();
    tooltip(b, "閉じる");
    hover(b);
    b.dispatchEvent(new PointerEvent("pointerleave"));
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(tip()?.hidden ?? true).toBe(true);
    hover(b);
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    b.dispatchEvent(new PointerEvent("pointerdown"));
    expect(tip()?.hidden).toBe(true);
  });

  it("名称の無い要素のみ見出しを aria-label へ設定", () => {
    const icon = button();
    const named = button("追加");
    const action = tooltip(icon, "閉じる");
    tooltip(named, "追加の説明");
    expect(icon.getAttribute("aria-label")).toBe("閉じる");
    expect(named.hasAttribute("aria-label")).toBe(false);
    action.update("閉じる（Esc）");
    expect(icon.getAttribute("aria-label")).toBe("閉じる（Esc）");
  });

  it("表示中の更新は文言へ即時反映、空の内容で消去", () => {
    const b = button();
    const action = tooltip(b, "再生");
    hover(b);
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    action.update("停止");
    expect(tip()?.textContent).toBe("停止");
    action.update(undefined);
    expect(tip()?.hidden).toBe(true);
  });

  it("タッチ操作では非表示", () => {
    const b = button();
    tooltip(b, "閉じる");
    b.dispatchEvent(new PointerEvent("pointerenter", { pointerType: "touch" }));
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(tip()).toBeNull();
  });
});
