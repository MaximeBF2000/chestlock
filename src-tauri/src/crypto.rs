//! Cryptographic primitives used by Chestlock.
//!
//! * Password → key-encryption-key with Argon2id.
//! * A random 256-bit master key is wrapped (XChaCha20-Poly1305) by the KEK,
//!   so changing the password never requires re-encrypting content.
//! * File contents are encrypted with a chunked STREAM construction over
//!   XChaCha20-Poly1305 (1 MiB chunks, counter + last-chunk flag in nonce),
//!   which gives authenticated, truncation-resistant, constant-memory
//!   encryption of arbitrarily large files.

use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::FileExt;
use std::path::Path;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, AeadInPlace, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{Error, Result};

pub type Key = Zeroizing<[u8; 32]>;

pub const BLOB_MAGIC: &[u8; 4] = b"CLB1";
pub const NONCE_PREFIX_LEN: usize = 19;
pub const BLOB_HEADER_LEN: usize = 4 + NONCE_PREFIX_LEN + 4;
pub const CHUNK_SIZE: usize = 1024 * 1024;
const TAG_LEN: usize = 16;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KdfParams {
    pub alg: String,
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
    pub salt: String,
}

impl KdfParams {
    pub fn new_random() -> Self {
        let mut salt = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt);
        KdfParams {
            alg: "argon2id".into(),
            m_cost: 64 * 1024,
            t_cost: 3,
            p_cost: 4,
            salt: b64(&salt),
        }
    }
}

pub fn b64(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn unb64(s: &str) -> Result<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|_| Error::Corrupt("invalid base64".into()))
}

pub fn random_key() -> Key {
    let mut k = Zeroizing::new([0u8; 32]);
    rand::thread_rng().fill_bytes(k.as_mut());
    k
}

pub fn random_id() -> String {
    let mut b = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

pub fn derive_kek(password: &str, p: &KdfParams) -> Result<Key> {
    if p.alg != "argon2id" {
        return Err(Error::Corrupt(format!("unsupported KDF {}", p.alg)));
    }
    let salt = unb64(&p.salt)?;
    let params = Params::new(p.m_cost, p.t_cost, p.p_cost, Some(32))
        .map_err(|e| Error::Corrupt(format!("bad KDF params: {e}")))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(password.as_bytes(), &salt, out.as_mut())
        .map_err(|e| Error::Corrupt(format!("KDF failure: {e}")))?;
    Ok(out)
}

/// Encrypts a small message; output = nonce(24) || ciphertext+tag.
pub fn seal(key: &[u8; 32], aad: &[u8], msg: &[u8]) -> Result<Vec<u8>> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut nonce = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut nonce);
    let ct = cipher
        .encrypt(XNonce::from_slice(&nonce), Payload { msg, aad })
        .map_err(|_| Error::Crypto)?;
    let mut out = Vec::with_capacity(24 + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn open(key: &[u8; 32], aad: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if data.len() < 24 + TAG_LEN {
        return Err(Error::Crypto);
    }
    let cipher = XChaCha20Poly1305::new(key.into());
    cipher
        .decrypt(XNonce::from_slice(&data[..24]), Payload { msg: &data[24..], aad })
        .map_err(|_| Error::Crypto)
}

fn chunk_nonce(prefix: &[u8; NONCE_PREFIX_LEN], counter: u32, last: bool) -> XNonce {
    let mut n = [0u8; 24];
    n[..NONCE_PREFIX_LEN].copy_from_slice(prefix);
    n[NONCE_PREFIX_LEN..NONCE_PREFIX_LEN + 4].copy_from_slice(&counter.to_be_bytes());
    n[23] = last as u8;
    *XNonce::from_slice(&n)
}

/// Fills `buf` as much as possible; returns bytes read (short only at EOF).
fn read_full<R: Read>(r: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Files at least this big are split across cores, one chunk per task.
/// Smaller files are handled whole by one core (the tree is already
/// processed in parallel, file by file).
pub const PARALLEL_MIN: u64 = 4 * CHUNK_SIZE as u64;

/// Progress callback, called with the number of plaintext bytes processed.
pub type OnBytes<'a> = &'a (dyn Fn(u64) + Sync);

fn blob_header(prefix: &[u8; NONCE_PREFIX_LEN], chunk_size: usize) -> [u8; BLOB_HEADER_LEN] {
    let mut h = [0u8; BLOB_HEADER_LEN];
    h[..4].copy_from_slice(BLOB_MAGIC);
    h[4..4 + NONCE_PREFIX_LEN].copy_from_slice(prefix);
    h[4 + NONCE_PREFIX_LEN..].copy_from_slice(&(chunk_size as u32).to_le_bytes());
    h
}

/// Encrypts `src` into a new blob at `dst`.
///
/// Data is not fsynced here: callers write many blobs, then flush them in one
/// parallel pass (see `chest::sync_files`), which is far cheaper on APFS than
/// syncing each file as it is written.
pub fn encrypt_file(key: &[u8; 32], aad: &[u8], src: &Path, dst: &Path, on_bytes: OnBytes) -> Result<()> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut prefix = [0u8; NONCE_PREFIX_LEN];
    rand::thread_rng().fill_bytes(&mut prefix);
    let input = File::open(src)?;
    let size = input.metadata()?.len();
    let mut out = File::create(dst)?;

    if size >= PARALLEL_MIN {
        match encrypt_chunks_parallel(&cipher, aad, &prefix, &input, &out, size, on_bytes) {
            Ok(()) => {
                out.write_all_at(&blob_header(&prefix, CHUNK_SIZE), 0)?;
                return Ok(());
            }
            // The file shrank while we read it: start over, sequentially.
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                out.set_len(0)?;
                rand::thread_rng().fill_bytes(&mut prefix);
            }
            Err(e) => return Err(e),
        }
    }

    out.write_all(&blob_header(&prefix, CHUNK_SIZE))?;
    // Read at most `size` bytes: data appended meanwhile is picked up by the
    // next save, because the file's mtime changed.
    let mut reader = (&input).take(size);
    let cap = (size as usize).clamp(1, CHUNK_SIZE);
    let mut cur = Zeroizing::new(vec![0u8; cap + TAG_LEN]);
    let mut next = Zeroizing::new(vec![0u8; if size as usize >= CHUNK_SIZE { cap + TAG_LEN } else { 0 }]);
    let mut cur_len = read_full(&mut reader, &mut cur[..cap])?;
    let mut counter: u32 = 0;
    loop {
        // Look one chunk ahead to know whether this one is the last.
        let next_len = if cur_len == CHUNK_SIZE { read_full(&mut reader, &mut next[..cap])? } else { 0 };
        let last = next_len == 0;
        let tag = cipher
            .encrypt_in_place_detached(&chunk_nonce(&prefix, counter, last), aad, &mut cur[..cur_len])
            .map_err(|_| Error::Crypto)?;
        cur[cur_len..cur_len + TAG_LEN].copy_from_slice(&tag);
        out.write_all(&cur[..cur_len + TAG_LEN])?;
        on_bytes(cur_len as u64);
        if last {
            break;
        }
        counter = counter.checked_add(1).ok_or(Error::Crypto)?;
        std::mem::swap(&mut cur, &mut next);
        cur_len = next_len;
    }
    Ok(())
}

fn encrypt_chunks_parallel(
    cipher: &XChaCha20Poly1305,
    aad: &[u8],
    prefix: &[u8; NONCE_PREFIX_LEN],
    input: &File,
    out: &File,
    size: u64,
    on_bytes: OnBytes,
) -> Result<()> {
    let chunk = CHUNK_SIZE as u64;
    let n = size.div_ceil(chunk);
    if n > u32::MAX as u64 {
        return Err(Error::Invalid("file too large".into()));
    }
    out.set_len(BLOB_HEADER_LEN as u64 + size + n * TAG_LEN as u64)?;
    (0..n).into_par_iter().try_for_each_init(
        || Zeroizing::new(vec![0u8; CHUNK_SIZE + TAG_LEN]),
        |buf, i| -> Result<()> {
            let off = i * chunk;
            let len = (size - off).min(chunk) as usize;
            input.read_exact_at(&mut buf[..len], off)?;
            let tag = cipher
                .encrypt_in_place_detached(&chunk_nonce(prefix, i as u32, i == n - 1), aad, &mut buf[..len])
                .map_err(|_| Error::Crypto)?;
            buf[len..len + TAG_LEN].copy_from_slice(&tag);
            out.write_all_at(&buf[..len + TAG_LEN], BLOB_HEADER_LEN as u64 + i * (chunk + TAG_LEN as u64))?;
            on_bytes(len as u64);
            Ok(())
        },
    )
}

/// Decrypts and authenticates the blob at `src`. With `dst`, the plaintext is
/// written there; without, the blob is only verified.
pub fn decrypt_file(key: &[u8; 32], aad: &[u8], src: &Path, dst: Option<&Path>, on_bytes: OnBytes) -> Result<()> {
    let out = match dst {
        Some(p) => Some(File::create(p)?),
        None => None,
    };
    decrypt_into(key, aad, src, out.as_ref(), on_bytes)
}

/// Like `decrypt_file`, writing into an already open file.
pub fn decrypt_into(key: &[u8; 32], aad: &[u8], src: &Path, out: Option<&File>, on_bytes: OnBytes) -> Result<()> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut input = File::open(src)?;
    let total = input.metadata()?.len();
    let mut header = [0u8; BLOB_HEADER_LEN];
    if read_full(&mut input, &mut header)? != BLOB_HEADER_LEN || &header[..4] != BLOB_MAGIC {
        return Err(Error::Corrupt("bad blob header".into()));
    }
    let mut prefix = [0u8; NONCE_PREFIX_LEN];
    prefix.copy_from_slice(&header[4..4 + NONCE_PREFIX_LEN]);
    let chunk_size = u32::from_le_bytes(header[4 + NONCE_PREFIX_LEN..].try_into().unwrap()) as usize;
    if chunk_size == 0 || chunk_size > 64 * 1024 * 1024 {
        return Err(Error::Corrupt("bad chunk size".into()));
    }
    let payload = total.saturating_sub(BLOB_HEADER_LEN as u64);
    let enc_chunk = (chunk_size + TAG_LEN) as u64;
    if payload < TAG_LEN as u64 {
        return Err(Error::Corrupt("truncated blob".into()));
    }
    let n_chunks = payload.div_ceil(enc_chunk);
    if n_chunks > u32::MAX as u64 {
        return Err(Error::Corrupt("blob too large".into()));
    }
    let plain_len = payload - n_chunks * TAG_LEN as u64;
    // Every chunk but the last must be full, and the last can't be empty
    // unless it's the only one.
    let last_enc = payload - (n_chunks - 1) * enc_chunk;
    if last_enc < TAG_LEN as u64 || (n_chunks > 1 && last_enc == TAG_LEN as u64) {
        return Err(Error::Corrupt("truncated chunk".into()));
    }

    // Chunk i: ciphertext at header + i * enc_chunk, plaintext at i * chunk_size.
    let do_chunk = |buf: &mut [u8], i: u64, read: &mut dyn FnMut(&mut [u8], u64) -> std::io::Result<()>| -> Result<()> {
        let last = i == n_chunks - 1;
        let want = if last { last_enc as usize } else { enc_chunk as usize };
        read(&mut buf[..want], BLOB_HEADER_LEN as u64 + i * enc_chunk).map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof { Error::Corrupt("truncated blob".into()) } else { e.into() }
        })?;
        let (data, tag) = buf[..want].split_at_mut(want - TAG_LEN);
        cipher
            .decrypt_in_place_detached(&chunk_nonce(&prefix, i as u32, last), aad, data, (&*tag).into())
            .map_err(|_| Error::Crypto)?;
        if let Some(o) = out {
            o.write_all_at(data, i * chunk_size as u64)?;
        }
        on_bytes(data.len() as u64);
        Ok(())
    };

    if let Some(o) = out {
        o.set_len(plain_len)?;
    }
    if plain_len >= PARALLEL_MIN {
        let src_file = &input;
        (0..n_chunks).into_par_iter().try_for_each_init(
            || Zeroizing::new(vec![0u8; chunk_size + TAG_LEN]),
            |buf, i| do_chunk(buf, i, &mut |b, off| src_file.read_exact_at(b, off)),
        )
    } else {
        let mut buf = Zeroizing::new(vec![0u8; (enc_chunk.min(payload)) as usize]);
        for i in 0..n_chunks {
            do_chunk(&mut buf, i, &mut |b, _| input.read_exact(b))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_roundtrip() {
        let k = random_key();
        let c = seal(&k, b"aad", b"hello").unwrap();
        assert_eq!(open(&k, b"aad", &c).unwrap(), b"hello");
        assert!(open(&k, b"other", &c).is_err());
    }

    #[test]
    fn stream_roundtrip_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let k = random_key();
        for size in [0usize, 1, 1000, CHUNK_SIZE - 1, CHUNK_SIZE, CHUNK_SIZE + 1, 3 * CHUNK_SIZE + 17] {
            let data: Vec<u8> = (0..size).map(|i| (i * 31 % 251) as u8).collect();
            let src = dir.path().join("src");
            let enc = dir.path().join("enc");
            let out = dir.path().join("out");
            std::fs::write(&src, &data).unwrap();
            encrypt_file(&k, b"x", &src, &enc, &|_| {}).unwrap();
            decrypt_file(&k, b"x", &enc, Some(&out), &|_| {}).unwrap();
            assert_eq!(std::fs::read(&out).unwrap(), data, "size {size}");
            // Truncation must be detected (drop the final chunk if multi-chunk).
            if size > CHUNK_SIZE {
                let mut e = std::fs::read(&enc).unwrap();
                e.truncate(BLOB_HEADER_LEN + CHUNK_SIZE + TAG_LEN);
                std::fs::write(&enc, &e).unwrap();
                assert!(decrypt_file(&k, b"x", &enc, None, &|_| {}).is_err());
            }
        }
    }

    /// Reference implementation of the blob format, chunk by chunk, so the
    /// parallel paths are checked against the format and not just themselves.
    fn reference_encrypt(key: &[u8; 32], aad: &[u8], data: &[u8]) -> Vec<u8> {
        let cipher = XChaCha20Poly1305::new(key.into());
        let prefix = [9u8; NONCE_PREFIX_LEN];
        let mut out = blob_header(&prefix, CHUNK_SIZE).to_vec();
        let chunks: Vec<&[u8]> = if data.is_empty() { vec![&[][..]] } else { data.chunks(CHUNK_SIZE).collect() };
        for (i, c) in chunks.iter().enumerate() {
            let n = chunk_nonce(&prefix, i as u32, i == chunks.len() - 1);
            out.extend(cipher.encrypt(&n, Payload { msg: c, aad }).unwrap());
        }
        out
    }

    fn reference_decrypt(key: &[u8; 32], aad: &[u8], blob: &[u8]) -> Vec<u8> {
        let cipher = XChaCha20Poly1305::new(key.into());
        let prefix: [u8; NONCE_PREFIX_LEN] = blob[4..4 + NONCE_PREFIX_LEN].try_into().unwrap();
        let body = &blob[BLOB_HEADER_LEN..];
        let chunks: Vec<&[u8]> = body.chunks(CHUNK_SIZE + TAG_LEN).collect();
        let mut out = Vec::new();
        for (i, c) in chunks.iter().enumerate() {
            let n = chunk_nonce(&prefix, i as u32, i == chunks.len() - 1);
            out.extend(cipher.decrypt(&n, Payload { msg: c, aad }).unwrap());
        }
        out
    }

    #[test]
    fn parallel_paths_match_the_format() {
        let dir = tempfile::tempdir().unwrap();
        let k = random_key();
        let p = PARALLEL_MIN as usize;
        for size in [p - 1, p, p + 17, 6 * CHUNK_SIZE, 9 * CHUNK_SIZE + 5] {
            let data: Vec<u8> = (0..size).map(|i| (i * 7 % 253) as u8).collect();
            let (src, enc, out) = (dir.path().join("s"), dir.path().join("e"), dir.path().join("o"));
            std::fs::write(&src, &data).unwrap();
            encrypt_file(&k, b"x", &src, &enc, &|_| {}).unwrap();
            let blob = std::fs::read(&enc).unwrap();
            assert_eq!(reference_decrypt(&k, b"x", &blob), data, "encrypt, size {size}");
            std::fs::write(&enc, reference_encrypt(&k, b"x", &data)).unwrap();
            decrypt_file(&k, b"x", &enc, Some(&out), &|_| {}).unwrap();
            assert_eq!(std::fs::read(&out).unwrap(), data, "decrypt, size {size}");
            // Any flipped byte, in any chunk, is rejected.
            let mut bad = std::fs::read(&enc).unwrap();
            let mid = BLOB_HEADER_LEN + bad.len() / 2 - BLOB_HEADER_LEN / 2;
            bad[mid] ^= 1;
            std::fs::write(&enc, &bad).unwrap();
            assert!(decrypt_file(&k, b"x", &enc, None, &|_| {}).is_err(), "tamper, size {size}");
        }
    }

    #[test]
    fn progress_counts_every_byte() {
        let dir = tempfile::tempdir().unwrap();
        let k = random_key();
        let size = 5 * CHUNK_SIZE + 3;
        let (src, enc) = (dir.path().join("s"), dir.path().join("e"));
        std::fs::write(&src, vec![1u8; size]).unwrap();
        let n = std::sync::atomic::AtomicU64::new(0);
        encrypt_file(&k, b"x", &src, &enc, &|b| { n.fetch_add(b, std::sync::atomic::Ordering::Relaxed); }).unwrap();
        assert_eq!(n.load(std::sync::atomic::Ordering::Relaxed), size as u64);
        n.store(0, std::sync::atomic::Ordering::Relaxed);
        decrypt_file(&k, b"x", &enc, None, &|b| { n.fetch_add(b, std::sync::atomic::Ordering::Relaxed); }).unwrap();
        assert_eq!(n.load(std::sync::atomic::Ordering::Relaxed), size as u64);
    }

    #[test]
    fn kdf_is_deterministic() {
        let p = KdfParams { m_cost: 1024, t_cost: 1, p_cost: 1, ..KdfParams::new_random() };
        let a = derive_kek("pw", &p).unwrap();
        let b = derive_kek("pw", &p).unwrap();
        let c = derive_kek("pw2", &p).unwrap();
        assert_eq!(*a, *b);
        assert_ne!(*a, *c);
    }
}
