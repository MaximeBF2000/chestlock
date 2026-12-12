export function formatBytes(n: number | null | undefined): string {
  if (n == null) return "—";
  if (n < 1000) return `${n} byte${n === 1 ? "" : "s"}`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1000;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
}

const dayMs = 86400000;

export function formatDate(ms: number): string {
  if (!ms) return "—";
  const d = new Date(ms);
  const now = new Date();
  const startToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const time = d.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  if (ms >= startToday) return `Today, ${time}`;
  if (ms >= startToday - dayMs) return `Yesterday, ${time}`;
  const sameYear = d.getFullYear() === now.getFullYear();
  return d.toLocaleDateString("en-GB", { day: "numeric", month: "short", ...(sameYear ? {} : { year: "numeric" }) }) + `, ${time}`;
}

export function formatDateLong(ms: number): string {
  if (!ms) return "—";
  return new Date(ms).toLocaleString("en-GB", { dateStyle: "long", timeStyle: "short" });
}

export function relativeTime(ms: number | null | undefined): string {
  if (!ms) return "never";
  const s = Math.round((Date.now() - ms) / 1000);
  if (s < 10) return "just now";
  if (s < 60) return `${s}s ago`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  if (h < 24) return `${h} h ago`;
  const d = Math.round(h / 24);
  return d === 1 ? "yesterday" : `${d} days ago`;
}

export function formatCountdown(ms: number): string {
  const total = Math.max(0, Math.ceil(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (x: number) => x.toString().padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

export function formatDuration(secs: number): string {
  if (secs < 60) return `${secs} seconds`;
  const m = Math.round(secs / 60);
  if (m < 60) return `${m} minute${m === 1 ? "" : "s"}`;
  const h = m / 60;
  if (Number.isInteger(h)) return `${h} hour${h === 1 ? "" : "s"}`;
  return `${Math.floor(h)} h ${m % 60} min`;
}

export function tildify(p: string): string {
  const m = p.match(/^\/Users\/[^/]+/);
  return m ? "~" + p.slice(m[0].length) : p;
}

export function parentPath(rel: string): string {
  const i = rel.lastIndexOf("/");
  return i < 0 ? "" : rel.slice(0, i);
}

export function baseName(p: string): string {
  const s = p.replace(/\/+$/, "");
  return s.slice(s.lastIndexOf("/") + 1);
}

export function joinPath(dir: string, name: string): string {
  return dir ? `${dir}/${name}` : name;
}

export type Kind =
  | "folder" | "image" | "video" | "audio" | "pdf" | "text" | "code" | "archive"
  | "doc" | "sheet" | "slides" | "app" | "font" | "disk" | "key" | "file";

const KINDS: Record<string, Kind> = {};
const reg = (k: Kind, exts: string) => exts.split(" ").forEach((e) => (KINDS[e] = k));
reg("image", "png jpg jpeg gif webp heic heif bmp tiff tif svg ico avif raw cr2 nef dng psd");
reg("video", "mp4 mov m4v avi mkv webm wmv flv mpg mpeg 3gp");
reg("audio", "mp3 wav aac m4a flac ogg aiff aif opus wma");
reg("pdf", "pdf");
reg("text", "txt md markdown rtf log csv tsv");
reg("code", "js jsx ts tsx json html htm css scss less py rb go rs java kt swift c h cpp hpp cs php sh zsh bash yml yaml toml xml sql lua r dart vue svelte ini conf env lock gradle makefile dockerfile");
reg("archive", "zip rar 7z tar gz tgz bz2 xz zst");
reg("doc", "doc docx pages odt");
reg("sheet", "xls xlsx numbers ods");
reg("slides", "ppt pptx key odp");
reg("app", "app exe pkg");
reg("font", "ttf otf woff woff2");
reg("disk", "dmg iso img");
reg("key", "pem crt cer p12 pfx gpg asc kdbx");

export function kindOf(item: { is_dir: boolean; ext: string }): Kind {
  if (item.is_dir) return item.ext === "app" ? "app" : "folder";
  return KINDS[item.ext] ?? "file";
}

const KIND_LABEL: Record<Kind, string> = {
  folder: "Folder", image: "Image", video: "Movie", audio: "Audio", pdf: "PDF Document",
  text: "Text Document", code: "Source Code", archive: "Archive", doc: "Document",
  sheet: "Spreadsheet", slides: "Presentation", app: "Application", font: "Font",
  disk: "Disk Image", key: "Key / Certificate", file: "Document",
};

export function kindLabel(item: { is_dir: boolean; ext: string }): string {
  const k = kindOf(item);
  if (k === "file" && item.ext) return `${item.ext.toUpperCase()} File`;
  if ((k === "image" || k === "video" || k === "audio") && item.ext) return `${item.ext.toUpperCase()} ${KIND_LABEL[k]}`;
  return KIND_LABEL[k];
}

export function canPreviewInline(item: { is_dir: boolean; ext: string; size: number }): boolean {
  const k = kindOf(item);
  return ["image", "video", "audio", "pdf", "text", "code"].includes(k) && !(k === "image" && ["psd", "raw", "cr2", "nef", "dng", "tiff", "tif"].includes(item.ext));
}

export function passwordScore(pw: string): { score: number; label: string } {
  if (!pw) return { score: 0, label: "" };
  let pool = 0;
  if (/[a-z]/.test(pw)) pool += 26;
  if (/[A-Z]/.test(pw)) pool += 26;
  if (/[0-9]/.test(pw)) pool += 10;
  if (/[^a-zA-Z0-9]/.test(pw)) pool += 33;
  let bits = pw.length * Math.log2(Math.max(pool, 2));
  if (/^(.)\1+$/.test(pw)) bits = 4;
  if (/(password|123456|qwerty|azerty|letmein|admin|chestlock)/i.test(pw)) bits *= 0.5;
  const unique = new Set(pw).size;
  if (unique < pw.length / 2) bits *= 0.75;
  const score = bits < 28 ? 1 : bits < 45 ? 2 : bits < 65 ? 3 : 4;
  return { score, label: ["", "Weak", "Fair", "Good", "Strong"][score] };
}

export function clsx(...parts: (string | false | null | undefined)[]): string {
  return parts.filter(Boolean).join(" ");
}

export function errMessage(e: unknown): string {
  if (!e) return "Something went wrong";
  if (typeof e === "string") return e;
  if (typeof e === "object" && "message" in (e as object)) return String((e as { message: unknown }).message);
  return String(e);
}

export function errCode(e: unknown): string | undefined {
  if (e && typeof e === "object" && "code" in (e as object)) return String((e as { code: unknown }).code);
  return undefined;
}
