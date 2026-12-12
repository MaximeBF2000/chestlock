import { ChevronLeft, ChevronRight, ExternalLink, ScanEye, X } from "lucide-react";
import { useEffect, useState } from "react";
import { api, assetUrl } from "../api";
import { ItemIcon } from "../components/FileIcon";
import type { FileItem } from "../types";
import { canPreviewInline, formatBytes, kindLabel, kindOf } from "../util";

export function PreviewModal({
  id, items, path, onClose, onChange,
}: { id: string; items: FileItem[]; path: string; onClose: () => void; onChange: (p: string) => void }) {
  const idx = Math.max(0, items.findIndex((i) => i.path === path));
  const item = items[idx];
  const [text, setText] = useState<string | null>(null);
  const k = item ? kindOf(item) : "file";

  useEffect(() => {
    setText(null);
    if (item && (k === "text" || k === "code")) {
      api.readText(id, item.path, 512 * 1024).then((t) => setText(t.binary ? null : t.text + (t.truncated ? "\n\n… (truncated)" : "")), () => {});
    }
  }, [id, item?.path, k]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.key === "Escape" || e.key === " ") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      } else if (e.key === "ArrowRight" || e.key === "ArrowDown") {
        e.preventDefault();
        e.stopPropagation();
        if (idx < items.length - 1) onChange(items[idx + 1].path);
      } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
        e.preventDefault();
        e.stopPropagation();
        if (idx > 0) onChange(items[idx - 1].path);
      }
    };
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  }, [idx, items, onClose, onChange]);

  if (!item) return null;
  const src = assetUrl(item.abs);
  let stage: React.ReactNode;
  if (!canPreviewInline(item)) {
    stage = (
      <div className="nopv">
        <ItemIcon item={item} size={140} />
        <div>No preview available for this kind of file</div>
        <div style={{ display: "flex", gap: 8 }}>
          <button className="btn" onClick={() => api.quicklook(id, [item.path])}><ScanEye size={14} /> Quick Look</button>
          <button className="btn primary" onClick={() => api.openItem(id, item.path)}><ExternalLink size={14} /> Open</button>
        </div>
      </div>
    );
  } else if (k === "image") stage = <img key={item.path} src={src} alt="" draggable={false} />;
  else if (k === "video") stage = <video key={item.path} src={src} controls autoPlay />;
  else if (k === "audio") stage = (
    <div className="nopv">
      <ItemIcon item={item} size={140} />
      <audio key={item.path} src={src} controls autoPlay style={{ width: 380 }} />
    </div>
  );
  else if (k === "pdf") stage = <iframe key={item.path} src={src} title={item.name} />;
  else stage = <pre>{text ?? "Loading…"}</pre>;

  return (
    <div className="preview-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="preview-top" data-tauri-drag-region>
        <div className="t" data-tauri-drag-region>
          {item.name}
          <small>{kindLabel(item)} · {formatBytes(item.size)} · {idx + 1} of {items.length}</small>
        </div>
        <button className="icon-btn" title="Quick Look" onClick={() => api.quicklook(id, [item.path])}><ScanEye size={16} /></button>
        <button className="icon-btn" title="Open with default app" onClick={() => api.openItem(id, item.path)}><ExternalLink size={16} /></button>
        <button className="icon-btn" title="Close (Esc)" onClick={onClose}><X size={18} /></button>
      </div>
      <div className="preview-stage" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
        {stage}
        {idx > 0 && <button className="preview-nav l" onClick={() => onChange(items[idx - 1].path)}><ChevronLeft size={22} /></button>}
        {idx < items.length - 1 && <button className="preview-nav r" onClick={() => onChange(items[idx + 1].path)}><ChevronRight size={22} /></button>}
      </div>
    </div>
  );
}
