import { ChevronRight, ExternalLink, FilePlus2, FolderPlus, Lock, LockOpen, RefreshCw, Settings2, Upload } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "../api";
import { FolderIcon } from "../components/FileIcon";
import type { ChestStatus, FileItem } from "../types";
import { clsx, formatCountdown, formatDuration, relativeTime } from "../util";

interface TreeProps {
  id: string;
  path: string;
  name: string;
  depth: number;
  cwd: string;
  token: number;
  dropTarget: string | null;
  onNavigate: (p: string) => void;
  onContextMenu: (e: React.MouseEvent, path: string) => void;
  root?: boolean;
}

function TreeNode(p: TreeProps) {
  const ancestor = p.cwd === p.path || p.cwd.startsWith(p.path ? p.path + "/" : "");
  const [open, setOpen] = useState(p.root || (ancestor && p.cwd !== p.path));
  const [kids, setKids] = useState<FileItem[] | null>(null);

  useEffect(() => {
    if (ancestor && p.cwd !== p.path) setOpen(true);
  }, [p.cwd]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!open) return;
    let alive = true;
    api.listDir(p.id, p.path).then(
      (items) => alive && setKids(items.filter((i) => i.is_dir).sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }))),
      () => alive && setKids([]),
    );
    return () => {
      alive = false;
    };
  }, [open, p.id, p.path, p.token]);

  const hasKids = kids === null || kids.length > 0;
  return (
    <>
      <div
        className={clsx("tree-row", p.cwd === p.path && "active", p.dropTarget === p.path && "drop")}
        style={{ paddingLeft: 4 + p.depth * 14 }}
        data-drop={p.path}
        onMouseDown={(e) => e.button === 0 && p.onNavigate(p.path)}
        onContextMenu={(e) => p.onContextMenu(e, p.path)}
      >
        <span
          className={clsx("twisty", open && "open")}
          style={{ visibility: hasKids ? "visible" : "hidden" }}
          onMouseDown={(e) => {
            e.stopPropagation();
            setOpen((o) => !o);
          }}
        >
          <ChevronRight size={12} />
        </span>
        {p.root ? (
          <img src="/doc-icon.png" width={18} height={18} alt="" draggable={false} />
        ) : (
          <FolderIcon size={17} open={open} />
        )}
        <span className="tname">{p.name}</span>
      </div>
      {open &&
        kids?.map((k) => <TreeNode key={k.path} {...p} root={false} path={k.path} name={k.name} depth={p.depth + 1} />)}
    </>
  );
}

export function Sidebar({
  status, cwd, token, dropTarget, now, onNavigate, onTreeContextMenu, onNewFolder, onNewFile, onImport, onOpenFinder,
  onLock, onSettings, onRestartTimer, onSync,
}: {
  status: ChestStatus;
  cwd: string;
  token: number;
  dropTarget: string | null;
  now: number;
  onNavigate: (p: string) => void;
  onTreeContextMenu: (e: React.MouseEvent, path: string) => void;
  onNewFolder: () => void;
  onNewFile: () => void;
  onImport: () => void;
  onOpenFinder: () => void;
  onLock: () => void;
  onSettings: () => void;
  onRestartTimer: () => void;
  onSync: () => void;
}) {
  const s = status.settings;
  const remaining = status.auto_lock_at ? status.auto_lock_at - now : null;
  const total = s?.auto_lock_secs ? s.auto_lock_secs * 1000 : null;
  const closeText =
    !s ? "" :
    s.close_behavior.mode === "immediate" ? "Locks when this window closes" :
    s.close_behavior.mode === "delay" ? `Stays open ${formatDuration(s.close_behavior.secs)} after closing` :
    "Stays open until Chestlock quits";

  return (
    <aside className="sidebar">
      <div className="sidebar-top" data-tauri-drag-region />
      <div className="sidebar-scroll">
        <div className="side-label">Chest</div>
        <TreeNode
          id={status.id}
          path=""
          name={status.name}
          depth={0}
          cwd={cwd}
          token={token}
          dropTarget={dropTarget}
          onNavigate={onNavigate}
          onContextMenu={onTreeContextMenu}
          root
        />
        <div className="side-label">Actions</div>
        <button className="side-action" onClick={onNewFolder}><FolderPlus size={15} /> New Folder</button>
        <button className="side-action" onClick={onNewFile}><FilePlus2 size={15} /> New Text File</button>
        <button className="side-action" onClick={onImport}><Upload size={15} /> Add Files…</button>
        <button className="side-action" onClick={onOpenFinder}><ExternalLink size={15} /> Open in Finder</button>
      </div>

      <div className="security-card">
        <div className="sc-head">
          <div className="sc-icon"><LockOpen size={16} /></div>
          <div style={{ flex: 1, minWidth: 0 }}>
            <div className="sc-title">Unlocked</div>
            <div className="sc-sub" title="Changes are encrypted in the background and when the chest locks. Click to encrypt now." onClick={onSync} style={{ cursor: "pointer" }}>
              {status.state === "syncing" ? (
                <span style={{ display: "inline-flex", alignItems: "center", gap: 4 }}><RefreshCw size={10} className="spin-slow" /> Saving…</span>
              ) : (
                <>Saved {relativeTime(status.last_sync)}</>
              )}
            </div>
          </div>
          <button className="icon-btn" title="Chest settings" onClick={onSettings} style={{ width: 26, height: 26 }}>
            <Settings2 size={14} />
          </button>
        </div>
        {remaining != null && total ? (
          <>
            <div className="sc-timer">
              <span>Auto-lock in</span>
              <button className="link" onClick={onRestartTimer} title="Restart the timer">
                <b style={{ fontVariantNumeric: "tabular-nums" }}>{formatCountdown(remaining)}</b> · reset
              </button>
            </div>
            <div className={clsx("timer-bar", remaining < 60000 && "warn")}>
              <div style={{ width: `${Math.max(0, Math.min(100, (remaining / total) * 100))}%` }} />
            </div>
          </>
        ) : (
          <div className="sc-sub">No time limit while Chestlock is open</div>
        )}
        <div className="sc-sub">{closeText}</div>
        <button className="btn primary block" onClick={onLock}>
          <Lock size={14} /> Lock Chest
        </button>
      </div>
    </aside>
  );
}
