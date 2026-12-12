import {
  Archive, AppWindow, Code2, Disc3, FileText, Film, Image as ImageIcon, KeyRound, Music, Presentation,
  Sheet, Type, FileType2, File,
} from "lucide-react";
import { useId } from "react";
import { kindOf, type Kind } from "../util";

const COLORS: Record<Kind, [string, string]> = {
  folder: ["#5b9bff", "#2f6bff"],
  image: ["#a855f7", "#7c3aed"],
  video: ["#f43f5e", "#e11d48"],
  audio: ["#ec4899", "#db2777"],
  pdf: ["#ef4444", "#dc2626"],
  text: ["#64748b", "#475569"],
  code: ["#0ea5e9", "#0284c7"],
  archive: ["#f59e0b", "#d97706"],
  doc: ["#3b82f6", "#2563eb"],
  sheet: ["#22c55e", "#16a34a"],
  slides: ["#f97316", "#ea580c"],
  app: ["#6366f1", "#4f46e5"],
  font: ["#14b8a6", "#0d9488"],
  disk: ["#94a3b8", "#64748b"],
  key: ["#eab308", "#ca8a04"],
  file: ["#94a3b8", "#64748b"],
};

const GLYPH: Partial<Record<Kind, typeof File>> = {
  image: ImageIcon, video: Film, audio: Music, pdf: FileType2, text: FileText, code: Code2, archive: Archive,
  doc: FileText, sheet: Sheet, slides: Presentation, app: AppWindow, font: Type, disk: Disc3, key: KeyRound, file: File,
};

export function FolderIcon({ size = 64, open = false }: { size?: number; open?: boolean }) {
  const id = useId();
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" className="ficon" aria-hidden>
      <defs>
        <linearGradient id={`b${id}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#4a86f5" />
          <stop offset="1" stopColor="#2a5ad8" />
        </linearGradient>
        <linearGradient id={`f${id}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#82b1ff" />
          <stop offset="1" stopColor="#4d88f7" />
        </linearGradient>
      </defs>
      <path d="M6 15a4 4 0 0 1 4-4h14.5a4 4 0 0 1 3 1.4l3 3.4H54a4 4 0 0 1 4 4V50a4 4 0 0 1-4 4H10a4 4 0 0 1-4-4Z" fill={`url(#b${id})`} />
      <path
        d={open ? "M3 26a3 3 0 0 1 3-3h52a3 3 0 0 1 3 3.4l-3 24A4 4 0 0 1 54 54H10a4 4 0 0 1-4-3.6Z" : "M6 23a3 3 0 0 1 3-3h46a3 3 0 0 1 3 3v27a4 4 0 0 1-4 4H10a4 4 0 0 1-4-4Z"}
        fill={`url(#f${id})`}
      />
      <path d="M6 23a3 3 0 0 1 3-3h46a3 3 0 0 1 3 3" stroke="#fff" strokeOpacity=".45" strokeWidth="1" fill="none" />
    </svg>
  );
}

export function DocIcon({ kind, ext, size = 64 }: { kind: Kind; ext: string; size?: number }) {
  const id = useId();
  const [c1, c2] = COLORS[kind];
  const Glyph = GLYPH[kind] ?? File;
  const label = ext.slice(0, 4).toUpperCase();
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" className="ficon" aria-hidden>
      <defs>
        <linearGradient id={`p${id}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="var(--surface)" />
          <stop offset="1" stopColor="var(--surface-2)" />
        </linearGradient>
        <linearGradient id={`c${id}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor={c1} />
          <stop offset="1" stopColor={c2} />
        </linearGradient>
      </defs>
      <path d="M14 4h25l13 13v39a4 4 0 0 1-4 4H14a4 4 0 0 1-4-4V8a4 4 0 0 1 4-4Z" fill={`url(#p${id})`} stroke="var(--border-strong)" strokeWidth="1.2" />
      <path d="M39 4v9a4 4 0 0 0 4 4h9" fill="var(--border)" stroke="var(--border-strong)" strokeWidth="1.2" strokeLinejoin="round" />
      <Glyph x={label && size >= 32 ? 21 : 20} y={label && size >= 32 ? 18 : 22} size={label && size >= 32 ? 22 : 24} color={c2} strokeWidth={1.8} />
      {label && size >= 32 && (
        <g>
          <rect x="13" y="45" width="38" height="11" rx="3" fill={`url(#c${id})`} />
          <text x="32" y="53.2" textAnchor="middle" fontSize="7.5" fontWeight="700" fill="white" fontFamily="-apple-system, sans-serif" letterSpacing=".04em">
            {label}
          </text>
        </g>
      )}
    </svg>
  );
}

export function ItemIcon({ item, size = 64 }: { item: { is_dir: boolean; ext: string }; size?: number }) {
  const k = kindOf(item);
  if (k === "folder") return <FolderIcon size={size} />;
  return <DocIcon kind={k} ext={item.ext} size={size} />;
}
