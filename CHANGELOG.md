# Changelog

All notable changes to Chestlock. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- **Open With** in the right-click menu, below **Open**, for files and folders. Lists the apps Launch Services knows can open the item, with their icons: the default app first, then your recent picks, then the rest alphabetically. **Other…** opens any app and remembers it. Stray copies of apps (build products, apps inside `node_modules`) are left out.
- Context menus support submenus.
- `examples/perf.rs`: benchmark that generates test folders and times protect, unlock, lock with and without changes, and deleting the working copy.
- README: Performance section.

### Changed

Protect, unlock and lock are much faster. Measured on an M5 Max, before → after:

| Folder | Protect | Unlock | Lock, 1% edited |
| --- | --- | --- | --- |
| 20,000 × 4 KB | 60.7 s → 1.3 s | 1.0 s → 0.8 s | 0.45 s → 0.09 s |
| 2,000 × 1 MB | 4.9 s → 0.5 s | 0.32 s → 0.22 s | 0.25 s → 0.06 s |
| 1,000 × 6 MB + 3,000 × 20 KB | 12.0 s → 1.4 s | 1.0 s → 0.7 s | 0.31 s → 0.08 s |
| 4 × 1 GB | 3.7 s → 1.1 s | 2.0 s → 0.7 s | 1.8 s → 0.9 s |

- New blobs are flushed in one parallel pass with `fsync` instead of `F_FULLFSYNC` per file as it's written. The manifest write that follows still does a full flush, so a manifest on disk never refers to a blob that isn't. This was 95% of the time spent protecting many small files.
- Files of 4 MB or more are encrypted and decrypted chunk by chunk on all cores, instead of one core per file.
- Files under 256 KB run on a 4-thread pool: APFS metadata work is faster on 4 threads than on 18.
- Buffers are sized to the file instead of 3–4 MB per file, and chunks are encrypted in place.
- The cipher uses its NEON backend on Apple silicon (`src-tauri/.cargo/config.toml`): ~1.1 GB/s per core instead of ~0.6 GB/s. Same algorithm, same format.
- Blobs are written straight to their final name, without a temporary file and rename.
- A save where nothing changed writes nothing.
- The working copy is deleted in parallel, one folder per task.
- Decrypted files get their permissions at creation and their dates through the open file.
- Progress updates use a lock-free throttle.
- The blob format is unchanged. New tests check both the sequential and the parallel paths against an independent reference implementation of the format, including tamper detection.

## [1.0.1] - 2026-12-12

### Added

- **Copy Absolute Path** and **Copy Relative Path** in the right-click menu, below **Show in Finder**, for files and folders. The absolute path points into the unlocked working folder; the relative path starts at the chest root. With several items selected, you get one path per line.
- **5-second cooldown after a wrong password.** Enforced in the Rust backend, per chest: during the cooldown every attempt is refused, the right password included. The unlock button shows a **Try again in 5s** countdown, then focuses the password field again. Changing the password from settings follows the same rule.
- Errors sent to the UI now carry `retry_after` (seconds) for the cooldown.
- The self-test checks that the right password is refused during the cooldown.
- README rewritten, with screenshots.
- `npm run screenshots`: regenerates the README screenshots from the UI on fake data, in headless Chrome, framed as a macOS window (`scripts/screenshots/`).
- Add License file
- Add changelog file

## [1.0.0] - 2026-12-12

First version.

### Added

**Chests**

- Protect an existing folder: its content is encrypted into `Name.chest` next to it. Afterwards the original folder is moved to the Trash (default), deleted, or kept. The chest is verified before the original is touched.
- Create an empty chest.
- Open a chest from Finder: `.chest` is registered as a document type (`com.chestlock.chest`, a package) with its own icon, so a double-click opens Chestlock on the password prompt.
- Refuses to protect system folders, the home folder and other risky locations.
- Optional password hint, shown on request on the unlock screen.
- Change password: re-wraps the master key, nothing is re-encrypted.
- Remove protection: decrypts a chest back into a normal folder.
- Locate a chest that was moved or is on a disconnected drive.

**Library window**

- All known chests as cards with state (Locked, Unlocked, Missing) and last opened time.
- Protect a Folder, New Chest, Open Chest… buttons. Drop a folder on the window to protect it.

**File browser**

- Icon and list views, sort by name, date, size or kind, expandable folders in list view.
- Sidebar folder tree, breadcrumbs, back/forward history.
- Search across the whole chest.
- Inspector: preview, kind, size, created and modified dates, location.
- Space-bar preview for images, video, audio, PDF and text. Quick Look.
- Rename in place, new folder, new text file, duplicate, delete (to the Trash).
- Multi-select with ⌘/⇧-click, rubber band and keyboard.
- Drag to move, ⌥-drag to copy.
- Context menus on items and empty space.
- Keyboard shortcuts for everything above (see README).

**Finder interop**

- Drop files from Finder into a chest.
- ⌘C / ⌘V between Chestlock and Finder, both ways, through the system pasteboard.
- Open in Finder: the unlocked chest as a normal Finder window. Show in Finder for a single item.
- Export Decrypted Copy.

**Locking**

- Maximum unlocked time per chest: off by default (stays open while Chestlock runs), or 5 min to 8 h, or custom.
- When the chest window closes: lock immediately (default), stay unlocked for 1 min to 2 h, or until Chestlock quits.
- Lock on sleep and on screen lock, both on by default. Sleep is detected by a jump between wall clock and monotonic clock.
- Warning banner in the last minute before an auto-lock, with Keep Unlocked.
- Per-chest settings stored encrypted inside the chest.
- Menu bar icon: unlocked chests with Open and Lock Now, Lock All Chests, Open Chestlock, Quit.
- Quitting (⌘Q, menu bar, or system shutdown) locks every chest first. Closing the last window keeps Chestlock running.

**Security and storage**

- Argon2id key derivation (64 MiB, 3 passes, 4 lanes, random salt).
- Random 256-bit master key wrapped with XChaCha20-Poly1305.
- Files encrypted with XChaCha20-Poly1305 in 1 MiB chunks (STREAM), detecting truncation and reordering; each file bound to its chest and blob id.
- File names, tree, sizes and dates only in the encrypted manifest; blobs have random names.
- Working folder in `~/Library/Application Support/com.chestlock.app/Unlocked.noindex/`, mode 700, excluded from Spotlight and Time Machine, deleted on lock.
- Incremental saves: only files whose size or mtime changed are re-encrypted. Atomic manifest writes. Unused blobs are cleaned up.
- Background save about every 90 seconds while changes are pending.
- Crash recovery: a working folder left by a crash is resumed on the next unlock and saved right away.

**Design**

- Blue design system, light and dark, following the system appearance.
- Native window with inset traffic lights and draggable toolbars.
- App icon, document icon and menu bar icon.

**Development**

- Mock backend (`src/mock.ts`) to work on the UI in a browser, with demo data (password `demo`).
- Rust unit tests for crypto, chest format, path traversal and file naming.
- Headless end-to-end self-test of the whole lifecycle in debug builds (`CHESTLOCK_SELFTEST=1`).

### Fixed

Problems found and fixed before this version.

- Crash on cold launch when opening a `.chest` from Finder: the open event arrived before the app was ready. Paths are now queued and opened once setup finishes.
- Build failure caused by the drag-out plugin's old dependencies. The plugin was removed; use ⌘C / ⌘V, Export or Open in Finder to get files out.
- Dependency versions pinned to build with Rust 1.93 (`tauri-plugin-dialog` 2.8.4).
- The check refusing risky folders could let some through because of an operator precedence bug.
- Library entries could be duplicated when the same path was written differently. Paths are normalized.
- List view columns overflowed on narrow windows.
- Dates mixed French and English formats. All dates now use one format.
- Chest cards needed a double-click; a single click now opens them.
- "Saved just now" was cut off in the sidebar.
- Spinner animation class was missing.
- The import command's `move` parameter could clash with a Rust keyword; renamed `moveItems`.
