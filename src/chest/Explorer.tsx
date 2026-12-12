import {
  ArrowDownUp, Check, ChevronLeft, ChevronRight, ClipboardPaste, Copy, CopyPlus, Eye, ExternalLink, FilePlus2, FolderInput,
  FolderOpen, FolderPlus, LayoutGrid, List, Lock, PanelLeft, PanelRight, Pencil, Plus, Scissors, Search, Settings2, Share,
  Timer, Trash2, Upload, X, ScanEye, FolderSearch, EyeOff, Link2, AppWindow,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, closeWindow, isTauri, on, onFileDrop, pickFiles, pickFolder } from "../api";
import { openWithEntries } from "./openWith";
import { ContextMenu, type MenuEntry } from "../components/ContextMenu";
import { FolderIcon, ItemIcon } from "../components/FileIcon";
import { ConfirmDialog, type ConfirmOptions } from "../components/Modal";
import { useToast } from "../components/Toasts";
import { useNow, useStored } from "../hooks";
import type { ChestStatus, FileItem, PasteResult, Progress } from "../types";
import { baseName, clsx, errMessage, formatBytes, formatCountdown, parentPath, relativeTime } from "../util";
import { GridView, ListView, sortItems, type Row, type Sort, type SortKey } from "./FileViews";
import { Inspector } from "./Inspector";
import { PreviewModal } from "./PreviewModal";
import { SettingsDialog } from "./SettingsDialog";
import { Sidebar } from "./Sidebar";

type View = "grid" | "list";
interface Rect { x0: number; y0: number; x1: number; y1: number }
interface DragState { paths: string[]; x: number; y: number; copy: boolean }

const isEditable = (t: EventTarget | null) => t instanceof HTMLElement && !!t.closest("input, textarea, select, [contenteditable]");

export function Explorer({ status, onStatus }: { status: ChestStatus; onStatus: (s: ChestStatus) => void }) {
  const id = status.id;
  const toast = useToast();
  const now = useNow(1000);

  const [cwd, setCwd] = useState("");
  const [back, setBack] = useState<string[]>([]);
  const [fwd, setFwd] = useState<string[]>([]);
  const [items, setItems] = useState<FileItem[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [view, setView] = useStored<View>(`view:${id}`, "grid");
  const [sort, setSort] = useStored<Sort>(`sort:${id}`, { key: "name", dir: 1 });
  const [tile, setTile] = useStored<number>("tile", 108);
  const [showSidebar, setShowSidebar] = useStored("sidebar", true);
  const [showInspector, setShowInspector] = useStored("inspector", true);
  const [selection, setSelection] = useState<Set<string>>(new Set());
  const [renaming, setRenaming] = useState<string | null>(null);
  const [clip, setClip] = useState<{ paths: string[]; cut: boolean } | null>(null);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<FileItem[] | null>(null);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [children, setChildren] = useState<Map<string, FileItem[]>>(new Map());
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuEntry[] } | null>(null);
  const [preview, setPreview] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<{ opts: ConfirmOptions; resolve: (ok: boolean) => void } | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const [extDrop, setExtDrop] = useState(false);
  const [drag, setDrag] = useState<DragState | null>(null);
  const [rubber, setRubber] = useState<Rect | null>(null);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [treeToken, setTreeToken] = useState(0);
  const [folderItem, setFolderItem] = useState<FileItem | null>(null);

  const contentRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const anchor = useRef<string | null>(null);
  const lead = useRef<string | null>(null);
  const typeBuf = useRef({ s: "", t: 0 });

  // ------------------------------------------------------------ data

  const loadDir = useCallback(
    async (dir: string) => {
      try {
        const list = await api.listDir(id, dir);
        setItems(list);
        setLoaded(true);
        api.stat(id, dir).then(setFolderItem, () => setFolderItem(null));
        return true;
      } catch (e) {
        if (dir) {
          setCwd(parentPath(dir));
        } else {
          toast(errMessage(e), { kind: "error" });
        }
        return false;
      }
    },
    [id, toast],
  );

  const reloadExpanded = useCallback(async () => {
    const entries = await Promise.all(
      [...expanded].map(async (p) => [p, await api.listDir(id, p).catch(() => null)] as const),
    );
    const m = new Map<string, FileItem[]>();
    const still = new Set<string>();
    for (const [p, list] of entries) if (list) { m.set(p, list); still.add(p); }
    setChildren(m);
    if (still.size !== expanded.size) setExpanded(still);
  }, [expanded, id]);

  const runSearch = useCallback(async (q: string) => {
    if (!q.trim()) return setResults(null);
    try {
      setResults(await api.search(id, cwd, q));
    } catch {
      setResults([]);
    }
  }, [id, cwd]);

  const refresh = useCallback(() => {
    loadDir(cwd);
    reloadExpanded();
    setTreeToken((t) => t + 1);
    if (query.trim()) runSearch(query);
  }, [cwd, loadDir, reloadExpanded, query, runSearch]);

  useEffect(() => {
    loadDir(cwd);
  }, [cwd, loadDir]);

  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;
  useEffect(() => {
    const offs = [
      on<string>("chest-fs-changed", (cid) => cid === id && refreshRef.current()),
      on<Progress>("chest-progress", (p) => p.id === id && setProgress(p)),
    ];
    const onFocus = () => refreshRef.current();
    window.addEventListener("focus", onFocus);
    return () => {
      offs.forEach((o) => o());
      window.removeEventListener("focus", onFocus);
    };
  }, [id]);

  useEffect(() => {
    const t = setTimeout(() => runSearch(query), 160);
    return () => clearTimeout(t);
  }, [query, runSearch]);

  // ------------------------------------------------------------ derived

  const sorted = useMemo(() => sortItems(results ?? items, sort), [results, items, sort]);
  const rows: Row[] = useMemo(() => {
    if (view !== "list" || results) return sorted.map((item) => ({ item, depth: 0 }));
    const out: Row[] = [];
    const walk = (list: FileItem[], depth: number) => {
      for (const item of list) {
        out.push({ item, depth });
        if (item.is_dir && expanded.has(item.path)) {
          const kids = children.get(item.path);
          if (kids) walk(sortItems(kids, sort), depth + 1);
        }
      }
    };
    walk(sorted, 0);
    return out;
  }, [sorted, view, results, expanded, children, sort]);
  const order = useMemo(() => rows.map((r) => r.item.path), [rows]);
  const byPath = useMemo(() => new Map(rows.map((r) => [r.item.path, r.item])), [rows]);
  const selectedItems = useMemo(() => order.filter((p) => selection.has(p)).map((p) => byPath.get(p)!), [order, selection, byPath]);
  const cutSet = useMemo(() => new Set(clip?.cut ? clip.paths : []), [clip]);
  const previewList = useMemo(() => rows.map((r) => r.item).filter((i) => !i.is_dir), [rows]);

  // Keep selection valid when the listing changes.
  useEffect(() => {
    setSelection((sel) => {
      const next = new Set([...sel].filter((p) => byPath.has(p)));
      return next.size === sel.size ? sel : next;
    });
  }, [byPath]);

  // Latest values for global listeners.
  const st = useRef({ selection, order, byPath, cwd, renaming, preview, menu, confirm, settingsOpen, clip, view, results, drag });
  st.current = { selection, order, byPath, cwd, renaming, preview, menu, confirm, settingsOpen, clip, view, results, drag };

  // ------------------------------------------------------------ helpers

  const run = useCallback(
    async <T,>(fn: () => Promise<T>, ok?: (r: T) => string | void): Promise<T | undefined> => {
      try {
        const r = await fn();
        const msg = ok?.(r);
        if (msg) toast(msg);
        return r;
      } catch (e) {
        toast(errMessage(e), { kind: "error" });
        return undefined;
      }
    },
    [toast],
  );

  const ask = (opts: ConfirmOptions) => new Promise<boolean>((resolve) => setConfirm({ opts, resolve }));

  const selectOnly = (paths: string[]) => {
    setSelection(new Set(paths));
    anchor.current = paths[0] ?? null;
    lead.current = paths[paths.length - 1] ?? null;
  };

  const navigate = useCallback(
    (path: string, push = true) => {
      if (path === st.current.cwd && !st.current.results) return;
      if (push) {
        setBack((b) => [...b, st.current.cwd]);
        setFwd([]);
      }
      setCwd(path);
      setQuery("");
      setResults(null);
      setExpanded(new Set());
      setChildren(new Map());
      setSelection(new Set());
      setRenaming(null);
      anchor.current = lead.current = null;
      contentRef.current?.scrollTo(0, 0);
    },
    [],
  );

  const goBack = () => {
    if (!back.length) return;
    const prev = back[back.length - 1];
    setBack((b) => b.slice(0, -1));
    setFwd((f) => [cwd, ...f]);
    navigate(prev, false);
  };
  const goFwd = () => {
    if (!fwd.length) return;
    const next = fwd[0];
    setFwd((f) => f.slice(1));
    setBack((b) => [...b, cwd]);
    navigate(next, false);
  };
  const goUp = () => cwd && navigate(parentPath(cwd));

  const openItem = (item: FileItem) => {
    if (item.is_dir) navigate(item.path);
    else run(() => api.openItem(id, item.path));
  };

  const toggleExpand = async (item: FileItem) => {
    const next = new Set(expanded);
    if (next.has(item.path)) {
      for (const p of [...next]) if (p === item.path || p.startsWith(item.path + "/")) next.delete(p);
    } else {
      const list = await api.listDir(id, item.path).catch(() => null);
      if (!list) return;
      setChildren((m) => new Map(m).set(item.path, list));
      next.add(item.path);
    }
    setExpanded(next);
  };

  const newFolder = async (parent = cwd) => {
    const p = await run(() => api.createFolder(id, parent));
    if (p) {
      await loadDir(cwd);
      if (parent === cwd) {
        selectOnly([p]);
        setRenaming(p);
      }
    }
  };

  const newFile = async () => {
    const p = await run(() => api.createFile(id, cwd));
    if (p) {
      await loadDir(cwd);
      selectOnly([p]);
      setRenaming(p);
    }
  };

  const importFiles = async (dest = cwd) => {
    const files = await pickFiles("Add files to the chest");
    if (!files.length) return;
    await doImport(files, dest);
  };

  const doImport = async (paths: string[], dest: string) => {
    const r = await run(() => api.importPaths(id, paths, dest));
    if (!r) return;
    refresh();
    if (dest === cwd) selectOnly(r);
    toast(`Added ${r.length} item${r.length === 1 ? "" : "s"} to the chest`, {
      action: {
        label: "Move originals to Trash",
        run: () => run(() => api.trashPaths(paths), () => "Originals moved to the Trash — empty it to remove the unencrypted copies"),
      },
    });
  };

  const renameItem = async (item: FileItem, name: string | null) => {
    setRenaming(null);
    if (!name) return;
    const p = await run(() => api.rename(id, item.path, name));
    if (p) {
      await refresh();
      selectOnly([p]);
    }
  };

  const deleteItems = async (paths = [...st.current.selection]) => {
    if (!paths.length) return;
    const ok = await ask({
      title: paths.length === 1 ? `Delete “${baseName(paths[0])}”?` : `Delete ${paths.length} items?`,
      message: "They will be permanently removed from the chest. This can't be undone.",
      confirm: "Delete",
      danger: true,
      icon: <Trash2 size={20} />,
    });
    contentRef.current?.focus();
    if (!ok) return;
    await run(() => api.remove(id, paths));
    setSelection(new Set());
    refresh();
  };

  const duplicate = async (paths = [...st.current.selection]) => {
    if (!paths.length) return;
    const r = await run(() => api.duplicate(id, paths));
    if (r) {
      refresh();
      selectOnly(r);
    }
  };

  const copyToClipboard = async (cut: boolean, paths = [...st.current.selection]) => {
    if (!paths.length) return;
    setClip({ paths, cut });
    await run(() => api.clipboardCopy(id, paths));
    toast(
      cut
        ? `Cut ${paths.length} item${paths.length === 1 ? "" : "s"} — paste in another folder to move`
        : `Copied ${paths.length} item${paths.length === 1 ? "" : "s"} — paste here or in Finder`,
      { ms: 1800 },
    );
  };

  const copyText = async (text: string, n: number) => {
    const ok = await run(() => api.clipboardText(text));
    if (ok) toast(n === 1 ? "Path copied" : `${n} paths copied`, { ms: 1600 });
  };

  const paste = async (dest = cwd) => {
    const c = st.current.clip;
    const r = await run<PasteResult>(() => api.clipboardPaste(id, dest, c?.cut ? c.paths : []));
    if (!r) return;
    if (!r.paths.length) return toast("Nothing to paste");
    if (c?.cut) setClip(null);
    refresh();
    if (dest === cwd) selectOnly(r.paths);
    if (r.imported_from_outside.length) {
      const outside = r.imported_from_outside;
      toast(`Added ${outside.length} item${outside.length === 1 ? "" : "s"} from outside the chest`, {
        action: { label: "Move originals to Trash", run: () => run(() => api.trashPaths(outside)) },
      });
    }
  };

  const exportItems = async (paths = [...st.current.selection]) => {
    if (!paths.length) return;
    const dest = await pickFolder("Export decrypted copies to…");
    if (!dest) return;
    await run(() => api.exportItems(id, paths, dest), (r) => `Exported ${r.length} item${r.length === 1 ? "" : "s"} (unencrypted)`);
  };

  const moveTo = async (paths: string[], dest: string, copy: boolean) => {
    const r = await run(() => (copy ? api.copy(id, paths, dest) : api.move(id, paths, dest)));
    if (r) {
      refresh();
      if (dest === cwd) selectOnly(r);
    }
  };

  const lock = async () => {
    await run(() => api.lock(id));
  };

  const sync = () => run(() => api.sync(id), () => "All changes are encrypted");

  const restartTimer = async () => {
    const s = await run(() => api.restartTimer(id));
    if (s) onStatus(s);
  };

  const toggleHidden = async () => {
    if (!status.settings) return;
    const s = await run(() => api.updateSettings(id, { ...status.settings!, show_hidden: !status.settings!.show_hidden }));
    if (s) {
      onStatus(s);
      refresh();
    }
  };

  // ------------------------------------------------------------ mouse: selection, drag, rubber band

  const pendingSingle = useRef<string | null>(null);
  const dragStart = useRef<{ x: number; y: number; path: string } | null>(null);
  const rubberBase = useRef<{ base: Set<string>; x0: number; y0: number } | null>(null);

  const onItemMouseDown = (e: React.MouseEvent, item: FileItem) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    if (renaming === item.path) return;
    contentRef.current?.focus({ preventScroll: true });
    const p = item.path;
    const sel = st.current.selection;
    if (e.metaKey) {
      const next = new Set(sel);
      if (next.has(p)) next.delete(p);
      else next.add(p);
      setSelection(next);
      anchor.current = p;
      lead.current = p;
    } else if (e.shiftKey && anchor.current) {
      const a = order.indexOf(anchor.current);
      const b = order.indexOf(p);
      if (a >= 0 && b >= 0) {
        const [lo, hi] = a < b ? [a, b] : [b, a];
        setSelection(new Set(order.slice(lo, hi + 1)));
        lead.current = p;
      }
    } else if (!sel.has(p)) {
      selectOnly([p]);
    } else {
      pendingSingle.current = p;
      lead.current = p;
    }
    dragStart.current = { x: e.clientX, y: e.clientY, path: p };
  };

  const onContentMouseDown = (e: React.MouseEvent) => {
    if (e.button !== 0 || !contentRef.current) return;
    if ((e.target as HTMLElement).closest(".list-head, .empty-folder .actions")) return;
    contentRef.current.focus({ preventScroll: true });
    if (renaming) setRenaming(null);
    const r = contentRef.current.getBoundingClientRect();
    const x0 = e.clientX - r.left + contentRef.current.scrollLeft;
    const y0 = e.clientY - r.top + contentRef.current.scrollTop;
    const base = e.metaKey || e.shiftKey ? new Set(selection) : new Set<string>();
    if (!e.metaKey && !e.shiftKey) setSelection(new Set());
    rubberBase.current = { base, x0, y0 };
  };

  const dropTargetAt = useCallback((x: number, y: number, dragged: string[] | null): string | null => {
    const el = document.elementFromPoint(x, y) as HTMLElement | null;
    const t = el?.closest<HTMLElement>("[data-drop]");
    if (!t) return null;
    const target = t.dataset.drop ?? "";
    if (dragged) {
      if (dragged.some((d) => target === d || target.startsWith(d + "/"))) return null;
      if (dragged.every((d) => parentPath(d) === target)) return null;
    }
    return target;
  }, []);

  useEffect(() => {
    const move = (e: MouseEvent) => {
      // Rubber band selection
      const rb = rubberBase.current;
      if (rb && contentRef.current) {
        const c = contentRef.current;
        const r = c.getBoundingClientRect();
        const x1 = e.clientX - r.left + c.scrollLeft;
        const y1 = e.clientY - r.top + c.scrollTop;
        if (Math.abs(x1 - rb.x0) + Math.abs(y1 - rb.y0) < 4) return;
        const rect = { x0: rb.x0, y0: rb.y0, x1, y1 };
        setRubber(rect);
        const L = Math.min(rect.x0, x1) - c.scrollLeft + r.left, R = Math.max(rect.x0, x1) - c.scrollLeft + r.left;
        const T = Math.min(rect.y0, y1) - c.scrollTop + r.top, B = Math.max(rect.y0, y1) - c.scrollTop + r.top;
        const next = new Set(rb.base);
        c.querySelectorAll<HTMLElement>("[data-path]").forEach((el) => {
          const b = el.getBoundingClientRect();
          if (b.right > L && b.left < R && b.bottom > T && b.top < B) next.add(el.dataset.path!);
        });
        setSelection(next);
        // Auto-scroll
        if (e.clientY > r.bottom - 20) c.scrollTop += 12;
        else if (e.clientY < r.top + 20) c.scrollTop -= 12;
        return;
      }
      // Item drag
      const ds = dragStart.current;
      if (!ds || e.buttons !== 1) return;
      const cur = st.current.drag;
      if (!cur) {
        if (Math.hypot(e.clientX - ds.x, e.clientY - ds.y) < 5) return;
        const sel = st.current.selection;
        const paths = sel.has(ds.path) ? st.current.order.filter((p) => sel.has(p)) : [ds.path];
        pendingSingle.current = null;
        setDrag({ paths, x: e.clientX, y: e.clientY, copy: e.altKey });
        return;
      }
      setDrag({ ...cur, x: e.clientX, y: e.clientY, copy: e.altKey });
      setDropTarget(dropTargetAt(e.clientX, e.clientY, cur.paths));
    };
    const up = (e: MouseEvent) => {
      if (rubberBase.current) {
        rubberBase.current = null;
        setRubber(null);
      }
      const d = st.current.drag;
      if (d) {
        const target = dropTargetAt(e.clientX, e.clientY, d.paths);
        setDrag(null);
        setDropTarget(null);
        if (target !== null) moveTo(d.paths, target, e.altKey);
      } else if (pendingSingle.current) {
        selectOnly([pendingSingle.current]);
      }
      pendingSingle.current = null;
      dragStart.current = null;
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
    return () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
  }); // re-bind each render to capture fresh closures

  // External drops from Finder
  useEffect(
    () =>
      onFileDrop((e) => {
        if (e.type === "enter" || e.type === "over") {
          setExtDrop(true);
          if (e.position) setDropTarget(dropTargetAt(e.position.x, e.position.y, null));
        } else if (e.type === "leave") {
          setExtDrop(false);
          setDropTarget(null);
        } else if (e.type === "drop") {
          const target = e.position ? dropTargetAt(e.position.x, e.position.y, null) : null;
          setExtDrop(false);
          setDropTarget(null);
          if (e.paths?.length) doImport(e.paths, target ?? st.current.cwd);
        }
      }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [id],
  );

  // ------------------------------------------------------------ keyboard

  const moveSelection = (delta: number, extend: boolean) => {
    const o = st.current.order;
    if (!o.length) return;
    const cur = lead.current && o.includes(lead.current) ? o.indexOf(lead.current) : delta > 0 ? -1 : o.length;
    const ni = Math.max(0, Math.min(o.length - 1, cur + delta));
    const p = o[ni];
    if (extend && anchor.current) {
      const a = o.indexOf(anchor.current);
      const [lo, hi] = a < ni ? [a, ni] : [ni, a];
      setSelection(new Set(o.slice(lo, hi + 1)));
      lead.current = p;
    } else {
      selectOnly([p]);
    }
    requestAnimationFrame(() => {
      contentRef.current?.querySelector(`[data-path="${CSS.escape(p)}"]`)?.scrollIntoView({ block: "nearest" });
    });
  };

  const gridColumns = () => {
    const g = contentRef.current?.querySelector<HTMLElement>(".grid");
    if (!g) return 1;
    return getComputedStyle(g).gridTemplateColumns.split(" ").filter(Boolean).length || 1;
  };

  const handleMenuCommand = (cmd: string) => {
    switch (cmd) {
      case "new_folder": return newFolder();
      case "import": return importFiles();
      case "lock": return lock();
      case "view_grid": return setView("grid");
      case "view_list": return setView("list");
      case "toggle_inspector": return setShowInspector((v) => !v);
      case "toggle_sidebar": return setShowSidebar((v) => !v);
      case "toggle_hidden": return toggleHidden();
    }
  };
  const menuCmdRef = useRef(handleMenuCommand);
  menuCmdRef.current = handleMenuCommand;
  useEffect(() => on<string>("menu", (cmd) => menuCmdRef.current(cmd)), []);

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      const s = st.current;
      if (s.preview || s.confirm || s.settingsOpen || s.menu) return;
      if (isEditable(e.target)) {
        if (e.key === "Escape" && e.target === searchRef.current) {
          setQuery("");
          contentRef.current?.focus();
        }
        if ((e.key === "ArrowDown" || e.key === "Enter") && e.target === searchRef.current && s.order.length) {
          e.preventDefault();
          contentRef.current?.focus();
          selectOnly([s.order[0]]);
        }
        return;
      }
      const cmd = e.metaKey;
      const k = e.key;
      const sel = s.order.filter((p) => s.selection.has(p));
      const single = sel.length === 1 ? s.byPath.get(sel[0]) : undefined;

      // Shortcuts provided by the native menu in the app; handled here only in the browser.
      if (!isTauri && cmd) {
        if (e.shiftKey && k.toLowerCase() === "n") { e.preventDefault(); return newFolder(); }
        if (k === "l") { e.preventDefault(); return lock(); }
        if (k === "1") { e.preventDefault(); return setView("grid"); }
        if (k === "2") { e.preventDefault(); return setView("list"); }
      }

      if (cmd && k === "a") { e.preventDefault(); setSelection(new Set(s.order)); return; }
      if (cmd && k === "c") { e.preventDefault(); copyToClipboard(false, sel); return; }
      if (cmd && k === "x") { e.preventDefault(); copyToClipboard(true, sel); return; }
      if (cmd && k === "v") { e.preventDefault(); paste(); return; }
      if (cmd && k === "d") { e.preventDefault(); duplicate(sel); return; }
      if (cmd && k === "f") { e.preventDefault(); searchRef.current?.focus(); searchRef.current?.select(); return; }
      if (cmd && k === "i") { e.preventDefault(); setShowInspector((v) => !v); return; }
      if (cmd && (k === "[" )) { e.preventDefault(); goBack(); return; }
      if (cmd && (k === "]")) { e.preventDefault(); goFwd(); return; }
      if (cmd && k === "Backspace") { e.preventDefault(); deleteItems(sel); return; }
      if (cmd && k === "ArrowUp") { e.preventDefault(); goUp(); return; }
      if (cmd && (k === "ArrowDown" || k === "o")) { e.preventDefault(); sel.forEach((p) => openItem(s.byPath.get(p)!)); return; }
      if (cmd) return;

      if (k === "Enter" && single) { e.preventDefault(); setRenaming(single.path); return; }
      if (k === " " ) {
        e.preventDefault();
        const f = sel.map((p) => s.byPath.get(p)!).find((i) => !i.is_dir);
        if (f) setPreview(f.path);
        else if (single?.is_dir) navigate(single.path);
        return;
      }
      if (k === "Escape") { setSelection(new Set()); setClip((c) => (c?.cut ? null : c)); return; }
      if (k === "Backspace" || k === "Delete") { if (sel.length) { e.preventDefault(); deleteItems(sel); } return; }
      const cols = s.view === "grid" ? gridColumns() : 1;
      if (k === "ArrowDown") { e.preventDefault(); moveSelection(cols, e.shiftKey); return; }
      if (k === "ArrowUp") { e.preventDefault(); moveSelection(-cols, e.shiftKey); return; }
      if (k === "ArrowRight") {
        e.preventDefault();
        if (s.view === "grid") moveSelection(1, e.shiftKey);
        else if (single?.is_dir && !expanded.has(single.path)) toggleExpand(single);
        return;
      }
      if (k === "ArrowLeft") {
        e.preventDefault();
        if (s.view === "grid") moveSelection(-1, e.shiftKey);
        else if (single?.is_dir && expanded.has(single.path)) toggleExpand(single);
        else if (single && parentPath(single.path) !== s.cwd && s.byPath.has(parentPath(single.path))) selectOnly([parentPath(single.path)]);
        return;
      }
      if (k === "Home") { e.preventDefault(); moveSelection(-1e9, e.shiftKey); return; }
      if (k === "End") { e.preventDefault(); moveSelection(1e9, e.shiftKey); return; }
      // Type-to-select
      if (k.length === 1 && !e.ctrlKey && !e.altKey) {
        const nowT = Date.now();
        const buf = nowT - typeBuf.current.t > 900 ? k : typeBuf.current.s + k;
        typeBuf.current = { s: buf, t: nowT };
        const low = buf.toLowerCase();
        const hit = s.order.find((p) => s.byPath.get(p)!.name.toLowerCase().startsWith(low));
        if (hit) {
          selectOnly([hit]);
          contentRef.current?.querySelector(`[data-path="${CSS.escape(hit)}"]`)?.scrollIntoView({ block: "nearest" });
        }
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });

  // ------------------------------------------------------------ context menus

  const itemMenu = (target: FileItem[]): MenuEntry[] => {
    const paths = target.map((t) => t.path);
    const one = target.length === 1 ? target[0] : null;
    const files = target.filter((t) => !t.is_dir);
    return [
      { label: "Open", icon: <ExternalLink size={14} />, shortcut: "⌘O", onClick: () => target.forEach(openItem) },
      { label: "Open With", icon: <AppWindow size={14} />, submenu: openWithEntries(id, target, run) },
      ...(files.length ? [{ label: "Preview", icon: <Eye size={14} />, shortcut: "Space", onClick: () => setPreview(files[0].path) }] : []),
      { label: "Quick Look", icon: <ScanEye size={14} />, onClick: () => run(() => api.quicklook(id, paths)) },
      ...(results && one ? [{ label: "Show Enclosing Folder", icon: <FolderSearch size={14} />, onClick: () => { const p = parentPath(one.path); navigate(p); setTimeout(() => selectOnly([one.path]), 120); } }] : []),
      { label: "Show in Finder", icon: <FolderOpen size={14} />, onClick: () => run(() => api.revealItem(id, paths[0])) },
      { label: "Copy Absolute Path", icon: <Link2 size={14} />, onClick: () => copyText(target.map((t) => t.abs).join("\n"), target.length) },
      { label: "Copy Relative Path", icon: <Link2 size={14} />, onClick: () => copyText(target.map((t) => t.path).join("\n"), target.length) },
      { sep: true },
      ...(one ? [{ label: "Rename", icon: <Pencil size={14} />, shortcut: "↩", onClick: () => setRenaming(one.path) }] : []),
      { label: "Duplicate", icon: <CopyPlus size={14} />, shortcut: "⌘D", onClick: () => duplicate(paths) },
      { label: "Copy", icon: <Copy size={14} />, shortcut: "⌘C", onClick: () => copyToClipboard(false, paths) },
      { label: "Cut", icon: <Scissors size={14} />, shortcut: "⌘X", onClick: () => copyToClipboard(true, paths) },
      ...(one?.is_dir ? [{ label: "Paste Into Folder", icon: <ClipboardPaste size={14} />, onClick: () => paste(one.path) }] : []),
      { sep: true },
      { label: "Export Decrypted Copy…", icon: <Share size={14} />, onClick: () => exportItems(paths) },
      ...(one?.is_dir ? [{ label: "New Folder Inside", icon: <FolderPlus size={14} />, onClick: () => newFolder(one.path).then(() => refresh()) }] : []),
      { sep: true },
      { label: target.length > 1 ? `Delete ${target.length} Items` : "Delete", icon: <Trash2 size={14} />, shortcut: "⌘⌫", danger: true, onClick: () => deleteItems(paths) },
    ];
  };

  const backgroundMenu = (): MenuEntry[] => [
    { label: "New Folder", icon: <FolderPlus size={14} />, shortcut: "⇧⌘N", onClick: () => newFolder() },
    { label: "New Text File", icon: <FilePlus2 size={14} />, onClick: newFile },
    { label: "Add Files…", icon: <Upload size={14} />, onClick: () => importFiles() },
    { label: "Paste", icon: <ClipboardPaste size={14} />, shortcut: "⌘V", onClick: () => paste() },
    { sep: true },
    { label: "Icons", checked: view === "grid", icon: <LayoutGrid size={14} />, onClick: () => setView("grid") },
    { label: "List", checked: view === "list", icon: <List size={14} />, onClick: () => setView("list") },
    { sep: true },
    { header: true, label: "Sort by" },
    ...(["name", "modified", "size", "kind"] as SortKey[]).map((k) => ({
      label: { name: "Name", modified: "Date Modified", size: "Size", kind: "Kind" }[k],
      checked: sort.key === k,
      onClick: () => setSort({ key: k, dir: sort.key === k ? ((-sort.dir) as 1 | -1) : k === "name" || k === "kind" ? 1 : -1 }),
    })),
    { sep: true },
    { label: status.settings?.show_hidden ? "Hide Hidden Files" : "Show Hidden Files", icon: <EyeOff size={14} />, onClick: toggleHidden },
    { label: "Open in Finder", icon: <FolderOpen size={14} />, onClick: () => run(() => (cwd ? api.openItem(id, cwd) : api.revealItem(id, ""))) },
  ];

  const onItemContextMenu = (e: React.MouseEvent, item: FileItem) => {
    e.preventDefault();
    e.stopPropagation();
    let target: FileItem[];
    if (selection.has(item.path)) target = selectedItems;
    else {
      selectOnly([item.path]);
      target = [item];
    }
    setMenu({ x: e.clientX, y: e.clientY, items: itemMenu(target) });
  };

  const onBackgroundContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    setSelection(new Set());
    setMenu({ x: e.clientX, y: e.clientY, items: backgroundMenu() });
  };

  const onTreeContextMenu = (e: React.MouseEvent, path: string) => {
    e.preventDefault();
    e.stopPropagation();
    setMenu({
      x: e.clientX, y: e.clientY,
      items: [
        { label: "Open", icon: <FolderOpen size={14} />, onClick: () => navigate(path) },
        { label: "New Folder Inside", icon: <FolderPlus size={14} />, onClick: () => newFolder(path).then(refresh) },
        { label: "Paste Into Folder", icon: <ClipboardPaste size={14} />, onClick: () => paste(path) },
        { label: "Open in Finder", icon: <ExternalLink size={14} />, onClick: () => run(() => (path ? api.openItem(id, path) : api.revealItem(id, ""))) },
      ],
    });
  };

  // ------------------------------------------------------------ render

  const crumbs = useMemo(() => {
    const parts = cwd ? cwd.split("/") : [];
    return [{ name: status.name, path: "" }, ...parts.map((p, i) => ({ name: p, path: parts.slice(0, i + 1).join("/") }))];
  }, [cwd, status.name]);

  const remaining = status.auto_lock_at ? status.auto_lock_at - now : null;
  const warn = remaining != null && remaining <= 60000 && remaining > 0;
  const selSize = selectedItems.reduce((a, b) => a + (b.is_dir ? 0 : b.size), 0);
  const title = results ? `Search “${query}”` : crumbs[crumbs.length - 1].name;
  const lockingPct = progress && progress.phase === "encrypting" && progress.total_bytes > 0 ? (progress.done_bytes / progress.total_bytes) * 100 : null;

  return (
    <div className="explorer">
      {showSidebar && (
        <Sidebar
          status={status}
          cwd={results ? "\u0000" : cwd}
          token={treeToken}
          dropTarget={dropTarget}
          now={now}
          onNavigate={navigate}
          onTreeContextMenu={onTreeContextMenu}
          onNewFolder={() => newFolder()}
          onNewFile={newFile}
          onImport={() => importFiles()}
          onOpenFinder={() => run(() => (cwd ? api.openItem(id, cwd) : api.revealItem(id, "")))}
          onLock={lock}
          onSettings={() => setSettingsOpen(true)}
          onRestartTimer={restartTimer}
          onSync={sync}
        />
      )}
      <div className="main">
        <div className={clsx("toolbar", !showSidebar && "no-sidebar")} data-tauri-drag-region>
          <div className="nav">
            <button className="icon-btn" title="Show/hide sidebar" onClick={() => setShowSidebar((v) => !v)}><PanelLeft size={16} /></button>
            <button className="icon-btn" title="Back (⌘[)" disabled={!back.length} onClick={goBack}><ChevronLeft size={18} /></button>
            <button className="icon-btn" title="Forward (⌘])" disabled={!fwd.length} onClick={goFwd}><ChevronRight size={18} /></button>
          </div>
          <div className="title-area" data-tauri-drag-region>
            {results ? <Search size={16} color="var(--accent)" /> : cwd ? <FolderIcon size={20} /> : <img src="/doc-icon.png" width={20} height={20} alt="" draggable={false} />}
            <span className="folder-title" data-tauri-drag-region>{title}</span>
          </div>
          <div className="segmented" title="View">
            <button className={clsx(view === "grid" && "on")} onClick={() => setView("grid")} title="Icons (⌘1)"><LayoutGrid size={14} /></button>
            <button className={clsx(view === "list" && "on")} onClick={() => setView("list")} title="List (⌘2)"><List size={14} /></button>
          </div>
          <button
            className="icon-btn"
            title="Sort"
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              setMenu({
                x: r.left, y: r.bottom + 6,
                items: [
                  { header: true, label: "Sort by" },
                  ...(["name", "modified", "size", "kind"] as SortKey[]).map((k) => ({
                    label: { name: "Name", modified: "Date Modified", size: "Size", kind: "Kind" }[k],
                    checked: sort.key === k,
                    onClick: () => setSort({ key: k, dir: sort.key === k ? ((-sort.dir) as 1 | -1) : k === "name" || k === "kind" ? 1 : -1 }),
                  })),
                  { sep: true },
                  { label: "Ascending", checked: sort.dir === 1, onClick: () => setSort({ ...sort, dir: 1 }) },
                  { label: "Descending", checked: sort.dir === -1, onClick: () => setSort({ ...sort, dir: -1 }) },
                  ...(view === "grid" ? [
                    { sep: true } as MenuEntry,
                    { header: true, label: "Icon size" } as MenuEntry,
                    ...[[88, "Small"], [108, "Medium"], [140, "Large"]].map(([v, l]) => ({ label: l as string, checked: tile === v, onClick: () => setTile(v as number) })),
                  ] : []),
                ],
              });
            }}
          >
            <ArrowDownUp size={15} />
          </button>
          <button
            className="icon-btn"
            title="New…"
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              setMenu({
                x: r.left, y: r.bottom + 6,
                items: [
                  { label: "New Folder", icon: <FolderPlus size={14} />, shortcut: "⇧⌘N", onClick: () => newFolder() },
                  { label: "New Text File", icon: <FilePlus2 size={14} />, onClick: newFile },
                  { sep: true },
                  { label: "Add Files…", icon: <Upload size={14} />, onClick: () => importFiles() },
                  { label: "Add a Folder…", icon: <FolderInput size={14} />, onClick: async () => { const f = await pickFolder("Add a folder to the chest"); if (f) doImport([f], cwd); } },
                ],
              });
            }}
          >
            <Plus size={17} />
          </button>
          <button className={clsx("icon-btn", showInspector && "active")} title="Inspector (⌘I)" onClick={() => setShowInspector((v) => !v)}><PanelRight size={16} /></button>
          <div className="sep" />
          <div className="search">
            <Search size={14} />
            <input ref={searchRef} placeholder={cwd ? `Search in ${crumbs[crumbs.length - 1].name}` : "Search chest"} value={query} onChange={(e) => setQuery(e.target.value)} spellCheck={false} />
            {query && <button className="clear" onClick={() => setQuery("")}><X size={10} strokeWidth={3} /></button>}
          </div>
          <button className={clsx("lock-btn", warn && "warn")} onClick={lock} title="Lock chest (⌘L)">
            <Lock size={14} /> Lock
            {remaining != null && <span className="count">{formatCountdown(remaining)}</span>}
          </button>
          <button className="icon-btn" title="Chest settings" onClick={() => setSettingsOpen(true)}><Settings2 size={16} /></button>
        </div>

        {warn && (
          <div className="lock-warning">
            <Timer size={16} /> Locking in {formatCountdown(remaining!)}
            <button onClick={restartTimer}>Keep Unlocked</button>
            <button onClick={lock}>Lock Now</button>
          </div>
        )}

        <div className="content-row">
          <div className="main" style={{ minWidth: 0 }}>
            {results && (
              <div className="search-banner">
                <Search size={13} /> {results.length} result{results.length === 1 ? "" : "s"} for <b>“{query}”</b> in {cwd ? crumbs[crumbs.length - 1].name : "the whole chest"}
                <span className="spacer" />
                <button className="link" onClick={() => setQuery("")}>Clear</button>
              </div>
            )}
            <div
              ref={contentRef}
              className={clsx("content", extDrop && dropTarget === cwd && "drop-target", drag && dropTarget === cwd && "drop-target")}
              tabIndex={0}
              data-drop={results ? undefined : cwd}
              onMouseDown={onContentMouseDown}
              onContextMenu={onBackgroundContextMenu}
            >
              {view === "grid" || results ? (
                view === "grid" ? (
                  <GridView
                    rows={rows} tile={tile} selection={selection} cut={cutSet} renaming={renaming} dropTarget={dropTarget}
                    onItemMouseDown={onItemMouseDown} onItemDoubleClick={openItem} onItemContextMenu={onItemContextMenu} onRename={renameItem}
                    showPath={!!results}
                  />
                ) : (
                  <ListView
                    rows={rows} selection={selection} cut={cutSet} renaming={renaming} dropTarget={dropTarget}
                    onItemMouseDown={onItemMouseDown} onItemDoubleClick={openItem} onItemContextMenu={onItemContextMenu} onRename={renameItem}
                    sort={sort} onSort={(k) => setSort({ key: k, dir: sort.key === k ? ((-sort.dir) as 1 | -1) : 1 })}
                    expanded={expanded} onToggleExpand={toggleExpand} showPath
                  />
                )
              ) : (
                <ListView
                  rows={rows} selection={selection} cut={cutSet} renaming={renaming} dropTarget={dropTarget}
                  onItemMouseDown={onItemMouseDown} onItemDoubleClick={openItem} onItemContextMenu={onItemContextMenu} onRename={renameItem}
                  sort={sort} onSort={(k) => setSort({ key: k, dir: sort.key === k ? ((-sort.dir) as 1 | -1) : 1 })}
                  expanded={expanded} onToggleExpand={toggleExpand}
                />
              )}
              {loaded && rows.length === 0 && (
                <div className="empty-folder">
                  {results ? (
                    <>
                      <div className="ef-icon"><Search size={30} /></div>
                      <b>No results</b>
                      <span>Nothing matches “{query}”.</span>
                    </>
                  ) : (
                    <>
                      <div className="ef-icon"><Upload size={30} /></div>
                      <b>{cwd ? "This folder is empty" : "Your chest is empty"}</b>
                      <span>Drag files here from Finder, or paste with ⌘V. They'll be encrypted when the chest locks.</span>
                      <div className="actions">
                        <button className="btn primary" onClick={() => importFiles()}><Upload size={14} /> Add Files…</button>
                        <button className="btn" onClick={() => newFolder()}><FolderPlus size={14} /> New Folder</button>
                      </div>
                    </>
                  )}
                </div>
              )}
              {rubber && (
                <div
                  className="rubber"
                  style={{
                    left: Math.min(rubber.x0, rubber.x1), top: Math.min(rubber.y0, rubber.y1),
                    width: Math.abs(rubber.x1 - rubber.x0), height: Math.abs(rubber.y1 - rubber.y0),
                  }}
                />
              )}
            </div>
            <div className="pathbar">
              {crumbs.map((c, i) => (
                <span key={c.path} style={{ display: "contents" }}>
                  {i > 0 && <ChevronRight size={11} className="crumb-sep" />}
                  <button
                    className={clsx("crumb", i === crumbs.length - 1 && !results && "current", dropTarget === c.path && (drag || extDrop) && "drop")}
                    data-drop={c.path}
                    onClick={() => navigate(c.path)}
                    onContextMenu={(e) => onTreeContextMenu(e, c.path)}
                  >
                    {i === 0 ? <img src="/doc-icon.png" width={14} height={14} alt="" /> : <FolderIcon size={14} />}
                    <span>{c.name}</span>
                  </button>
                </span>
              ))}
              <div className="stats">
                <span>
                  {selection.size > 0
                    ? `${selection.size} of ${rows.length} selected${selSize ? ` · ${formatBytes(selSize)}` : ""}`
                    : `${rows.length} item${rows.length === 1 ? "" : "s"}`}
                </span>
                <span className="saving" title="Changes are encrypted in the background">
                  {status.state === "syncing" ? <><span className="spinner" style={{ width: 10, height: 10 }} /> Encrypting…</> : <><Check size={11} /> Saved {relativeTime(status.last_sync)}</>}
                </span>
              </div>
            </div>
          </div>
          {showInspector && (
            <Inspector
              id={id}
              selected={selectedItems}
              folder={results || !folderItem ? null : folderItem.path === "" ? { ...folderItem, name: status.name } : folderItem}
              onOpen={openItem}
              onPreview={(i) => setPreview(i.path)}
              onReveal={(i) => run(() => (i.path ? api.revealItem(id, i.path) : api.revealItem(id, "")))}
            />
          )}
        </div>

        {status.state === "locking" && (
          <div className="busy-overlay">
            <div className="busy-card">
              <div className="bi"><Lock size={26} /></div>
              <b style={{ fontSize: 15 }}>Locking “{status.name}”…</b>
              <div className={clsx("progress", lockingPct == null && "indeterminate")}><div style={{ width: `${lockingPct ?? 0}%` }} /></div>
              <span className="muted">
                {progress && progress.phase === "encrypting" && progress.total_items > 0
                  ? `Encrypting ${progress.done_items} of ${progress.total_items} changed files`
                  : "Encrypting changes and removing the unlocked copy"}
              </span>
            </div>
          </div>
        )}
      </div>

      {drag && (
        <div className="drag-ghost" style={{ left: drag.x, top: drag.y }}>
          {(() => {
            const first = byPath.get(drag.paths[0]);
            return first ? <ItemIcon item={first} size={26} /> : null;
          })()}
          <span>{drag.paths.length === 1 ? baseName(drag.paths[0]) : `${drag.paths.length} items`}</span>
          {drag.paths.length > 1 && <span className="n">{drag.paths.length}</span>}
          <span className="mode">{dropTarget !== null ? (drag.copy ? "Copy" : "Move") : ""}</span>
        </div>
      )}
      {menu && <ContextMenu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
      {preview && (
        <PreviewModal
          id={id}
          items={previewList}
          path={preview}
          onClose={() => {
            setPreview(null);
            contentRef.current?.focus();
          }}
          onChange={(p) => {
            setPreview(p);
            selectOnly([p]);
          }}
        />
      )}
      {confirm && (
        <ConfirmDialog
          opts={confirm.opts}
          onDone={(ok) => {
            confirm.resolve(ok);
            setConfirm(null);
          }}
        />
      )}
      {settingsOpen && status.settings && (
        <SettingsDialog
          status={status}
          onClose={() => setSettingsOpen(false)}
          onRemoved={() => {
            setSettingsOpen(false);
            api.showLibrary();
            closeWindow();
          }}
        />
      )}
    </div>
  );
}
