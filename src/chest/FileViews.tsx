import { ChevronDown, ChevronRight, ChevronUp, CornerUpRight } from "lucide-react";
import { memo, useEffect, useRef, useState } from "react";
import { assetUrl } from "../api";
import { ItemIcon } from "../components/FileIcon";
import type { FileItem } from "../types";
import { clsx, formatBytes, formatDate, kindLabel, kindOf } from "../util";

export interface Row {
  item: FileItem;
  depth: number;
}

export type SortKey = "name" | "modified" | "size" | "kind";
export interface Sort {
  key: SortKey;
  dir: 1 | -1;
}

export interface ViewProps {
  rows: Row[];
  selection: Set<string>;
  cut: Set<string>;
  renaming: string | null;
  dropTarget: string | null;
  onItemMouseDown: (e: React.MouseEvent, item: FileItem) => void;
  onItemDoubleClick: (item: FileItem) => void;
  onItemContextMenu: (e: React.MouseEvent, item: FileItem) => void;
  onRename: (item: FileItem, name: string | null) => void;
  showPath?: boolean;
}

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

export function sortItems(list: FileItem[], sort: Sort): FileItem[] {
  return [...list].sort((a, b) => {
    if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
    let r = 0;
    switch (sort.key) {
      case "name": r = collator.compare(a.name, b.name); break;
      case "modified": r = a.modified - b.modified; break;
      case "size": r = a.size - b.size; break;
      case "kind": r = collator.compare(kindLabel(a), kindLabel(b)); break;
    }
    return r * sort.dir || collator.compare(a.name, b.name);
  });
}

function RenameInput({ item, onDone }: { item: FileItem; onDone: (name: string | null) => void }) {
  const ref = useRef<HTMLInputElement>(null);
  const [v, setV] = useState(item.name);
  const done = useRef(false);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.focus();
    const dot = item.is_dir ? -1 : item.name.lastIndexOf(".");
    el.setSelectionRange(0, dot > 0 ? dot : item.name.length);
  }, [item]);
  const finish = (val: string | null) => {
    if (done.current) return;
    done.current = true;
    onDone(val);
  };
  return (
    <input
      ref={ref}
      className="rename-input"
      value={v}
      spellCheck={false}
      onChange={(e) => setV(e.target.value)}
      onMouseDown={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") finish(v.trim() && v !== item.name ? v.trim() : null);
        if (e.key === "Escape") finish(null);
      }}
      onBlur={() => finish(v.trim() && v !== item.name ? v.trim() : null)}
    />
  );
}

function Thumb({ item, size, className }: { item: FileItem; size: number; className: string }) {
  const [failed, setFailed] = useState(false);
  const k = kindOf(item);
  if (k === "image" && !failed && item.size < 60_000_000 && !["psd", "raw", "cr2", "nef", "dng"].includes(item.ext)) {
    return <img className={className} src={assetUrl(item.abs)} loading="lazy" decoding="async" draggable={false} onError={() => setFailed(true)} alt="" />;
  }
  return <ItemIcon item={item} size={size} />;
}

export const GridView = memo(function GridView(p: ViewProps & { tile: number }) {
  return (
    <div className="grid" style={{ ["--tile" as string]: `${p.tile}px` }}>
      {p.rows.map(({ item }) => {
        const sel = p.selection.has(item.path);
        const art = p.tile - 34;
        return (
          <div
            key={item.path}
            data-path={item.path}
            data-drop={item.is_dir ? item.path : undefined}
            className={clsx("tile", sel && "selected", p.cut.has(item.path) && "cut", p.dropTarget === item.path && "drop")}
            onMouseDown={(e) => p.onItemMouseDown(e, item)}
            onDoubleClick={() => p.onItemDoubleClick(item)}
            onContextMenu={(e) => p.onItemContextMenu(e, item)}
            title={p.showPath ? item.path : undefined}
          >
            <div className="art">
              <Thumb item={item} size={art} className="thumb" />
              {item.is_symlink && <span className="sym"><CornerUpRight size={11} /></span>}
            </div>
            {p.renaming === item.path ? (
              <RenameInput item={item} onDone={(n) => p.onRename(item, n)} />
            ) : (
              <span className="tname">{item.name}</span>
            )}
            {p.showPath ? (
              <span className="tsub search-path">{item.path.includes("/") ? item.path.slice(0, item.path.lastIndexOf("/")) : "Chest root"}</span>
            ) : item.is_dir && item.child_count != null && p.tile >= 100 ? (
              <span className="tsub">{item.child_count} item{item.child_count === 1 ? "" : "s"}</span>
            ) : null}
          </div>
        );
      })}
    </div>
  );
});

export const ListView = memo(function ListView(
  p: ViewProps & {
    sort: Sort;
    onSort: (k: SortKey) => void;
    expanded: Set<string>;
    onToggleExpand: (item: FileItem) => void;
  },
) {
  const cols = "minmax(200px, 1fr) 150px 84px 130px";
  const head = (k: SortKey, label: string, align?: "right") => (
    <div className={p.sort.key === k ? "sorted" : ""} onClick={() => p.onSort(k)} style={align ? { justifyContent: "flex-end" } : undefined}>
      {label}
      {p.sort.key === k && (p.sort.dir === 1 ? <ChevronUp size={12} /> : <ChevronDown size={12} />)}
    </div>
  );
  return (
    <div className="list" style={{ ["--cols" as string]: cols }}>
      <div className="list-head">
        {head("name", "Name")}
        {head("modified", "Date Modified")}
        {head("size", "Size", "right")}
        {head("kind", "Kind")}
      </div>
      {p.rows.map(({ item, depth }) => {
        const sel = p.selection.has(item.path);
        const open = p.expanded.has(item.path);
        return (
          <div
            key={item.path}
            data-path={item.path}
            data-drop={item.is_dir ? item.path : undefined}
            className={clsx("lrow", sel && "selected", p.cut.has(item.path) && "cut", p.dropTarget === item.path && "drop")}
            onMouseDown={(e) => p.onItemMouseDown(e, item)}
            onDoubleClick={() => p.onItemDoubleClick(item)}
            onContextMenu={(e) => p.onItemContextMenu(e, item)}
          >
            <div className="lname" style={{ paddingLeft: 4 + depth * 18 }}>
              {item.is_dir && !p.showPath ? (
                <span
                  className={clsx("twisty", open && "open")}
                  onMouseDown={(e) => {
                    e.stopPropagation();
                    p.onToggleExpand(item);
                  }}
                >
                  <ChevronRight size={12} />
                </span>
              ) : (
                <span className="twisty" />
              )}
              {kindOf(item) === "image" ? <Thumb item={item} size={18} className="mini" /> : <ItemIcon item={item} size={18} />}
              {p.renaming === item.path ? (
                <RenameInput item={item} onDone={(n) => p.onRename(item, n)} />
              ) : (
                <span className="nm">{item.name}</span>
              )}
              {p.showPath && <span className="search-path" style={{ marginLeft: 6 }}>{item.path.includes("/") ? item.path.slice(0, item.path.lastIndexOf("/")) : ""}</span>}
            </div>
            <div>{formatDate(item.modified)}</div>
            <div style={{ textAlign: "right" }}>{item.is_dir ? (item.child_count != null ? `${item.child_count} items` : "--") : formatBytes(item.size)}</div>
            <div>{kindLabel(item)}</div>
          </div>
        );
      })}
    </div>
  );
});
