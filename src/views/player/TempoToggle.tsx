import { useEffect, useRef, useState } from "react";

import { formatBpm } from "@/lib/format";
import { CLICK_SLOP_PX } from "@/lib/player";
import { MAX_TEMPO, MIN_TEMPO } from "@/lib/sync";
import { usePreferencesContext } from "@/store/usePreferences";
import styles from "./TempoField.module.css";
import { usePress } from "./usePress";

const BPM_X100_PER_PIXEL = 10;

export function TempoToggle({ bpmX100, baseBpmX100, onBpmChange, className }: {
  bpmX100: number;
  baseBpmX100: number;
  onBpmChange: (bpm: number) => void;
  className?: string | undefined;
}) {
  const { preferences, update } = usePreferencesContext();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const clickTimer = useRef<number | null>(null);
  const drag = useRef({ y: 0, bpmX100: 0, moved: false });
  const minBpmX100 = Math.ceil(baseBpmX100 * MIN_TEMPO);
  const maxBpmX100 = baseBpmX100 * MAX_TEMPO;

  const cancelClick = () => {
    if (clickTimer.current !== null) window.clearTimeout(clickTimer.current);
    clickTimer.current = null;
  };
  const press = usePress({
    down: ({ clientY }) => {
      cancelClick();
      drag.current = { y: clientY, bpmX100, moved: false };
      return baseBpmX100 > 0;
    },
    move: ({ clientY }) => {
      const start = drag.current;
      const dy = start.y - clientY;
      if (!start.moved && Math.abs(dy) <= CLICK_SLOP_PX) return;
      start.moved = true;
      const next = start.bpmX100 + Math.round(dy * BPM_X100_PER_PIXEL);
      const bounded = Math.min(maxBpmX100, Math.max(minBpmX100, next));
      if (bounded !== bpmX100) onBpmChange(bounded / 100);
    },
  });

  useEffect(() => {
    if (editing) input.current?.select();
  }, [editing]);
  useEffect(() => () => {
    if (clickTimer.current !== null) window.clearTimeout(clickTimer.current);
  }, []);

  const valid = (value: string) => {
    const bpm = Number(value);
    return /^\d+(?:\.\d{1,2})?$/.test(value.trim()) && Number.isFinite(bpm)
      && baseBpmX100 > 0 && bpm >= minBpmX100 / 100 && bpm <= maxBpmX100 / 100;
  };
  const commit = () => {
    if (valid(draft)) onBpmChange(Number(draft));
    setEditing(false);
  };

  if (editing) return (
    <input
      ref={input}
      className={`${styles.tempoInput} ${className ?? ""}`}
      aria-label="Player tempo in BPM"
      inputMode="decimal"
      value={draft}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={commit}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key === "Escape") setEditing(false);
        else if (event.key === "Enter") event.currentTarget.blur();
      }}
    />
  );

  return (
    <button type="button" className={`${styles.tempoToggle} ${className ?? ""}`}
      aria-label="Toggle tempo slider"
      aria-expanded={preferences.view.tempoSlider}
      title="Double-click to enter BPM. Drag up or down to adjust."
      data-testid="player-bpm"
      data-adjustable={baseBpmX100 > 0 || undefined}
      {...press}
      onClick={(event) => {
        // Capture sends a click even after a drag. Keyboard clicks have detail 0.
        if (event.detail && drag.current.moved) return;
        cancelClick();
        clickTimer.current = window.setTimeout(() => {
          update("view", { tempoSlider: !preferences.view.tempoSlider });
          clickTimer.current = null;
        }, 250);
      }}
      onDoubleClick={() => {
        cancelClick();
        if (drag.current.moved) return;
        setDraft(formatBpm(bpmX100));
        setEditing(true);
      }}>
      {formatBpm(bpmX100)}
    </button>
  );
}
