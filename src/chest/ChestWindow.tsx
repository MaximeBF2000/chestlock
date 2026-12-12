import { useEffect, useState } from "react";
import { api, on, setWindowTitle } from "../api";
import type { ChestStatus } from "../types";
import { errMessage } from "../util";
import { Explorer } from "./Explorer";
import { UnlockScreen } from "./UnlockScreen";

export interface LockedEvent {
  id: string;
  reason: string;
}

export function ChestWindow({ id }: { id: string }) {
  const [status, setStatus] = useState<ChestStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [lockReason, setLockReason] = useState<string | null>(null);

  useEffect(() => {
    api.status(id).then(setStatus, (e) => setError(errMessage(e)));
    const offs = [
      on<ChestStatus>("chest-status", (s) => s.id === id && setStatus(s)),
      on<LockedEvent>("chest-locked", (e) => e.id === id && setLockReason(e.reason)),
      on("library-changed", () => api.status(id).then(setStatus, () => {})),
    ];
    return () => offs.forEach((o) => o());
  }, [id]);

  useEffect(() => {
    if (status) setWindowTitle(status.name);
  }, [status?.name]);

  if (error) {
    return (
      <div className="unlock">
        <div className="unlock-drag" data-tauri-drag-region />
        <div className="unlock-card"><h1>Can't open chest</h1><div className="sub">{error}</div></div>
      </div>
    );
  }
  if (!status) return <div className="unlock"><div className="unlock-drag" data-tauri-drag-region /></div>;

  const open = (status.state === "unlocked" || status.state === "syncing" || status.state === "locking") && status.workspace;
  if (open) return <Explorer status={status} onStatus={setStatus} />;
  return (
    <UnlockScreen
      status={status}
      lockReason={lockReason}
      onUnlocked={(s) => {
        setLockReason(null);
        setStatus(s);
      }}
    />
  );
}
