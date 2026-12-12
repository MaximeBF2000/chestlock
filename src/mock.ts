// In-browser mock of the Rust backend, used only for UI development/testing
// outside of Tauri. Password for every demo chest: "demo".
import type { ChestSettings, ChestStatus, FileItem } from "./types";

type Node = { name: string; dir: boolean; size: number; modified: number; created: number; children?: Map<string, Node> };

const listeners = new Map<string, Set<(p: unknown) => void>>();
export function mockListen(ev: string, cb: (p: unknown) => void) {
  if (!listeners.has(ev)) listeners.set(ev, new Set());
  listeners.get(ev)!.add(cb);
  return () => listeners.get(ev)!.delete(cb);
}
function emit(ev: string, p: unknown) {
  listeners.get(ev)?.forEach((cb) => cb(p));
}

const now = Date.now();
const day = 86400000;
function dir(name: string, children: Node[], age = 3): Node {
  return { name, dir: true, size: 0, modified: now - age * day, created: now - 40 * day, children: new Map(children.map((c) => [c.name, c])) };
}
function file(name: string, size: number, age = 1): Node {
  return { name, dir: false, size, modified: now - age * day - Math.random() * day, created: now - 60 * day };
}

function demoTree(): Node {
  return dir("", [
    dir("Finance", [
      dir("2025", [file("Bank statement - Jan.pdf", 245_000), file("Bank statement - Feb.pdf", 251_000), file("Invoices.xlsx", 88_000)]),
      dir("2026", [file("Tax return 2026.pdf", 1_240_000, 0.2), file("Budget.numbers", 412_000, 0.1)]),
      file("Accounts.csv", 12_400, 4),
    ]),
    dir("Photos", [
      file("Passport scan.jpg", 2_400_000, 30), file("Family - Lisbon.heic", 3_100_000, 12), file("Beach sunset.png", 5_800_000, 9),
      file("Wedding.jpg", 4_200_000, 120), file("ID card front.png", 1_100_000, 30), file("Mountains.webp", 980_000, 2),
    ], 2),
    dir("Legal", [file("Lease agreement.pdf", 980_000, 50), file("Will - draft.docx", 54_000, 8), file("NDA - Acme.pdf", 320_000, 15)]),
    dir("Keys", [file("id_ed25519.pem", 411, 90), file("recovery-codes.txt", 1_024, 20), file("vault.kdbx", 64_000, 3)], 5),
    file("Notes.md", 4_812, 0.05),
    file("Passwords backup.txt", 2_301, 1),
    file("Project plan.key", 8_400_000, 6),
    file("Interview.mp3", 18_400_000, 14),
    file("Screen recording.mov", 142_000_000, 2),
    file("Archive 2019.zip", 562_000_000, 300),
  ]);
}

const defaultSettings = (): ChestSettings => ({
  auto_lock_secs: 900, close_behavior: { mode: "delay", secs: 300 }, lock_on_sleep: true, lock_on_screen_lock: true, show_hidden: false,
});

interface MockChest { id: string; path: string; tree: Node | null; settings: ChestSettings; unlocked_at: number | null; hint: string | null; last_opened: number; last_sync: number | null }
const chests: MockChest[] = [
  { id: "a1", path: "/Users/demo/Documents/Personal Vault.chest", tree: demoTree(), settings: defaultSettings(), unlocked_at: null, hint: "favorite city + year", last_opened: now - 3600_000, last_sync: null },
  { id: "b2", path: "/Users/demo/Desktop/Client Work.chest", tree: null, settings: { ...defaultSettings(), auto_lock_secs: null }, unlocked_at: null, hint: null, last_opened: now - 2 * day, last_sync: null },
  { id: "c3", path: "/Volumes/Backup/Old Photos.chest", tree: null, settings: defaultSettings(), unlocked_at: null, hint: null, last_opened: now - 20 * day, last_sync: null },
];
let missing = new Set(["c3"]);

function chest(id: string) {
  const c = chests.find((c) => c.id === id);
  if (!c) throw { code: "not_found", message: "Unknown chest" };
  return c;
}
function wsOf(c: MockChest) {
  return `/Users/demo/Library/Application Support/com.chestlock.app/Unlocked.noindex/${c.id}/${nameOf(c.path)}`;
}
function nameOf(p: string) {
  return p.slice(p.lastIndexOf("/") + 1).replace(/\.chest$/, "");
}
function status(c: MockChest): ChestStatus {
  const unlocked = !!c.unlocked_at && !!c.tree;
  const files = c.tree ? countFiles(c.tree) : null;
  return {
    id: c.id, name: nameOf(c.path), path: c.path, exists: !missing.has(c.id),
    state: unlocked ? "unlocked" : "locked", workspace: unlocked ? wsOf(c) : null,
    unlocked_at: c.unlocked_at, auto_lock_at: unlocked && c.settings.auto_lock_secs ? c.unlocked_at! + c.settings.auto_lock_secs * 1000 : null,
    grace_lock_at: null, window_open: true, settings: unlocked ? c.settings : null, recovered: false, needs_recovery: false,
    last_sync: c.last_sync, hint: c.hint, file_count: files?.[0] ?? null, total_size: files?.[1] ?? null, last_opened: Math.floor(c.last_opened / 1000),
  };
}
function countFiles(n: Node): [number, number] {
  if (!n.dir) return [1, n.size];
  let f = 0, s = 0;
  n.children!.forEach((c) => { const [a, b] = countFiles(c); f += a; s += b; });
  return [f, s];
}
function nodeAt(root: Node, rel: string): Node {
  let n = root;
  if (!rel) return n;
  for (const part of rel.split("/")) {
    const next = n.children?.get(part);
    if (!next) throw { code: "not_found", message: "This folder no longer exists" };
    n = next;
  }
  return n;
}
function parentOf(rel: string) { const i = rel.lastIndexOf("/"); return i < 0 ? "" : rel.slice(0, i); }
function baseOf(rel: string) { return rel.slice(rel.lastIndexOf("/") + 1); }
function join(a: string, b: string) { return a ? `${a}/${b}` : b; }
function item(c: MockChest, rel: string, n: Node): FileItem {
  const i = n.name.lastIndexOf(".");
  return {
    name: n.name, path: rel, abs: `${wsOf(c)}/${rel}`, is_dir: n.dir, is_symlink: false, size: n.size, modified: n.modified, created: n.created,
    ext: !n.dir && i > 0 ? n.name.slice(i + 1).toLowerCase() : "", hidden: n.name.startsWith("."), child_count: n.dir ? n.children!.size : null,
  };
}
function unique(d: Node, name: string, suffix?: string) {
  const isDir = false;
  const i = name.lastIndexOf(".");
  const stem = i > 0 && !isDir ? name.slice(0, i) : name;
  const ext = i > 0 ? name.slice(i) : "";
  const base = suffix ? `${stem} ${suffix}` : stem;
  if (!d.children!.has(base + ext)) return base + ext;
  for (let k = 2; ; k++) if (!d.children!.has(`${base} ${k}${ext}`)) return `${base} ${k}${ext}`;
}
function clone(n: Node): Node {
  return { ...n, children: n.children ? new Map([...n.children].map(([k, v]) => [k, clone(v)])) : undefined };
}
function changed(id: string) {
  setTimeout(() => emit("chest-fs-changed", id), 30);
}
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
let mockClipboard: string[] = [];
let mockCool = 0;

export async function mockInvoke(cmd: string, a: Record<string, any>): Promise<unknown> {
  await sleep(15);
  switch (cmd) {
    case "library_list": return chests.map(status);
    case "chest_status": return status(chest(a.id));
    case "open_chest_window": location.hash = `#/chest/${a.id}`; location.reload(); return;
    case "show_library": location.hash = ""; location.reload(); return;
    case "reveal_chest": case "reveal_item": case "open_item": case "quicklook": return;
    case "library_remove": { const i = chests.findIndex((c) => c.id === a.id); chests.splice(i, 1); emit("library-changed", null); return; }
    case "unlock_chest": {
      const c = chest(a.id);
      await sleep(400);
      if (mockCool > Date.now()) throw { code: "cooldown", message: "Too many attempts.", retry_after: Math.ceil((mockCool - Date.now()) / 1000) };
      if (a.password !== "demo") { mockCool = Date.now() + 5000; throw { code: "wrong_password", message: "Wrong password" }; }
      if (!c.tree) c.tree = demoTree();
      const total = 40_000_000;
      for (let i = 0; i <= 10; i++) {
        emit("chest-progress", { id: c.id, phase: "decrypting", done_bytes: (total * i) / 10, total_bytes: total, done_items: i * 3, total_items: 30 });
        await sleep(70);
      }
      c.unlocked_at = Date.now(); c.last_opened = Date.now(); c.last_sync = Date.now();
      emit("chest-status", status(c)); emit("library-changed", null);
      return status(c);
    }
    case "lock_chest": {
      const c = chest(a.id);
      for (let i = 0; i <= 10; i++) {
        emit("chest-progress", { id: c.id, phase: "encrypting", done_bytes: i * 1e6, total_bytes: 1e7, done_items: i, total_items: 10 });
        await sleep(50);
      }
      c.unlocked_at = null;
      emit("chest-status", status(c)); emit("chest-locked", { id: c.id, reason: "manual" }); emit("library-changed", null);
      return;
    }
    case "lock_all": for (const c of chests) c.unlocked_at = null; emit("library-changed", null); return;
    case "sync_chest": { const c = chest(a.id); c.last_sync = Date.now(); emit("chest-status", status(c)); return; }
    case "update_settings": { const c = chest(a.id); c.settings = a.settings; emit("chest-status", status(c)); return status(c); }
    case "restart_timer": { const c = chest(a.id); c.unlocked_at = Date.now(); emit("chest-status", status(c)); return status(c); }
    case "change_password": if (a.old !== "demo") throw { code: "wrong_password", message: "Wrong password" }; return;
    case "remove_protection": return "/Users/demo/Documents/Personal Vault";
    case "inspect_folder": return { name: "Tax Returns", path: a.path, parent: "/Users/demo/Documents", files: 214, folders: 12, size: 734_000_000, allowed: true, reason: null, is_chest: false, dest_exists: false };
    case "create_chest": {
      const total = 734_000_000;
      for (const phase of ["encrypting", "verifying"]) for (let i = 0; i <= 20; i++) {
        emit("chest-progress", { id: a.job, phase, done_bytes: (total * i) / 20, total_bytes: total, done_items: i * 10, total_items: 200 });
        await sleep(60);
      }
      const c: MockChest = { id: Math.random().toString(36).slice(2), path: `${a.parent}/${a.name}.chest`, tree: dir("", []), settings: defaultSettings(), unlocked_at: null, hint: a.hint, last_opened: Date.now(), last_sync: null };
      chests.unshift(c); emit("library-changed", null);
      return status(c);
    }
    case "locate_chest": missing.delete(a.id); return status(chest(a.id));
    case "library_add": return status(chests[0]);
    case "open_chest_path": return chests[0].id;
    case "trash_paths": return;
    case "clipboard_text": return true;
    case "app_info": return { name: "Sublime Text", path: a.path, is_default: false, icon: null };
    case "open_with": return;
  }
  // explorer
  const c = chest(a.id);
  if (!c.tree || !c.unlocked_at) throw { code: "locked", message: "This chest is locked" };
  const root = c.tree;
  switch (cmd) {
    case "list_dir": {
      const n = nodeAt(root, a.path);
      return [...n.children!.values()].filter((x) => c.settings.show_hidden || !x.name.startsWith(".")).map((x) => item(c, join(a.path, x.name), x));
    }
    case "apps_for_item": {
      const n = nodeAt(root, a.path);
      const names = n.dir ? ["Finder", "iTerm", "Visual Studio Code"] : a.path.endsWith(".pdf") ? ["Preview", "Google Chrome", "Pages"] : ["TextEdit", "Visual Studio Code", "Xcode", "Pages"];
      return names.map((name, i) => ({ name, path: `/Applications/${name}.app`, is_default: i === 0, icon: null }));
    }
    case "stat_item": return item(c, a.path, nodeAt(root, a.path));
    case "dir_stats": {
      let size = 0, files = 0, folders = 0;
      const walk = (n: Node, top: boolean) => { if (n.dir) { if (!top) folders++; n.children!.forEach((x) => walk(x, false)); } else { files++; size += n.size; } };
      for (const p of a.paths) walk(nodeAt(root, p), true);
      return { size, files, folders };
    }
    case "create_folder": case "create_file": {
      const d = nodeAt(root, a.parent);
      const name = unique(d, a.name ?? (cmd === "create_folder" ? "untitled folder" : "untitled.txt"));
      d.children!.set(name, cmd === "create_folder" ? dir(name, [], 0) : file(name, 0, 0));
      changed(c.id);
      return join(a.parent, name);
    }
    case "rename_item": {
      const d = nodeAt(root, parentOf(a.path));
      const n = d.children!.get(baseOf(a.path))!;
      if (a.name.includes("/") || !a.name.trim()) throw { code: "invalid", message: "That name isn't valid" };
      if (d.children!.has(a.name) && a.name !== n.name) throw { code: "invalid", message: `An item named “${a.name}” already exists` };
      d.children!.delete(n.name); n.name = a.name; d.children!.set(a.name, n);
      changed(c.id);
      return join(parentOf(a.path), a.name);
    }
    case "delete_items": for (const p of a.paths) nodeAt(root, parentOf(p)).children!.delete(baseOf(p)); changed(c.id); return;
    case "copy_items": case "move_items": case "duplicate_items": {
      const out: string[] = [];
      for (const p of a.paths) {
        const src = nodeAt(root, p);
        const destRel = cmd === "duplicate_items" ? parentOf(p) : a.dest;
        if (cmd === "move_items" && (destRel === p || destRel.startsWith(p + "/"))) throw { code: "invalid", message: `Can't put “${src.name}” inside itself` };
        const d = nodeAt(root, destRel);
        if (cmd === "move_items" && parentOf(p) === destRel) { out.push(p); continue; }
        const name = unique(d, src.name, cmd !== "move_items" && parentOf(p) === destRel ? "copy" : undefined);
        const n = cmd === "move_items" ? src : clone(src);
        if (cmd === "move_items") nodeAt(root, parentOf(p)).children!.delete(src.name);
        n.name = name; d.children!.set(name, n); out.push(join(destRel, name));
      }
      changed(c.id);
      return out;
    }
    case "import_paths": { void a.moveItems;
      const d = nodeAt(root, a.dest);
      const out = a.sources.map((s: string) => { const name = unique(d, baseOf(s)); d.children!.set(name, file(name, 420_000, 0)); return join(a.dest, name); });
      changed(c.id);
      return out;
    }
    case "export_items": return a.paths;
    case "search_items": {
      const q = a.query.toLowerCase(); const out: FileItem[] = [];
      const walk = (n: Node, rel: string) => n.children?.forEach((x) => { const r = join(rel, x.name); if (x.name.toLowerCase().includes(q)) out.push(item(c, r, x)); walk(x, r); });
      walk(nodeAt(root, a.base), a.base);
      return out;
    }
    case "read_text": return { text: "# Notes\n\nThis chest keeps my **important** documents.\n\n- Passport renewal: March\n- Tax deadline: April 15\n- Rotate SSH keys every 6 months\n", truncated: false, binary: false };
    case "clipboard_copy": mockClipboard = a.paths.map((p: string) => `${wsOf(c)}/${p}`); return true;
    case "clipboard_files": return mockClipboard;
    case "clipboard_paste": {
      const ws = wsOf(c) + "/";
      const rels = mockClipboard.filter((p) => p.startsWith(ws)).map((p) => p.slice(ws.length));
      const cut = rels.filter((r) => a.cut.includes(r));
      const copied = rels.filter((r) => !a.cut.includes(r));
      const r1 = cut.length ? await mockInvoke("move_items", { id: a.id, paths: cut, dest: a.dest }) as string[] : [];
      const r2 = copied.length ? await mockInvoke("copy_items", { id: a.id, paths: copied, dest: a.dest }) as string[] : [];
      return { paths: [...r1, ...r2], imported_from_outside: [] };
    }
  }
  throw { code: "invalid", message: `mock: unknown command ${cmd}` };
}
