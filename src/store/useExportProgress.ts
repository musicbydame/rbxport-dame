import { useEffect, useState } from "react";
import { getBackend } from "@/ipc/client";
import { exportJob, isExportActive, type ExportJob } from "@/lib/exportProgress";

/** All windows follow the backend job, independently of the initiating view. */
export function useExportProgress() {
  const [jobs, setJobs] = useState<ReadonlyMap<string, ExportJob>>(new Map());
  useEffect(() => {
    let live = true;
    let batchStarted = false;
    let stop: (() => void) | undefined;
    void getBackend().then(backend => {
      if (!live) return;
      const updated = new Set<string>();
      stop = backend.onExportProgress(progress => {
        updated.add(progress.path);
        if (progress.state === "preparing") batchStarted = true;
        if (live) setJobs(current => {
          const previous = current.get(progress.path);
          if (previous?.jobId && progress.jobId) {
            if (Number(previous.jobId) > Number(progress.jobId)) return current;
            if (previous.jobId === progress.jobId && (previous.sequence ?? 0) >= (progress.sequence ?? 0)) return current;
          }
          const active = [...current.values()].some(isExportActive);
          const next = progress.state === "preparing" && !active ? new Map<string, ExportJob>() : new Map(current);
          return next.set(progress.path, exportJob(progress, previous));
        });
      });
      void backend.exportProgress().then(jobs => {
        if (live) setJobs(current => {
          // A preparing event is newer than this startup snapshot. Merging
          // the snapshot would resurrect terminal jobs from the prior batch
          // and make one selected stick read as two in the aggregate meter.
          if (batchStarted) return current;
          const next = new Map(current);
          for (const job of jobs) if (!updated.has(job.path)) next.set(job.path, exportJob(job));
          return next;
        });
      }).catch(() => {});
    });
    return () => { live = false; stop?.(); };
  }, []);
  return jobs;
}
