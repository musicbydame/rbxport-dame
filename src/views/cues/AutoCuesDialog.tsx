import { useCallback, useEffect, useRef, useState } from "react";
import { getBackend } from "@/ipc/client";
import type { AutoCuePage, AutoCueScanProgress, TrackAutoCues } from "@/ipc/types";
import { splitTime } from "@/lib/player";
import { wholeBpm } from "@/lib/trackFilter";
import styles from "./AutoCuesDialog.module.css";

const PAGE_SIZE = 30;

export interface AutoCuesDialogProps {
  open: boolean;
  onClose: () => void;
  readOnly: boolean;
  libraryGeneration: number;
  scanProgress: AutoCueScanProgress | null;
  scanning: boolean;
  skipExistingHotCues: boolean;
  onSkipExistingHotCuesChange: (skip: boolean) => void;
  onScanAll: (force?: boolean) => void;
  /** Load a track into Deck A and open it directly in Auto Cues preview mode. */
  onPreviewTrack: (track: TrackAutoCues) => void;
  onReport?: (message: string) => void;
}

export function AutoCuesDialog({
  open,
  onClose,
  readOnly,
  libraryGeneration,
  scanProgress,
  scanning,
  skipExistingHotCues,
  onSkipExistingHotCuesChange,
  onScanAll,
  onPreviewTrack,
  onReport,
}: AutoCuesDialogProps) {
  const [query, setQuery] = useState("");
  const [onlyWithoutHot, setOnlyWithoutHot] = useState(false);
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<AutoCuePage | null>(null);
  const [loading, setLoading] = useState(false);
  const [applyingId, setApplyingId] = useState<string | null>(null);
  const [applyingAll, setApplyingAll] = useState(false);
  const [banner, setBanner] = useState<string | null>(null);

  // Only the newest request may land: typing fires one per key, and replies can come back out of order.
  const pageRequest = useRef(0);
  const loadPage = useCallback(async () => {
    const request = ++pageRequest.current;
    setLoading(true);
    try {
      const backend = await getBackend();
      const res = await backend.listAutoCues?.({
        query,
        offset,
        limit: PAGE_SIZE,
        onlyWithoutHotCues: onlyWithoutHot,
      });
      if (res && request === pageRequest.current) setPage(res);
    } catch (err) {
      if (request === pageRequest.current) setBanner(err instanceof Error ? err.message : "Could not list auto cues.");
    } finally {
      if (request === pageRequest.current) setLoading(false);
    }
  }, [query, offset, onlyWithoutHot]);

  // Each list call walks the whole library, so refresh every ~500 tracks.
  const scanStep = Math.floor((scanProgress?.scanned ?? 0) / 512);
  useEffect(() => {
    if (!open) return;
    void loadPage();
  }, [open, loadPage, libraryGeneration, scanProgress?.done, scanStep]);

  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;

  const applyOne = async (item: TrackAutoCues) => {
    if (readOnly) return;
    setApplyingId(item.trackId);
    setBanner(null);
    try {
      const backend = await getBackend();
      const res = await backend.applyAutoCues?.({
        tracks: [item.trackId],
        onlyWithoutHotCues: false,
      });
      const msg = res
        ? `Added ${res.totalCues} hot cues to "${item.title}".`
        : `Added hot cues to "${item.title}".`;
      setBanner(msg);
      onReport?.(msg);
      await loadPage();
    } catch (err) {
      setBanner(err instanceof Error ? err.message : "Could not apply hot cues.");
    } finally {
      setApplyingId(null);
    }
  };

  const applyAll = async () => {
    if (readOnly) return;
    setApplyingAll(true);
    setBanner(null);
    try {
      const backend = await getBackend();
      const res = await backend.applyAutoCues?.({
        onlyWithoutHotCues: skipExistingHotCues,
      });
      const msg = res
        ? `Applied ${res.totalCues} hot cues across ${res.appliedTracks} track${res.appliedTracks === 1 ? "" : "s"}${res.skippedTracks > 0 ? ` (${res.skippedTracks} skipped)` : ""}.`
        : "Applied auto cues.";
      setBanner(msg);
      onReport?.(msg);
      await loadPage();
    } catch (err) {
      setBanner(err instanceof Error ? err.message : "Could not apply hot cues.");
    } finally {
      setApplyingAll(false);
    }
  };

  const scanned = scanning ? scanProgress?.scanned ?? 0 : page?.totalScanned ?? 0;
  const total = scanProgress?.total ?? 0;
  const pct = total > 0 ? Math.min(100, Math.round((scanned / total) * 100)) : 0;
  const targetApplyCount = skipExistingHotCues
    ? (page?.withoutHotCues ?? 0)
    : (page?.totalScanned ?? 0);
  let emptyMessage = "No scanned tracks match this filter.";
  if (scanning) {
    emptyMessage = "Scanning tracks…";
  } else if (scanProgress?.done && total === 0 && scanned === 0 && page?.totalLibrary && skipExistingHotCues) {
    emptyMessage = 'All tracks already have hot cues. Turn off "Skip tracks with existing hot cues" and scan again to include them.';
  } else if (scanned === 0) {
    emptyMessage = 'Click "Scan All Tracks" to detect arrangement cue points.';
  }

  return (
    <div
      className={styles.backdrop}
      role="dialog"
      aria-modal="true"
      aria-label="Auto Cues Scanner"
      data-testid="auto-cues-dialog"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className={styles.dialog}>
        <div className={styles.header}>
          <div className={styles.titleGroup}>
            <h2 className={styles.title}>Auto Cues · Song Arrangement Scanner</h2>
            <span className={styles.subtitle}>
              {scanning
                ? `Scanning tracks… ${scanned} / ${total} (${pct}%)`
                : `${scanned} tracks scanned · ${page?.withoutHotCues ?? 0} without hot cues`}
            </span>
          </div>
          <div className={styles.headerActions}>
            <button
              type="button"
              className={styles.button}
              data-testid="rescan-all-auto-cues"
              disabled={scanning}
              onClick={() => {
                setOffset(0);
                onScanAll(true);
              }}
            >
              {scanning ? "Scanning…" : scanned === 0 ? "Scan All Tracks" : "Rescan All"}
            </button>
            <button
              type="button"
              className={styles.button}
              aria-label="Close Auto Cues Scanner"
              onClick={onClose}
            >
              ✕
            </button>
          </div>
        </div>

        {scanning ? (
          <div className={styles.progressTrack} role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
            <div className={styles.progressFill} style={{ width: `${pct}%` }} />
          </div>
        ) : null}

        <div className={styles.toolbar}>
          <input
            type="search"
            className={styles.search}
            placeholder="Filter tracks by title or artist…"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setOffset(0);
            }}
          />
          <label className={styles.toggle}>
            <input
              type="checkbox"
              checked={onlyWithoutHot}
              onChange={(e) => {
                setOnlyWithoutHot(e.target.checked);
                setOffset(0);
              }}
            />
            Only tracks without hot cues
          </label>
          {banner ? <span className={styles.statusNote}>{banner}</span> : null}
        </div>

        <div className={styles.list}>
          {loading && !page ? (
            <div className={styles.empty}>Loading scanned arrangement cues…</div>
          ) : !page || page.items.length === 0 ? (
            <div className={styles.empty}>{emptyMessage}</div>
          ) : (
            page.items.map((item) => (
              <div key={item.trackId} className={styles.row} data-testid={`auto-cue-row-${item.trackId}`}>
                <div className={styles.rowTop}>
                  <div className={styles.trackMeta}>
                    <span className={styles.trackTitle}>{item.title || "Untitled"}</span>
                    <span className={styles.trackSub}>
                      {item.artist ? `${item.artist} · ` : ""}
                      {item.bpmX100 > 0 ? `${wholeBpm(item.bpmX100)} BPM · ` : ""}
                      {splitTime(item.durationSec).main} ·{" "}
                      {item.existingHotCues > 0
                        ? `${item.existingHotCues} existing hot cue${item.existingHotCues === 1 ? "" : "s"}`
                        : "No hot cues yet"}
                    </span>
                  </div>
                  <div className={styles.rowActions}>
                    <button
                      type="button"
                      className={styles.button}
                      onClick={() => onPreviewTrack(item)}
                    >
                      Preview in Deck
                    </button>
                    <button
                      type="button"
                      className={`${styles.button} ${styles.primary}`}
                      disabled={readOnly || applyingId === item.trackId || applyingAll}
                      onClick={() => void applyOne(item)}
                    >
                      {applyingId === item.trackId ? "Applying…" : "Add as Hot Cues"}
                    </button>
                  </div>
                </div>
                <div className={styles.cueGrid}>
                  {item.cues.map((cue) => (
                    <div key={cue.letter} className={styles.cuePill} title={`${cue.letter}: ${cue.comment} at ${splitTime(cue.positionMs / 1000).main}`}>
                      <span className={styles.cueLetter} style={{ background: cue.colour }}>
                        {cue.letter}
                      </span>
                      <span className={styles.cueLabel}>{cue.comment}</span>
                      <span className={styles.cueTime}>{splitTime(cue.positionMs / 1000).main}</span>
                    </div>
                  ))}
                </div>
              </div>
            ))
          )}
        </div>

        <div className={styles.footer}>
          <div className={styles.pager}>
            {page && page.totalMatching > PAGE_SIZE ? (
              <>
                <button
                  type="button"
                  className={styles.button}
                  disabled={offset === 0}
                  onClick={() => setOffset((o) => Math.max(0, o - PAGE_SIZE))}
                >
                  Prev
                </button>
                <span>
                  {offset + 1}–{Math.min(offset + PAGE_SIZE, page.totalMatching)} of {page.totalMatching}
                </span>
                <button
                  type="button"
                  className={styles.button}
                  disabled={offset + PAGE_SIZE >= page.totalMatching}
                  onClick={() => setOffset((o) => o + PAGE_SIZE)}
                >
                  Next
                </button>
              </>
            ) : (
              <span>{page ? `${page.totalMatching} track${page.totalMatching === 1 ? "" : "s"}` : ""}</span>
            )}
          </div>
          <div className={styles.footerRight}>
            <label className={styles.toggle}>
              <input
                type="checkbox"
                checked={skipExistingHotCues}
                onChange={(e) => onSkipExistingHotCuesChange(e.target.checked)}
              />
              Skip tracks with existing hot cues
            </label>
            <button
              type="button"
              className={`${styles.button} ${styles.primary}`}
              data-testid="apply-all-auto-cues"
              disabled={readOnly || scanning || applyingAll || targetApplyCount === 0}
              onClick={() => void applyAll()}
            >
              {applyingAll
                ? "Applying…"
                : `Add as Hot Cues (${targetApplyCount} track${targetApplyCount === 1 ? "" : "s"})`}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
