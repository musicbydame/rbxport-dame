// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AUTOSCROLL_REPEAT_MS, installDragAutoscroll } from "./dragAutoscroll";

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  document.body.innerHTML = "";
});

// A 400px-tall scroller at y=100 holding 1000px of rows.
function scroller(attrs = "") {
  document.body.innerHTML = `<div id="s" style="overflow-y:auto" ${attrs}><div id="row"></div></div>`;
  const el = document.getElementById("s")!;
  Object.defineProperty(el, "clientHeight", { value: 400 });
  Object.defineProperty(el, "scrollHeight", { value: 1000 });
  el.getBoundingClientRect = () => ({ top: 100, bottom: 500 }) as DOMRect;
  return el;
}

function dragOver(y: number) {
  const e = new Event("dragover", { bubbles: true }) as DragEvent;
  Object.assign(e, { clientX: 10, clientY: y });
  document.getElementById("row")!.dispatchEvent(e);
}

it("scrolls the container under any drag near its edge, and stops on drop", () => {
  const el = scroller();
  const uninstall = installDragAutoscroll();
  dragOver(490);
  expect(el.scrollTop).toBe(20);
  vi.advanceTimersByTime(AUTOSCROLL_REPEAT_MS);
  expect(el.scrollTop).toBe(40);
  window.dispatchEvent(new Event("drop"));
  vi.advanceTimersByTime(AUTOSCROLL_REPEAT_MS * 3);
  expect(el.scrollTop).toBe(40);
  uninstall();
});

it("leaves a container that scrolls itself alone", () => {
  const el = scroller("data-own-autoscroll");
  const uninstall = installDragAutoscroll();
  dragOver(490);
  expect(el.scrollTop).toBe(0);
  uninstall();
});
