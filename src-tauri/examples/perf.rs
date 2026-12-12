//! Performance harness for the chest format.
//!
//! Generates test folders, then times every stage a user waits on:
//! protect (encrypt + verify), unlock (key derivation + decrypt), lock with
//! nothing changed, lock after editing a few files, and deleting the working
//! copy. Run in release mode:
//!
//!   cargo run --release --example perf -- [--data DIR] [--only small,large] [--keep]
//!
//! Datasets are cached in DIR (default: $TMPDIR/chestlock-perf) between runs.
//! Note: files just written sit in the page cache, so reads are warm. That is
//! also the usual case in real use (a chest unlocked shortly after it was
//! locked), but cold reads from SSD will be slower.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chestlock_lib::chest::{self, Progress};
use rand::RngCore;

struct Dataset {
    name: &'static str,
    what: &'static str,
    /// (count, size in bytes, files per folder)
    groups: &'static [(usize, usize, usize)],
}

const KB: usize = 1024;
const MB: usize = 1024 * 1024;

const DATASETS: &[Dataset] = &[
    Dataset { name: "small", what: "20,000 files of 4 KB (source code, notes)", groups: &[(20_000, 4 * KB, 200)] },
    Dataset { name: "medium", what: "2,000 files of 1 MB (documents)", groups: &[(2_000, MB, 100)] },
    Dataset { name: "photos", what: "1,000 photos of 6 MB + 3,000 files of 20 KB", groups: &[(1_000, 6 * MB, 250), (3_000, 20 * KB, 300)] },
    Dataset { name: "large", what: "4 videos of 1 GB", groups: &[(4, 1024 * MB, 4)] },
];

fn generate(root: &Path, d: &Dataset) -> std::io::Result<(u64, u64)> {
    let marker = root.join(".complete");
    let (mut files, mut bytes) = (0u64, 0u64);
    for &(count, size, _) in d.groups {
        files += count as u64;
        bytes += (count * size) as u64;
    }
    if marker.exists() {
        return Ok((files, bytes));
    }
    let _ = fs::remove_dir_all(root);
    let mut rng = rand::thread_rng();
    let mut buf = vec![0u8; 4 * MB];
    rng.fill_bytes(&mut buf);
    for (g, &(count, size, per_dir)) in d.groups.iter().enumerate() {
        for i in 0..count {
            let dir = root.join(format!("group{g}")).join(format!("folder{:04}", i / per_dir));
            fs::create_dir_all(&dir)?;
            let mut f = fs::File::create(dir.join(format!("file{i:06}.bin")))?;
            let mut left = size;
            // Vary content per file so blobs aren't identical.
            buf[..8].copy_from_slice(&(i as u64 ^ (g as u64) << 40).to_le_bytes());
            while left > 0 {
                let n = left.min(buf.len());
                f.write_all(&buf[..n])?;
                left -= n;
                buf[8] = buf[8].wrapping_add(1);
            }
        }
    }
    fs::write(marker, b"")?;
    Ok((files, bytes))
}

/// Records when each progress phase starts.
fn phase_recorder() -> (chest::ProgressFn, Arc<Mutex<Vec<(&'static str, Instant)>>>) {
    let log = Arc::new(Mutex::new(Vec::<(&'static str, Instant)>::new()));
    let l = log.clone();
    let f: chest::ProgressFn = Arc::new(move |p: &Progress| {
        let mut l = l.lock().unwrap();
        if l.last().map(|(ph, _)| *ph != p.phase).unwrap_or(true) {
            l.push((p.phase, Instant::now()));
        }
    });
    (f, log)
}

fn fmt_dur(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s < 1.0 { format!("{:.0} ms", s * 1000.0) } else { format!("{s:.2} s") }
}

fn rate(bytes: u64, d: Duration) -> String {
    let s = d.as_secs_f64();
    if s <= 0.0 || bytes == 0 { return String::new(); }
    format!("{:.0} MB/s", bytes as f64 / MB as f64 / s)
}

struct Row {
    stage: String,
    time: Duration,
    bytes: u64,
}

fn run_dataset(base: &Path, d: &Dataset, keep: bool) -> chestlock_lib::error::Result<Vec<Row>> {
    let src = base.join("src").join(d.name);
    let t = Instant::now();
    let (files, bytes) = generate(&src, d)?;
    let gen = t.elapsed();
    println!("\n## {} — {} ({} files, {:.1} GB){}", d.name, d.what, files, bytes as f64 / 1e9,
        if gen > Duration::from_secs(1) { format!(", generated in {}", fmt_dur(gen)) } else { String::new() });

    let chest_path = base.join("chests").join(format!("{}.chest", d.name));
    let ws = base.join("ws").join(d.name);
    let _ = fs::remove_dir_all(&chest_path);
    let _ = fs::remove_dir_all(&ws);
    fs::create_dir_all(chest_path.parent().unwrap())?;
    fs::create_dir_all(ws.parent().unwrap())?;
    let mut rows = Vec::new();

    // Protect: encrypt + verify.
    let (sink, log) = phase_recorder();
    let t0 = Instant::now();
    let header = chest::create_chest(&chest_path, "benchmark-password", None, Some(&src), sink)?;
    let total = t0.elapsed();
    let phases = log.lock().unwrap().clone();
    let verify_start = phases.iter().find(|(p, _)| *p == "verifying").map(|(_, t)| *t);
    if let Some(vs) = verify_start {
        rows.push(Row { stage: "protect: encrypt".into(), time: vs - t0, bytes });
        rows.push(Row { stage: "protect: verify".into(), time: t0 + total - vs, bytes });
    }
    rows.push(Row { stage: "protect: total".into(), time: total, bytes });

    // Unlock: KDF, manifest, decrypt.
    let t = Instant::now();
    let key = chest::unlock_key(&header, "benchmark-password")?;
    rows.push(Row { stage: "unlock: password check".into(), time: t.elapsed(), bytes: 0 });
    let t = Instant::now();
    let manifest = chest::read_manifest(&chest_path, &header, &key)?;
    rows.push(Row { stage: "unlock: read manifest".into(), time: t.elapsed(), bytes: 0 });
    let t = Instant::now();
    chest::decrypt_tree(&chest_path, &header.id, &key, &manifest, &ws, chest::no_progress())?;
    rows.push(Row { stage: "unlock: decrypt".into(), time: t.elapsed(), bytes });

    // Lock with no change.
    let t = Instant::now();
    let m2 = chest::sync_workspace(&chest_path, &header, &key, &ws, &manifest, &manifest.settings, chest::no_progress())?;
    rows.push(Row { stage: "lock: save, nothing changed".into(), time: t.elapsed(), bytes: 0 });

    // Lock after editing 1% of the files (at least one).
    let file_entries: Vec<_> = m2.entries.iter().filter(|e| e.kind == chest::EntryKind::File).collect();
    let step = (file_entries.len() / 100).max(1);
    let mut changed = 0u64;
    for e in file_entries.iter().step_by(step) {
        let p = ws.join(&e.path);
        let mut f = fs::OpenOptions::new().append(true).open(&p)?;
        f.write_all(b"edited")?;
        changed += e.size;
    }
    let t = Instant::now();
    let _m3 = chest::sync_workspace(&chest_path, &header, &key, &ws, &m2, &m2.settings, chest::no_progress())?;
    rows.push(Row { stage: format!("lock: save, {} files edited", file_entries.len().div_ceil(step)), time: t.elapsed(), bytes: changed });

    let t = Instant::now();
    chest::remove_tree(&ws)?;
    rows.push(Row { stage: "lock: delete working copy".into(), time: t.elapsed(), bytes: 0 });

    if !keep {
        let _ = fs::remove_dir_all(&chest_path);
    }

    for r in &rows {
        println!("  {:<34} {:>10}  {:>10}", r.stage, fmt_dur(r.time), rate(r.bytes, r.time));
    }
    Ok(rows)
}

/// Raw cipher speed on one core, without any I/O.
fn cipher_speed() {
    use chacha20poly1305::aead::{AeadInPlace, KeyInit};
    use chacha20poly1305::{XChaCha20Poly1305, XNonce};
    let cipher = XChaCha20Poly1305::new(&[7u8; 32].into());
    let mut buf = vec![1u8; MB];
    let n = 512;
    let t = Instant::now();
    for i in 0..n {
        let mut nonce = [0u8; 24];
        nonce[..8].copy_from_slice(&(i as u64).to_le_bytes());
        let tag = cipher.encrypt_in_place_detached(XNonce::from_slice(&nonce), b"", &mut buf).unwrap();
        std::hint::black_box(tag);
    }
    let d = t.elapsed();
    println!("XChaCha20-Poly1305, one core, in memory: {}", rate((n * MB) as u64, d));
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut data = std::env::temp_dir().join("chestlock-perf");
    let mut only: Option<Vec<String>> = None;
    let mut keep = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--data" => data = PathBuf::from(args.next().expect("--data DIR")),
            "--only" => only = Some(args.next().expect("--only a,b").split(',').map(String::from).collect()),
            "--keep" => keep = true,
            _ => {
                eprintln!("usage: perf [--data DIR] [--only small,medium,photos,large] [--keep]");
                std::process::exit(2);
            }
        }
    }
    println!("# Chestlock performance — {} threads, data in {}", rayon::current_num_threads(), data.display());
    cipher_speed();
    for d in DATASETS {
        if only.as_ref().is_some_and(|o| !o.iter().any(|n| n == d.name)) {
            continue;
        }
        if let Err(e) = run_dataset(&data, d, keep) {
            eprintln!("{}: {e}", d.name);
            std::process::exit(1);
        }
    }
}
