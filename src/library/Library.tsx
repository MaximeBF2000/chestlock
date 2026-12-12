import {
  Clock, Eye, FolderLock, FolderOpen, FolderPlus, HardDrive, KeyRound, Lock, LockOpen, MoreHorizontal, Search,
  ShieldCheck, Timer, Trash2, Upload,
} from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { api, on, onFileDrop, pickChest } from "../api";
import { ContextMenu, type MenuEntry } from "../components/ContextMenu";
import { useToast } from "../components/Toasts";
import { useNow } from "../hooks";
import type { ChestStatus } from "../types";
import { clsx, errMessage, formatBytes, formatCountdown, relativeTime, tildify } from "../util";
import { NewChestDialog } from "./NewChestDialog";

export function Library() {
  const [chests, setChests] = useState<ChestStatus[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [dialog, setDialog] = useState<{ mode: "new" | "protect"; folder?: string } | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; chest: ChestStatus } | null>(null);
  const [dropping, setDropping] = useState(false);
  const [filter, setFilter] = useState("");
  const toast = useToast();
  const now = useNow(1000);

  const refresh = useCallback(async () => {
    try {
      setChests(await api.libraryList());
    } finally {
      setLoaded(true);
    }
  }, []);

  useEffect(() => {
    refresh();
    const offs = [
      on("library-changed", refresh),
      on("chest-status", refresh),
      on<string>("toast", (t) => toast(t)),
      on<string>("protect-request", (folder) => setDialog({ mode: "protect", folder })),
      on<string>("menu", (id) => {
        if (id === "new_chest") setDialog({ mode: "new" });
        if (id === "protect") setDialog({ mode: "protect" });
        if (id === "open_chest") openExisting();
      }),
    ];
    const onFocus = () => refresh();
    window.addEventListener("focus", onFocus);
    return () => {
      offs.forEach((o) => o());
      window.removeEventListener("focus", onFocus);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [refresh]);

  useEffect(
    () =>
      onFileDrop(async (e) => {
        if (e.type === "enter" || e.type === "over") setDropping(true);
        else if (e.type === "leave") setDropping(false);
        else if (e.type === "drop") {
          setDropping(false);
          const p = e.paths?.[0];
          if (!p) return;
          if (p.endsWith(".chest")) {
            try {
              await api.openChestPath(p);
            } catch (err) {
              toast(errMessage(err), { kind: "error" });
            }
          } else {
            setDialog({ mode: "protect", folder: p });
          }
        }
      }),
    [toast],
  );

  const openExisting = async () => {
    const p = await pickChest();
    if (!p) return;
    try {
      await api.openChestPath(p);
    } catch (e) {
      toast(errMessage(e), { kind: "error" });
    }
  };

  const open = async (c: ChestStatus) => {
    if (!c.exists) return locate(c);
    try {
      await api.openChestWindow(c.id);
    } catch (e) {
      toast(errMessage(e), { kind: "error" });
    }
  };

  const locate = async (c: ChestStatus) => {
    const p = await pickChest();
    if (!p) return;
    try {
      await api.locateChest(c.id, p);
      toast(`Found “${c.name}”`);
      refresh();
    } catch (e) {
      toast(errMessage(e), { kind: "error" });
    }
  };

  const lock = async (c: ChestStatus) => {
    try {
      await api.lock(c.id);
      toast(`“${c.name}” is locked`);
    } catch (e) {
      toast(errMessage(e), { kind: "error" });
    }
  };

  const menuItems = (c: ChestStatus): MenuEntry[] => [
    { label: "Open", icon: <FolderOpen size={14} />, onClick: () => open(c), disabled: !c.exists },
    ...(c.state === "unlocked" ? [{ label: "Lock Now", icon: <Lock size={14} />, onClick: () => lock(c) }] : []),
    { label: "Show in Finder", icon: <Eye size={14} />, onClick: () => api.revealChest(c.id), disabled: !c.exists },
    ...(!c.exists ? [{ label: "Locate…", icon: <Search size={14} />, onClick: () => locate(c) }] : []),
    { sep: true },
    {
      label: "Remove from List",
      icon: <Trash2 size={14} />,
      danger: true,
      disabled: c.state !== "locked",
      onClick: async () => {
        try {
          await api.libraryRemove(c.id);
          toast(`Removed “${c.name}” from the list. The chest file was not deleted.`);
        } catch (e) {
          toast(errMessage(e), { kind: "error" });
        }
      },
    },
  ];

  const unlocked = chests.filter((c) => c.state !== "locked");
  const shown = chests.filter((c) => !filter || c.name.toLowerCase().includes(filter.toLowerCase()));

  return (
    <div className="library">
      <div className="lib-hero" data-tauri-drag-region>
        <div className="lib-hero-top" data-tauri-drag-region>
          <img src="/app-icon.png" alt="" draggable={false} />
          <div data-tauri-drag-region>
            <h1>Chestlock</h1>
            <p>Encrypted folders that open like any other folder.</p>
          </div>
        </div>
        <div className="lib-actions">
          <button className="hero-btn solid" onClick={() => setDialog({ mode: "protect" })}>
            <FolderLock size={16} /> Protect a Folder
          </button>
          <button className="hero-btn" onClick={() => setDialog({ mode: "new" })}>
            <FolderPlus size={16} /> New Chest
          </button>
          <button className="hero-btn" onClick={openExisting}>
            <FolderOpen size={16} /> Open Chest…
          </button>
        </div>
      </div>

      <div className="lib-body">
        {loaded && chests.length === 0 ? (
          <div className="fade-in">
            <div className="empty-lib">
              <img src="/doc-icon.png" alt="" draggable={false} />
              <h2>Drop a folder here to protect it</h2>
              <p>
                Chestlock encrypts the folder with your password. It then appears in Finder as a single locked item that only
                opens with Chestlock.
              </p>
              <div className="row" style={{ justifyContent: "center" }}>
                <button className="btn primary large" onClick={() => setDialog({ mode: "protect" })}>
                  <FolderLock size={16} /> Choose a Folder…
                </button>
                <button className="btn large" onClick={() => setDialog({ mode: "new" })}>
                  <FolderPlus size={16} /> New Empty Chest
                </button>
              </div>
            </div>
            <div className="features">
              <div className="feature">
                <div className="fi"><ShieldCheck size={16} /></div>
                <b>Strong encryption</b>
                <span>XChaCha20-Poly1305 with an Argon2id-derived key. File names are encrypted too.</span>
              </div>
              <div className="feature">
                <div className="fi"><Timer size={16} /></div>
                <b>Auto-lock</b>
                <span>Lock when the window closes, after a set time, on sleep or when the screen locks.</span>
              </div>
              <div className="feature">
                <div className="fi"><HardDrive size={16} /></div>
                <b>Works like a folder</b>
                <span>Browse, copy, paste, rename and open files — in Chestlock or in Finder.</span>
              </div>
            </div>
          </div>
        ) : (
          <>
            <div className="section-head">
              <h3>Your chests</h3>
              <span className="count">{chests.length}</span>
              {unlocked.length > 0 && <span className="pill green"><span className="dot" />{unlocked.length} unlocked</span>}
              <span className="spacer" />
              {chests.length > 5 && (
                <div className="search" style={{ width: 180 }}>
                  <Search size={14} />
                  <input placeholder="Filter" value={filter} onChange={(e) => setFilter(e.target.value)} />
                </div>
              )}
              {unlocked.length > 0 && (
                <button className="btn" onClick={() => api.lockAll().then(() => toast("All chests are locked"))}>
                  <Lock size={14} /> Lock All
                </button>
              )}
            </div>
            <div className="chest-grid">
              {shown.map((c) => (
                <ChestCard
                  key={c.id}
                  chest={c}
                  now={now}
                  onOpen={() => open(c)}
                  onLock={() => lock(c)}
                  onMenu={(x, y) => setMenu({ x, y, chest: c })}
                />
              ))}
            </div>
            <div className="muted" style={{ marginTop: 18, display: "flex", alignItems: "center", gap: 6 }}>
              <Upload size={13} /> Tip: drag a folder onto this window to protect it, or double-click a chest in Finder to open it.
            </div>
          </>
        )}
      </div>

      {dropping && (
        <div className="drop-overlay">
          <div className="card">
            <FolderLock size={34} />
            Drop to protect this folder
            <small>Or drop a .chest file to open it</small>
          </div>
        </div>
      )}
      {dialog && <NewChestDialog mode={dialog.mode} initialFolder={dialog.folder} onClose={() => setDialog(null)} />}
      {menu && <ContextMenu x={menu.x} y={menu.y} items={menuItems(menu.chest)} onClose={() => setMenu(null)} />}
    </div>
  );
}

function ChestCard({
  chest: c, now, onOpen, onLock, onMenu,
}: { chest: ChestStatus; now: number; onOpen: () => void; onLock: () => void; onMenu: (x: number, y: number) => void }) {
  const isOpen = c.state !== "locked";
  return (
    <div
      className={clsx("chest-card", isOpen && "unlocked", !c.exists && "missing")}
      onClick={(e) => !(e.target as HTMLElement).closest("button") && onOpen()}
      style={{ cursor: "pointer" }}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu(e.clientX, e.clientY);
      }}
    >
      <div className="thumb">
        <img src="/doc-icon.png" alt="" draggable={false} />
        <span className="badge">{isOpen ? <LockOpen size={11} strokeWidth={2.5} /> : <Lock size={11} strokeWidth={2.5} />}</span>
      </div>
      <div className="info">
        <div className="name" title={c.name}>{c.name}</div>
        <div className="path" title={c.path}>{"‎" + tildify(c.path)}</div>
        <div className="meta">
          {!c.exists ? (
            <span className="pill red">Missing</span>
          ) : c.state === "unlocked" || c.state === "syncing" ? (
            <span className="pill green pulse"><span className="dot" />Unlocked</span>
          ) : c.state === "locking" ? (
            <span className="pill blue"><span className="spinner" style={{ width: 10, height: 10 }} />Locking…</span>
          ) : c.state === "unlocking" ? (
            <span className="pill blue"><span className="spinner" style={{ width: 10, height: 10 }} />Unlocking…</span>
          ) : c.needs_recovery ? (
            <span className="pill orange"><KeyRound size={11} />Needs attention</span>
          ) : (
            <span className="pill"><Lock size={10} />Locked</span>
          )}
          {isOpen && c.auto_lock_at && (
            <span className="pill blue"><Timer size={11} />{formatCountdown(c.auto_lock_at - now)}</span>
          )}
          {isOpen && c.grace_lock_at && (
            <span className="pill orange"><Clock size={11} />closes in {formatCountdown(c.grace_lock_at - now)}</span>
          )}
          {isOpen && c.total_size != null && <span className="muted">{formatBytes(c.total_size)}</span>}
          {!isOpen && c.exists && <span className="muted">Opened {relativeTime(c.last_opened * 1000)}</span>}
        </div>
      </div>
      <div className="card-actions">
        {isOpen && c.state === "unlocked" && (
          <button className="icon-btn" title="Lock now" onClick={onLock}>
            <Lock size={15} />
          </button>
        )}
        <button
          className="icon-btn"
          title="More"
          onClick={(e) => {
            const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
            onMenu(r.left, r.bottom + 4);
          }}
        >
          <MoreHorizontal size={16} />
        </button>
      </div>
    </div>
  );
}
