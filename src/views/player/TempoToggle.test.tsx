/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { DEFAULT_PREFERENCES } from "@/lib/preferences";
import { PreferencesProvider } from "@/store/usePreferences";
import { TempoToggle } from "./TempoToggle";

declare global { var IS_REACT_ACT_ENVIRONMENT: boolean; }

let host: HTMLDivElement;
let root: Root;
const changed = vi.fn();
const update = vi.fn();

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  changed.mockClear();
  update.mockClear();
  act(() => root.render(
    <PreferencesProvider value={{ preferences: DEFAULT_PREFERENCES, update, reset: vi.fn() }}>
      <TempoToggle bpmX100={12800} baseBpmX100={12800} onBpmChange={changed} />
    </PreferencesProvider>,
  ));
});
afterEach(() => { act(() => root.unmount()); host.remove(); vi.useRealTimers(); });

function mouse(type: string, clientY: number) {
  const event = new MouseEvent(type, { bubbles: true, clientY, detail: 1 });
  act(() => { host.querySelector("button")!.dispatchEvent(event); });
}

it("drags from the starting BPM without toggling the slider on release", () => {
  vi.useFakeTimers();
  mouse("mousedown", 50);
  mouse("mousemove", 48);
  expect(changed).not.toHaveBeenCalled();
  mouse("mousemove", 30);
  expect(changed).toHaveBeenLastCalledWith(130);
  mouse("mousemove", 55);
  expect(changed).toHaveBeenLastCalledWith(127.5);
  mouse("mouseup", 55);
  mouse("click", 55);
  vi.runAllTimers();
  expect(update).not.toHaveBeenCalled();

  mouse("mousedown", 50);
  mouse("mousemove", 51);
  mouse("mouseup", 51);
  mouse("click", 51);
  vi.runAllTimers();
  expect(update).toHaveBeenCalledTimes(1);
});

it("keeps a long drag within the engine's speed limits", () => {
  mouse("mousedown", 1500);
  mouse("mousemove", 0);
  expect(changed).toHaveBeenLastCalledWith(256);
  mouse("mousemove", 3000);
  expect(changed).toHaveBeenLastCalledWith(64);
  mouse("mouseup", 3000);
});

it("edits playback BPM on a double click without opening the slider", () => {
  const button = host.querySelector("button")!;
  act(() => { button.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  const input = host.querySelector("input")!;
  expect(input.value).toBe("128.00");
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "130.50");
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  act(() => { input.dispatchEvent(new FocusEvent("focusout", { bubbles: true })); });
  expect(changed).toHaveBeenCalledWith(130.5);
  expect(update).not.toHaveBeenCalled();
});

it("ignores an invalid tempo", () => {
  act(() => { host.querySelector("button")!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  const input = host.querySelector("input")!;
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "300");
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  act(() => { input.dispatchEvent(new FocusEvent("focusout", { bubbles: true })); });
  expect(changed).not.toHaveBeenCalled();
});
