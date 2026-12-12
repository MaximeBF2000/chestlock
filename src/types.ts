export type ChestState = "locked" | "unlocking" | "unlocked" | "syncing" | "locking";

export type CloseBehavior =
  | { mode: "immediate" }
  | { mode: "delay"; secs: number }
  | { mode: "app_quit" };

export interface ChestSettings {
  auto_lock_secs: number | null;
  close_behavior: CloseBehavior;
  lock_on_sleep: boolean;
  lock_on_screen_lock: boolean;
  show_hidden: boolean;
}

export interface ChestStatus {
  id: string;
  name: string;
  path: string;
  exists: boolean;
  state: ChestState;
  workspace: string | null;
  unlocked_at: number | null;
  auto_lock_at: number | null;
  grace_lock_at: number | null;
  window_open: boolean;
  settings: ChestSettings | null;
  recovered: boolean;
  needs_recovery: boolean;
  last_sync: number | null;
  hint: string | null;
  file_count: number | null;
  total_size: number | null;
  last_opened: number;
}

export interface FileItem {
  name: string;
  path: string;
  abs: string;
  is_dir: boolean;
  is_symlink: boolean;
  size: number;
  modified: number;
  created: number;
  ext: string;
  hidden: boolean;
  child_count: number | null;
}

export interface DirStats {
  size: number;
  files: number;
  folders: number;
}

export interface Progress {
  id: string;
  phase: "encrypting" | "decrypting" | "verifying";
  done_bytes: number;
  total_bytes: number;
  done_items: number;
  total_items: number;
}

export interface FolderInfo {
  name: string;
  path: string;
  parent: string;
  files: number;
  folders: number;
  size: number;
  allowed: boolean;
  reason: string | null;
  is_chest: boolean;
  dest_exists: boolean;
}

export interface TextPreview {
  text: string;
  truncated: boolean;
  binary: boolean;
}

export interface PasteResult {
  paths: string[];
  imported_from_outside: string[];
}
