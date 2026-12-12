import type {
  ChestSettings, ChestStatus, DirStats, FileItem, FolderInfo, PasteResult, Progress, TextPreview,
} from "./types";

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

type Unlisten = () => void;

export async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri) {
    const m = await import("./mock");
    return m.mockInvoke(cmd, args ?? {}) as Promise<T>;
  }
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

export function on<T>(event: string, cb: (payload: T) => void): Unlisten {
  let un: Unlisten | null = null;
  let dead = false;
  (async () => {
    if (!isTauri) {
      const m = await import("./mock");
      un = m.mockListen(event, cb as (p: unknown) => void);
    } else {
      const { listen } = await import("@tauri-apps/api/event");
      un = await listen<T>(event, (e) => cb(e.payload));
    }
    if (dead) un?.();
  })();
  return () => {
    dead = true;
    un?.();
  };
}

export function windowLabel(): string {
  if (!isTauri) {
    const m = location.hash.match(/^#\/chest\/(.+)$/);
    return m ? `chest-${m[1]}` : "main";
  }
  return (window as unknown as { __TAURI_INTERNALS__: { metadata: { currentWindow: { label: string } } } })
    .__TAURI_INTERNALS__.metadata.currentWindow.label;
}

export function assetUrl(abs: string): string {
  if (!isTauri) return mockAsset(abs);
  const internals = (window as unknown as { __TAURI_INTERNALS__: { convertFileSrc: (p: string, proto: string) => string } }).__TAURI_INTERNALS__;
  return internals.convertFileSrc(abs, "asset");
}

function mockAsset(abs: string): string {
  let h = 0;
  for (const c of abs) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  const hue = 200 + (h % 50);
  const hue2 = (hue + 40 + (h % 80)) % 360;
  const svg = `<svg xmlns='http://www.w3.org/2000/svg' width='600' height='400'><defs><linearGradient id='g' x1='0' y1='0' x2='1' y2='1'><stop offset='0' stop-color='hsl(${hue},70%,62%)'/><stop offset='1' stop-color='hsl(${hue2},65%,40%)'/></linearGradient></defs><rect width='600' height='400' fill='url(#g)'/><circle cx='${120 + (h % 300)}' cy='130' r='60' fill='rgba(255,255,255,.35)'/><path d='M0 400 L180 220 L300 330 L420 200 L600 380 L600 400Z' fill='rgba(0,0,0,.25)'/></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

export async function closeWindow() {
  if (!isTauri) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().close();
}

export async function setWindowTitle(title: string) {
  document.title = title;
  if (!isTauri) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().setTitle(title);
}

export async function pickFolder(title: string, defaultPath?: string): Promise<string | null> {
  if (!isTauri) return "/Users/demo/Documents/Tax Returns";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ directory: true, multiple: false, title, defaultPath });
  return typeof r === "string" ? r : null;
}

export async function pickFiles(title: string): Promise<string[]> {
  if (!isTauri) return ["/Users/demo/Downloads/contract.pdf"];
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: true, directory: false, title });
  if (!r) return [];
  return Array.isArray(r) ? r : [r];
}

export async function pickApp(): Promise<string | null> {
  if (!isTauri) return "/Applications/Sublime Text.app";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: false, title: "Choose an Application", defaultPath: "/Applications", filters: [{ name: "Applications", extensions: ["app"] }] });
  return typeof r === "string" ? r : null;
}

export interface AppInfo {
  name: string;
  path: string;
  is_default: boolean;
  icon: string | null;
}

export async function pickChest(): Promise<string | null> {
  if (!isTauri) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: false, title: "Open a Chest", filters: [{ name: "Chestlock Chest", extensions: ["chest"] }] });
  return typeof r === "string" ? r : null;
}

export interface DragDropPayload {
  type: "enter" | "over" | "drop" | "leave";
  paths?: string[];
  position?: { x: number; y: number };
}

export function onFileDrop(cb: (p: DragDropPayload) => void): Unlisten {
  if (!isTauri) return () => {};
  let un: Unlisten | null = null;
  let dead = false;
  (async () => {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    un = await getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload as DragDropPayload;
      const ratio = window.devicePixelRatio || 1;
      cb({ ...p, position: p.position ? { x: p.position.x / ratio, y: p.position.y / ratio } : undefined });
    });
    if (dead) un();
  })();
  return () => {
    dead = true;
    un?.();
  };
}

// ---- typed commands --------------------------------------------------------

export const api = {
  libraryList: () => call<ChestStatus[]>("library_list"),
  libraryAdd: (path: string) => call<ChestStatus>("library_add", { path }),
  libraryRemove: (id: string) => call<void>("library_remove", { id }),
  locateChest: (id: string, path: string) => call<ChestStatus>("locate_chest", { id, path }),
  openChestWindow: (id: string) => call<void>("open_chest_window", { id }),
  openChestPath: (path: string) => call<string>("open_chest_path", { path }),
  showLibrary: () => call<void>("show_library"),
  revealChest: (id: string) => call<void>("reveal_chest", { id }),
  inspectFolder: (path: string) => call<FolderInfo>("inspect_folder", { path }),
  createChest: (a: {
    parent: string; name: string; password: string; hint: string | null; job: string;
    source: string | null; original: "trash" | "delete" | "keep" | null; open: boolean;
  }) => call<ChestStatus>("create_chest", a),
  trashPaths: (paths: string[]) => call<void>("trash_paths", { paths }),

  status: (id: string) => call<ChestStatus>("chest_status", { id }),
  unlock: (id: string, password: string) => call<ChestStatus>("unlock_chest", { id, password }),
  lock: (id: string) => call<void>("lock_chest", { id }),
  lockAll: () => call<void>("lock_all"),
  sync: (id: string) => call<void>("sync_chest", { id }),
  updateSettings: (id: string, settings: ChestSettings) => call<ChestStatus>("update_settings", { id, settings }),
  restartTimer: (id: string) => call<ChestStatus>("restart_timer", { id }),
  changePassword: (id: string, old: string, newPw: string, hint: string | null) =>
    call<void>("change_password", { id, old, new: newPw, hint }),
  removeProtection: (id: string) => call<string>("remove_protection", { id }),

  listDir: (id: string, path: string) => call<FileItem[]>("list_dir", { id, path }),
  stat: (id: string, path: string) => call<FileItem>("stat_item", { id, path }),
  dirStats: (id: string, paths: string[]) => call<DirStats>("dir_stats", { id, paths }),
  createFolder: (id: string, parent: string, name?: string) => call<string>("create_folder", { id, parent, name }),
  createFile: (id: string, parent: string, name?: string) => call<string>("create_file", { id, parent, name }),
  rename: (id: string, path: string, name: string) => call<string>("rename_item", { id, path, name }),
  remove: (id: string, paths: string[]) => call<void>("delete_items", { id, paths }),
  copy: (id: string, paths: string[], dest: string) => call<string[]>("copy_items", { id, paths, dest }),
  move: (id: string, paths: string[], dest: string) => call<string[]>("move_items", { id, paths, dest }),
  duplicate: (id: string, paths: string[]) => call<string[]>("duplicate_items", { id, paths }),
  importPaths: (id: string, sources: string[], dest: string, move = false) =>
    call<string[]>("import_paths", { id, sources, dest, moveItems: move }),
  exportItems: (id: string, paths: string[], dest: string) => call<string[]>("export_items", { id, paths, dest }),
  search: (id: string, base: string, query: string) => call<FileItem[]>("search_items", { id, base, query }),
  readText: (id: string, path: string, max?: number) => call<TextPreview>("read_text", { id, path, max }),
  openItem: (id: string, path: string) => call<void>("open_item", { id, path }),
  revealItem: (id: string, path: string) => call<void>("reveal_item", { id, path }),
  quicklook: (id: string, paths: string[]) => call<void>("quicklook", { id, paths }),
  clipboardCopy: (id: string, paths: string[]) => call<boolean>("clipboard_copy", { id, paths }),
  appsForItem: (id: string, path: string) => call<AppInfo[]>("apps_for_item", { id, path }),
  appInfo: (path: string) => call<AppInfo>("app_info", { path }),
  openWith: (id: string, paths: string[], app: string) => call<void>("open_with", { id, paths, app }),
  clipboardText: (text: string) => call<boolean>("clipboard_text", { text }),
  clipboardFiles: () => call<string[]>("clipboard_files"),
  clipboardPaste: (id: string, dest: string, cut: string[]) => call<PasteResult>("clipboard_paste", { id, dest, cut }),
};

export type { Progress };
