# Chestlock

Password-protected folders for macOS that still behave like folders.

![Chestlock file browser](docs/screenshots/explorer.png)

Turn any folder into a **chest**: one encrypted item in Finder (`Tax Returns.chest`). Double-click it and Chestlock asks for the password. Then you browse, open, copy, move and edit files as usual, in Chestlock or in Finder. When you're done, it's encrypted again.

Everything happens on your Mac. No account, no cloud, no telemetry.

## Why

Encrypted disk images work, but they're clunky: you pick a size up front, mount a volume, eject it, and forget to eject it. Password-protected zips are worse: extract everything, edit, re-zip by hand.

A chest is a folder with a lock. Open it, use it, close it.

## Features

| | |
| --- | --- |
| **Protect any folder** | Drag a folder onto the window or click **Protect a Folder**. Its content is encrypted into a chest next to it. The original goes to the Trash (default), is deleted, or stays. You choose. |
| **New empty chest** | Create a chest from scratch, then drop files into it. |
| **Opens from Finder** | `.chest` is a file type with its own icon. Double-click opens Chestlock on the password prompt. |
| **A real file browser** | Icon and list views, expandable folders in list view, sidebar tree, breadcrumbs, back/forward, sort, search across the whole chest, inspector with previews, Space to preview (images, video, audio, PDF, text), Quick Look, rename in place. |
| **Finder-style editing** | Multi-select (⌘/⇧-click, rubber band, keyboard), drag to move (⌥ to copy), ⌘C / ⌘X / ⌘V, duplicate, delete, new folder, new text file, context menus everywhere. |
| **Works with Finder** | Drop files from Finder into a chest. ⌘C in Chestlock, ⌘V in Finder, and the reverse. **Open in Finder** shows the unlocked chest as a normal Finder window. **Export Decrypted Copy** saves files outside the chest. |
| **Open With** | Right-click, then **Open With**: the apps macOS knows can open the item, with their icons. The default app comes first, then the ones you picked recently, then the rest. **Other…** lets you choose any app, and it's remembered. Works on folders too (VS Code, iTerm…). |
| **Copy paths** | Right-click, then **Copy Absolute Path** (the file on disk while unlocked) or **Copy Relative Path** (from the chest root, e.g. `Legal/Lease agreement.pdf`). |
| **Auto-lock** | Per-chest rules for how long it stays open. [Details below](#auto-lock-rules). |
| **Wrong-password cooldown** | After a wrong password, the chest refuses every attempt for 5 seconds, the right password included. |
| **Menu bar icon** | Lists unlocked chests (open or lock each one), **Lock All Chests**, and opens the library. Quitting Chestlock locks everything. |
| **Light and dark** | Follows the system appearance. |

<table>
  <tr>
    <td><img src="docs/screenshots/library.png" alt="Library of chests" /></td>
    <td><img src="docs/screenshots/protect.png" alt="Protect a folder dialog" /></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/context-menu.png" alt="List view with context menu" /></td>
    <td><img src="docs/screenshots/dark.png" alt="Dark mode" /></td>
  </tr>
</table>

## How it works

### Opening a chest

1. Double-click `Name.chest` in Finder, or click it in the library.
2. Type the password. A wrong one shows **Try again in 5s** and blocks the button until the countdown ends.
3. The chest is decrypted into a private working folder and the file browser opens.

![Wrong password cooldown](docs/screenshots/cooldown.png)

### While it's open

You work on real files. Chestlock's browser, Finder and any other app (Preview, Pages, VS Code…) read and write them directly, so there's nothing to "save back". Changes are encrypted into the chest in the background about every 90 seconds, and again on lock.

The sidebar shows the state: unlocked, last save, and the auto-lock countdown with a **reset** link.

### Locking

A chest locks when you click **Lock** (⌘L), when an auto-lock rule fires, or when Chestlock quits. Locking encrypts what changed, then deletes the working folder. Only the encrypted chest stays on disk.

In the last minute before an auto-lock, a banner warns you with a **Keep Unlocked** button.

### Auto-lock rules

![Chest settings](docs/screenshots/settings.png)

Each chest has its own rules, stored encrypted inside it:

| Setting | Default | Options |
| --- | --- | --- |
| **Maximum unlocked time** | Off: stays open while Chestlock runs | 5 min, 15 min, 30 min, 1 h, 2 h, 4 h, 8 h, or custom |
| **When the chest window is closed** | Lock immediately | Keep unlocked for 1 min to 2 h, or until Chestlock quits |
| **Lock when the Mac goes to sleep** | On | |
| **Lock when the screen is locked** | On | Includes the screen saver password and ⌃⌘Q |
| **Show hidden files** | Off | |

The **Password & Security** tab changes the password (instant: nothing is re-encrypted), edits the hint, or removes protection (decrypts the chest back into a normal folder).

### Crashes

If Chestlock is killed or the Mac loses power while a chest is open, the working folder is still there. The next unlock picks it up, so no edit is lost, and encrypts it right away.

## Security

### Encryption

| Piece | Choice |
| --- | --- |
| Password → key | **Argon2id**: 64 MiB of memory, 3 passes, 4 lanes, random 16-byte salt per chest |
| Master key | Random 256-bit key, wrapped with **XChaCha20-Poly1305** by the password key |
| File contents | XChaCha20-Poly1305 in 1 MiB chunks (STREAM construction). The chunk counter and a "last chunk" flag are part of the nonce, so a truncated, reordered or swapped chunk fails to decrypt. Each file is bound to its chest id and blob id. |
| Names, folders, sizes, dates | Only in the encrypted manifest. On disk, files are random ids. |
| Chest settings | In the encrypted manifest |

The password is never stored. Changing it re-wraps the master key; file contents stay as they are.

### What a chest looks like on disk

`Name.chest` is a macOS package, so Finder shows it as a single item.

```
Name.chest/
├── chest.json     format version, chest id, Argon2 parameters, wrapped key, optional hint
├── manifest.bin   encrypted: file tree (names, sizes, dates, permissions) + settings
├── blobs/3f/…     encrypted file contents, one random id per file
└── README.txt     tells whoever finds it what it is
```

Copying, syncing or backing up a `.chest` is safe: it's ciphertext. Without the password it reveals roughly how many files there are and how big they are, not what they're called.

### While a chest is unlocked

Files are decrypted to:

```
~/Library/Application Support/com.chestlock.app/Unlocked.noindex/<chest id>/<Name>
```

- Only your user account can read the folder (`700`).
- Spotlight doesn't index it. Time Machine skips it.
- Saving re-encrypts only files whose size or modification time changed, then replaces the manifest atomically: a crash mid-save never leaves a broken chest.
- Locking deletes the folder.

### What it doesn't protect against

Read this before trusting it with anything important.

- **An unlocked chest is plain files on disk.** That's what lets Finder and other apps use them. Anything running as your user can read them while the chest is open. Lock chests you aren't using, or keep the defaults.
- **Deleted files can be recoverable from an SSD.** Locking deletes the working copy, but SSDs don't guarantee erasure. Turn on **FileVault** so leftover data is encrypted too.
- **The 5-second cooldown only slows guessing inside Chestlock.** Someone with a copy of the `.chest` can use their own tools. What slows them down is Argon2id (64 MiB of memory per guess) and the length of your password.
- **Forget the password, lose the files.** No recovery, no backdoor, no reset. The hint is stored unencrypted, so keep it vague.
- **The app isn't signed or notarized**, and the code hasn't been audited.

## Performance

Unlocking decrypts the whole chest and locking re-encrypts what changed, so speed matters. Measured on a MacBook Pro M5 Max (18 cores), internal SSD:

| Folder | Protect | Unlock | Lock, nothing changed | Lock, 1% of files edited |
| --- | --- | --- | --- | --- |
| 20,000 files of 4 KB (code, notes) | 1.3 s | 0.9 s | 0.5 s | 0.5 s |
| 2,000 files of 1 MB (documents) | 0.5 s | 0.3 s | 0.1 s | 0.1 s |
| 1,000 photos of 6 MB + 3,000 small files (6.4 GB) | 1.4 s | 0.8 s | 0.2 s | 0.2 s |
| 4 videos of 1 GB | 1.1 s | 0.7 s | 0.04 s | 0.9 s |

Unlock includes the password check (about 65 ms, Argon2id is slow on purpose). Lock includes deleting the working copy.

How it gets there:

- **Every core, chosen per file.** Files under 256 KB are bound by the filesystem, which doesn't scale past a few threads, so they use 4. Bigger files are bound by the cipher and use all cores. Files of 4 MB or more are also split across cores chunk by chunk, so one big video doesn't run on a single core.
- **Only what changed.** Locking re-encrypts files whose size or modification time changed. When nothing changed, nothing is written.
- **One flush per batch.** New blobs are written, then flushed together, then the manifest is written with a full flush. That's as safe as flushing each file (a manifest on disk never points to a blob that isn't) and was 60× faster for many small files.
- **NEON.** The cipher runs on Apple silicon's vector unit: about 1.1 GB/s per core instead of 0.6.

A file is the unit of encryption: editing a few bytes of a 1 GB video re-encrypts the whole file (about 0.2 s per GB).

Reads in these numbers come from the memory cache, as they usually do when a chest was locked recently. A chest read cold from the SSD unlocks a bit slower.

## Keyboard shortcuts

| Action | Keys |
| --- | --- |
| Lock chest | ⌘L |
| Icons / list view | ⌘1 / ⌘2 |
| Search | ⌘F |
| Inspector | ⌘I |
| Back / forward / enclosing folder | ⌘[ / ⌘] / ⌘↑ |
| Open | ⌘O or ⌘↓ |
| Preview | Space |
| Rename | Return |
| Copy / cut / paste | ⌘C / ⌘X / ⌘V |
| Duplicate | ⌘D |
| Delete | ⌫ or ⌘⌫ |
| Select all | ⌘A |
| Move selection | Arrow keys (⇧ to extend), Home / End |
| Expand / collapse folder (list view) | → / ← |
| Copy instead of move while dragging | Hold ⌥ |

## Install

Requires macOS 11 or later. There's no download yet: build it from source.

```bash
npm install
npm run tauri build -- --bundles app
cp -R src-tauri/target/release/bundle/macos/Chestlock.app /Applications/
```

The app is unsigned. If macOS refuses to open it, right-click it in Applications and choose **Open**.

## Development

Requires Rust 1.90+ and Node 20+.

```bash
npm run tauri dev           # the full app, with hot reload
npm run dev                 # the UI alone in a browser, on fake data (password: demo)
cd src-tauri && cargo test  # crypto, chest format, file operations
```

**End-to-end self-test.** A debug build runs a headless scenario when `CHESTLOCK_SELFTEST` is set: create a chest, wrong password and cooldown, unlock, edit, auto-lock, grace period, crash recovery, password change, remove protection. It uses a temporary data folder and opens no window.

```bash
cd src-tauri && cargo build && CHESTLOCK_SELFTEST=1 ./target/debug/chestlock
```

**Performance.** `examples/perf.rs` generates test folders (many small files, documents, photos, large videos) and times every stage: protect, unlock, lock with nothing changed, lock after edits, deleting the working copy. Datasets are cached between runs.

```bash
cd src-tauri && cargo run --release --example perf -- --only small,large
```

**Screenshots.** The images in this README are the real UI running on fake data, driven by headless Chrome. To regenerate them, start `npm run dev`, then:

```bash
npm run screenshots
```

### Stack

| Layer | |
| --- | --- |
| App | Tauri 2 (Rust) |
| UI | React 19, TypeScript, Vite |
| Crypto | RustCrypto `argon2` and `chacha20poly1305` |
| macOS | `objc2` for the pasteboard, Core Graphics for screen-lock detection, a registered document type for `.chest` |

### Code map

| Path | Role |
| --- | --- |
| `src-tauri/src/crypto.rs` | Key derivation, sealing, chunked file encryption |
| `src-tauri/src/chest.rs` | Chest format: create, unlock, save, verify, change password |
| `src-tauri/src/session.rs` | Unlocked chests: auto-lock timers, sleep and screen-lock detection, background saves, wrong-password cooldown |
| `src-tauri/src/fsops.rs` | File operations inside an unlocked chest |
| `src-tauri/src/commands.rs` | Commands the UI calls |
| `src/chest/` | Unlock screen, file browser, inspector, settings |
| `src/library/` | Library window, New Chest and Protect a Folder dialogs |
| `src-tauri/examples/perf.rs` | Performance benchmark |
| `src/mock.ts` | Fake backend for working on the UI in a browser |

What changed and when: [CHANGELOG.md](CHANGELOG.md).
