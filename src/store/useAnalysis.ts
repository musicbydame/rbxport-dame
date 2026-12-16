/**
 * Drives the analysis queue against the backend.
 *
 * A few tracks at a time (`SLOTS` in the queue): each is a decode and a DSP
 * pass, and three in flight finish a batch nearly three times sooner than one
 * while the progress still reads as a count.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { getBackend } from "@/ipc/client";
import { usePreferences } from "./usePreferences";
import type { AnalysisResult } from "@/ipc/types";
import { BUILTIN_ANALYSIS_STAGES, selectedStageOrder } from "@/lib/analysisStages";
import { bpmRangeLimits, type AnalysisPreferences } from "@/lib/preferences";
import {
  cancel as cancelQueue,
  emptyQueue,
  enqueue,
  fail,
  isRunning,
  isWaiting,
  prioritise,
  reset,
  start,
  succeed,
  total,
  type QueueItem,
  type QueueState,
} from "@/lib/queue";

export interface Analysis {
  state: QueueState;
  running: boolean;
  /** Tracks are waiting and none is being analysed: a library job holds the run. */
  waiting: boolean;
  total: number;
  /** The running tracks' share of a track each, for a progress bar that moves before one finishes. */
  partial: number;
  add: (items: readonly QueueItem[], settings?: QueueItem["analysis"]) => void;
  addImported: (items: readonly QueueItem[], skipExistingHotCues: boolean) => void;
  /** A deck may watch already queued work, never start an analysis on load. */
  watch: (id: string) => void;
  cancel: () => void;
  clear: () => void;
}

export function useAnalysis(
  onAnalysed?: (trackId: string, result: AnalysisResult) => void,
  /** Called once when a run ends, whether it finished, failed or was stopped. */
  onDrained?: () => void,
  preferences?: AnalysisPreferences,
  /**
   * A library job that moves files (Auto Relocate) is running: no track
   * starts until it ends, so none is read from where its file used to be.
   */
  held = false,
): Analysis {
  const stored = usePreferences();
  const storedPreferences = stored.analysis;
  const { mode, concurrentTracks, firstBeatCue, bpmRange, writeKeyTag, detectKey, stageOrder } = preferences ?? storedPreferences;
  // "Write the value to the ID3 tag" is read when a track's analysis is
  // sent, not when it was queued: rekordbox reads `writeKeyInTag` as each
  // analysis completes. The key display format decides the notation.
  const keyTag = useRef<"classic" | "alphanumeric" | undefined>(undefined);
  const keyDisplay = stored.view.keyDisplay;
  const keyDisplayRef = useRef(keyDisplay);
  useEffect(() => {
    keyTag.current = writeKeyTag ? keyDisplay : undefined;
    keyDisplayRef.current = keyDisplay;
  }, [writeKeyTag, keyDisplay]);
  const [state, setState] = useState<QueueState>(emptyQueue);
  // The tracks whose request is in flight, so the effect below never sends
  // one twice.
  const inFlight = useRef(new Set<string>());
  // Whether a run has been going, so the drain fires once at its end.
  const ran = useRef(false);
  const running = isRunning(state);
  const [decoded, setDecoded] = useState<ReadonlyMap<string, number>>(new Map());
  useEffect(() => {
    let stop: (() => void) | undefined;
    let live = true;
    void getBackend().then((backend) => {
      if (live) stop = backend.onAnalysisDecoded((id, fraction) => setDecoded((d) => new Map(d).set(id, fraction)));
    });
    return () => { live = false; stop?.(); };
  }, []);
  useEffect(() => {
    if (running) {
      ran.current = true;
    } else if (ran.current) {
      ran.current = false;
      onDrained?.();
    }
  }, [running, onDrained]);

  useEffect(() => {
    // Fill the free slots first, if the run has not been cancelled; the
    // effect runs again on the new state and sends the requests.
    const next = start(state, concurrentTracks, held);
    if (next !== state) {
      setState(next);
      return;
    }
    for (const track of state.running) {
      if (inFlight.current.has(track.id)) continue;
      inFlight.current.add(track.id);
      void (async () => {
        try {
          const backend = await getBackend();
          const trackMode = track.analysis?.mode ?? mode;
          const result = keyDisplayRef.current === "alphanumeric"
            ? await backend.analyseTrack(track.id, trackMode, track.analysis, keyTag.current, track.drawing || undefined, keyDisplayRef.current)
            : track.drawing
            ? await backend.analyseTrack(track.id, trackMode, track.analysis, keyTag.current, true)
            : keyTag.current
              ? await backend.analyseTrack(track.id, trackMode, track.analysis, keyTag.current)
              : await backend.analyseTrack(track.id, trackMode, track.analysis);
          setState((s) => succeed(s, track.id));
          onAnalysed?.(track.id, result);
        } catch (e) {
          setState((s) => fail(s, track.id, e instanceof Error ? e.message : String(e)));
        } finally {
          inFlight.current.delete(track.id);
          setDecoded((d) => { const next = new Map(d); next.delete(track.id); return next; });
        }
      })();
    }
  }, [state, onAnalysed, mode, concurrentTracks, held]);

  // The preferred settings, for a track queued without the dialog.
  const preferred = useCallback(
    (): NonNullable<QueueItem["analysis"]> => {
      const settings = { mode, bpmGrid: true, key: detectKey, highPrecision: true, ...bpmRangeLimits(bpmRange), firstBeatCue };
      if (!stageOrder?.length) return settings;
      const order = selectedStageOrder({ ...settings, stageOrder }, BUILTIN_ANALYSIS_STAGES);
      const defaultOrder = selectedStageOrder(settings, BUILTIN_ANALYSIS_STAGES);
      return order.every((id, index) => id === defaultOrder[index]) ? settings : { ...settings, stageOrder: order };
    },
    [mode, firstBeatCue, bpmRange, detectKey, stageOrder],
  );
  const add = useCallback((items: readonly QueueItem[], settings?: QueueItem["analysis"]) => {
    // Capture settings at enqueue time, including automatic imports. Later
    // preference changes must not alter tracks still waiting in this batch.
    const chosen = settings ?? preferred();
    setState((s) => enqueue(reset(s), items.map(item => ({ ...item, analysis: { ...chosen } }))));
  }, [preferred]);
  const addImported = useCallback((items: readonly QueueItem[], skipExistingHotCues: boolean) => {
    add(items, { ...preferred(), autoCues: skipExistingHotCues ? "missing" : "all" });
  }, [add, preferred]);
  const watch = useCallback((id: string) => {
    setState((s) => prioritise(s, id));
  }, []);
  const cancel = useCallback(() => setState(cancelQueue), []);
  const clear = useCallback(() => setState(reset), []);

  // Memoised as a whole: see the note in `useColumns`.
  const waiting = isWaiting(state, held);
  // shortcut: decoding is all the backend reports, so it fills a track's first half and the
  // tempo/key pass the rest in one step; report the DSP stages too if that wait feels long.
  const partial = state.running.reduce((sum, track) => sum + (decoded.get(track.id) ?? 0) / 2, 0);
  return useMemo(
    () => ({ state, running, waiting, total: total(state), partial, add, addImported, watch, cancel, clear }),
    [state, running, waiting, partial, add, addImported, watch, cancel, clear],
  );
}
