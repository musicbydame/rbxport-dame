import { useEffect, useState } from "react";
import type { TreeNode } from "@/ipc/types";

/** The tree node in hand, shared by both browsers so it can move between them. */
export function useMovingNode() {
  const [movingNode, setMovingNode] = useState<TreeNode | null>(null);
  useEffect(() => {
    if (!movingNode) return;
    const clear = () => setMovingNode(null);
    window.addEventListener("dragend", clear, true);
    // Let the destination consume the drag before clearing its state.
    const afterDrop = () => window.setTimeout(() => {
      setMovingNode((current) => current === movingNode ? null : current);
    }, 0);
    window.addEventListener("drop", afterDrop, true);
    window.addEventListener("pointerdown", clear, true);
    return () => {
      window.removeEventListener("dragend", clear, true);
      window.removeEventListener("drop", afterDrop, true);
      window.removeEventListener("pointerdown", clear, true);
    };
  }, [movingNode]);
  return [movingNode, setMovingNode] as const;
}
