import { Eye, ExternalLink, FolderOpen, Info } from "lucide-react";
import { useEffect, useState } from "react";
import { api, assetUrl } from "../api";
import { ItemIcon } from "../components/FileIcon";
import type { DirStats, FileItem } from "../types";
import { formatBytes, formatDateLong, kindLabel, kindOf } from "../util";

function PreviewBox({ id, item }: { id: string; item: FileItem }) {
  const k = kindOf(item);
  const [text, setText] = useState<string | null>(null);
  const [imgFailed, setImgFailed] = useState(false);
  useEffect(() => {
    setText(null);
    setImgFailed(false);
    if ((k === "text" || k === "code") && item.size < 5_000_000) {
      api.readText(id, item.path, 4000).then((t) => setText(t.binary ? null : t.text), () => {});
    }
  }, [id, item.path, item.modified, k, item.size]);

  let inner: React.ReactNode = <ItemIcon item={item} size={96} />;
  if (k === "image" && !imgFailed) inner = <img src={assetUrl(item.abs)} alt="" draggable={false} onError={() => setImgFailed(true)} />;
  else if (k === "video") inner = <video src={assetUrl(item.abs)} muted preload="metadata" />;
  else if (k === "audio") inner = (
    <div style={{ display: "flex", flexDirection: "column", alignItems: "center", gap: 10, width: "100%" }}>
      <ItemIcon item={item} size={64} />
      <audio src={assetUrl(item.abs)} controls preload="none" />
    </div>
  );
  else if (text) inner = <pre>{text}</pre>;
  return <div className="pv">{inner}</div>;
}

export function Inspector({
  id, selected, folder, onOpen, onPreview, onReveal,
}: {
  id: string;
  selected: FileItem[];
  folder: FileItem | null;
  onOpen: (i: FileItem) => void;
  onPreview: (i: FileItem) => void;
  onReveal: (i: FileItem) => void;
}) {
  const [stats, setStats] = useState<DirStats | null>(null);
  const subject = selected.length === 1 ? selected[0] : selected.length === 0 ? folder : null;
  const key = selected.length > 1 ? selected.map((s) => s.path).join("|") : subject ? subject.path + subject.modified : "";

  useEffect(() => {
    setStats(null);
    const paths = selected.length > 1 ? selected.map((s) => s.path) : subject?.is_dir ? [subject.path] : null;
    if (!paths) return;
    let alive = true;
    const t = setTimeout(() => api.dirStats(id, paths).then((s) => alive && setStats(s), () => {}), 120);
    return () => {
      alive = false;
      clearTimeout(t);
    };
  }, [key, id]); // eslint-disable-line react-hooks/exhaustive-deps

  if (selected.length > 1) {
    const shown = selected.slice(0, 3);
    return (
      <aside className="inspector">
        <div className="insp-preview">
          <div className="pv">
            <div className="stack-icons">
              {shown.map((s, i) => (
                <div key={s.path} style={{ transform: `translate(-50%, -50%) translate(${(i - (shown.length - 1) / 2) * 22}px, ${i * -4}px) rotate(${(i - 1) * 8}deg)` }}>
                  <ItemIcon item={s} size={70} />
                </div>
              ))}
            </div>
          </div>
          <div className="insp-name">{selected.length} items selected</div>
          <div className="insp-kind">{stats ? formatBytes(stats.size) : "Calculating…"}</div>
        </div>
        <div className="insp-section">
          <h4>Summary</h4>
          <dl className="kv">
            <dt>Folders</dt><dd>{selected.filter((s) => s.is_dir).length}</dd>
            <dt>Files</dt><dd>{selected.filter((s) => !s.is_dir).length}</dd>
            {stats && (<><dt>Total files</dt><dd>{stats.files}</dd><dt>Total size</dt><dd>{formatBytes(stats.size)}</dd></>)}
          </dl>
        </div>
      </aside>
    );
  }

  if (!subject) {
    return (
      <aside className="inspector">
        <div className="insp-empty"><Info size={22} /> Select an item to see its details</div>
      </aside>
    );
  }

  const isFolderView = selected.length === 0;
  return (
    <aside className="inspector">
      <div className="insp-preview">
        <PreviewBox id={id} item={subject} />
        <div className="insp-name">{subject.name}</div>
        <div className="insp-kind">
          {kindLabel(subject)} · {subject.is_dir ? (stats ? `${stats.files} files, ${formatBytes(stats.size)}` : "…") : formatBytes(subject.size)}
        </div>
      </div>
      {!isFolderView && (
        <div className="insp-actions">
          <button className="btn" onClick={() => onOpen(subject)}>
            {subject.is_dir ? <FolderOpen size={14} /> : <ExternalLink size={14} />} Open
          </button>
          {!subject.is_dir && (
            <button className="btn" onClick={() => onPreview(subject)} title="Preview (Space)">
              <Eye size={14} /> Preview
            </button>
          )}
        </div>
      )}
      <div className="insp-section">
        <h4>Information</h4>
        <dl className="kv">
          <dt>Kind</dt><dd>{kindLabel(subject)}</dd>
          <dt>Size</dt>
          <dd>{subject.is_dir ? (stats ? `${formatBytes(stats.size)} · ${stats.files} files · ${stats.folders} folders` : "Calculating…") : `${formatBytes(subject.size)} (${subject.size.toLocaleString()} bytes)`}</dd>
          <dt>Created</dt><dd>{formatDateLong(subject.created)}</dd>
          <dt>Modified</dt><dd>{formatDateLong(subject.modified)}</dd>
          <dt>Where</dt><dd>{subject.path ? "/" + subject.path : "Chest root"}</dd>
          {subject.is_symlink && (<><dt>Type</dt><dd>Symbolic link</dd></>)}
        </dl>
      </div>
      <div className="insp-section">
        <button className="link" onClick={() => onReveal(subject)}>Show in Finder</button>
      </div>
    </aside>
  );
}
