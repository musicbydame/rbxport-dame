import { describe, expect, it } from "vitest";
import type { ExportProgress } from "@/ipc/types";
import { canStopExport, exportJob, formatElapsed, isExportActive, stageLabel, stagePercent } from "./exportProgress";

const job: ExportProgress = { path: "/usb", state: "copying", done: 1, total: 4, title: "Track" };
describe("overall USB progress", () => {
  it("keeps source checks before planning separate from the track loop", () => {
    const scan = exportJob({ ...job, state: "verifying-all" });
    const first = exportJob({ ...job, state: "checking", done: 0 }, scan);
    const last = exportJob({ ...job, state: "checking", done: 3 }, first);
    const plan = exportJob({ ...job, state: "planning", done: 0 }, last);
    const tracks = exportJob({ ...job, state: "checking", done: 3 }, plan);
    expect(last.percent).toBeLessThan(plan.percent!);
    expect(tracks.percent).toBeGreaterThan(plan.percent!);
  });

  it("keeps progress when a converted track starts copying from byte zero", () => {
    const file = { ...job, tracksDone: 1, tracksTotal: 4, jobId: "1" };
    const converted = exportJob({ ...file, state: "converting", unit: "milliseconds", done: 6000, total: 6000 });
    const copy = exportJob({ ...file, unit: "bytes", bytesDone: 0, bytesTotal: 1000 }, converted);
    expect(copy.percent).toBe(converted.percent);
    expect(exportJob({ ...file, state: "cancelled" }, copy).percent).toBeUndefined();
    expect(exportJob({ ...file, state: "preparing", jobId: "2" }, copy).percent).toBe(0);
  });

  it("handles an up-to-date export and keeps it complete during optional ejection", () => {
    const done = exportJob({ ...job, state: "done", upToDate: true }, exportJob({ ...job, state: "preparing" }));
    expect(done.percent).toBe(100);
    expect(exportJob({ ...job, state: "ejecting" }, done).percent).toBe(100);
  });
});

describe("export stage feedback", () => {
  it("uses bytes for copying and processed duration for conversion", () => {
    expect(stagePercent({ ...job, unit: "bytes", bytesDone: 800, bytesTotal: 1000 })).toBe(80);
    expect(stagePercent({ ...job, state: "converting", unit: "milliseconds", done: 20_000, total: 60_000 })).toBe(33);
  });
  it("measures a per-file stage across its tracks, not the file alone", () => {
    // Track 3 of 4, halfway through its file: 2.5 of 4 tracks.
    const file = { ...job, state: "preparing" as const, unit: "bytes" as const, done: 0, total: 0, bytesDone: 50, bytesTotal: 100, tracksDone: 2, tracksTotal: 4 };
    expect(stagePercent(file)).toBe(62);
    expect(stagePercent({ ...file, state: "copying" })).toBe(62);
    expect(stagePercent({ ...file, state: "converting", unit: "milliseconds", done: 30_000, total: 60_000 })).toBe(62);
    // Preparing before any file reports is not measured.
    expect(stagePercent({ ...job, state: "preparing", unit: "tracks", done: 0, total: 40 })).toBeUndefined();
  });
  it("formats elapsed time as a clock", () => {
    expect(formatElapsed(107_400)).toBe("1:47");
    expect(formatElapsed(5_000)).toBe("0:05");
    expect(formatElapsed(3_725_000)).toBe("1:02:05");
  });
  it("never invents a percentage for database, recovery, or finalizing", () => {
    for (const state of ["database", "recovering", "verifying", "finalizing"] as const) {
      expect(stagePercent({ ...job, state, done: 4 })).toBeUndefined();
      expect(isExportActive({ ...job, state })).toBe(true);
    }
  });
  it("measures publication by files published, once it reports a total", () => {
    expect(stagePercent({ ...job, state: "publishing", done: 3, total: 4 })).toBe(75);
    expect(stagePercent({ ...job, state: "publishing", done: 0, total: 0 })).toBeUndefined();
    expect(isExportActive({ ...job, state: "publishing" })).toBe(true);
  });
  it("distinguishes the optional full scan from staged verification", () => {
    const t = (text: string) => text;
    const full = { ...job, state: "verifying-all" as const, canCancel: false };
    expect(stageLabel(full, t)).toBe("Verifying all existing files");
    expect(stageLabel({ ...job, state: "verifying" }, t)).toBe("Verifying changed files and databases");
    expect(isExportActive(full)).toBe(true);
    expect(stagePercent(full)).toBeUndefined();
    expect(canStopExport(full)).toBe(false);
  });
  it("disables stopping once publication has started", () => {
    expect(canStopExport({ ...job, state: "publishing", canCancel: false })).toBe(false);
    expect(canStopExport({ ...job, canCancel: true })).toBe(true);
  });
  it("shows a full stage without declaring the export finished", () => {
    const end = { ...job, done: 4 };
    expect(stagePercent(end)).toBe(100); expect(isExportActive(end)).toBe(true);
  });
  it("names no-op and incomplete outcomes independently", () => {
    const t = (text: string) => text;
    expect(stageLabel({ ...job, state: "done", upToDate: true }, t)).toBe("Already up to date");
    expect(stageLabel({ ...job, state: "done", warningsCount: 1 }, t)).toBe("Export complete with warnings");
  });
});
