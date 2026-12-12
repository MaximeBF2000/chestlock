// "Open With" submenu: apps from Launch Services, with the user's recent picks first.
import { createElement } from "react";
import { AppWindow } from "lucide-react";
import { api, pickApp, type AppInfo } from "../api";
import type { MenuEntry } from "../components/ContextMenu";
import type { FileItem } from "../types";

const KEY = "chestlock.openWith.recent";
const MAX_RECENT = 4;

function recent(): AppInfo[] {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "[]") as AppInfo[];
  } catch {
    return [];
  }
}

function remember(app: AppInfo) {
  const list = [{ ...app, is_default: false }, ...recent().filter((a) => a.path !== app.path)].slice(0, 8);
  try {
    localStorage.setItem(KEY, JSON.stringify(list));
  } catch {
    /* storage full: not worth failing over */
  }
}

function icon(app: AppInfo) {
  return app.icon
    ? createElement("img", { className: "app-icon", src: app.icon, alt: "", draggable: false })
    : createElement(AppWindow, { size: 14 });
}

export function openWithEntries(
  chestId: string,
  target: FileItem[],
  run: (f: () => Promise<unknown>) => Promise<unknown>,
): () => Promise<MenuEntry[]> {
  const paths = target.map((t) => t.path);
  const launch = (app: AppInfo) => {
    remember(app);
    void run(() => api.openWith(chestId, paths, app.path));
  };
  return async () => {
    const apps = await api.appsForItem(chestId, paths[0]);
    const byPath = new Map(apps.map((a) => [a.path, a]));
    const def = apps.find((a) => a.is_default);
    // Recent picks (including apps chosen with "Other…") come right after the default.
    const recents = recent()
      .filter((r) => r.path !== def?.path)
      .map((r) => byPath.get(r.path) ?? r)
      .slice(0, MAX_RECENT);
    const shown = new Set([def?.path, ...recents.map((r) => r.path)]);
    const rest = apps.filter((a) => !shown.has(a.path));
    const entry = (a: AppInfo, suffix = ""): MenuEntry => ({ label: a.name + suffix, icon: icon(a), onClick: () => launch(a) });

    const out: MenuEntry[] = [];
    if (def) out.push(entry(def, " (default)"));
    if (recents.length) {
      if (out.length) out.push({ sep: true });
      out.push(...recents.map((a) => entry(a)));
    }
    if (rest.length) {
      if (out.length) out.push({ sep: true });
      out.push(...rest.map((a) => entry(a)));
    }
    if (out.length) out.push({ sep: true });
    out.push({
      label: "Other…",
      onClick: async () => {
        const path = await pickApp();
        if (!path) return;
        const app = await api.appInfo(path);
        launch(app);
      },
    });
    return out;
  };
}
