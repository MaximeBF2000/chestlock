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
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;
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

/// Encrypts the file at `src` into `dst` using the chunked stream format.
/// `on_bytes` is called with the number of plaintext bytes processed.
pub fn encrypt_file(
    key: &[u8; 32],
    aad: &[u8],
    src: &Path,
    dst: &Path,
    on_bytes: &dyn Fn(u64),
) -> Result<()> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut prefix = [0u8; NONCE_PREFIX_LEN];
    rand::thread_rng().fill_bytes(&mut prefix);

    let mut reader = BufReader::with_capacity(CHUNK_SIZE, File::open(src)?);
    let out = File::create(dst)?;
    let mut writer = BufWriter::with_capacity(CHUNK_SIZE + 64, out);
    writer.write_all(BLOB_MAGIC)?;
    writer.write_all(&prefix)?;
    writer.write_all(&(CHUNK_SIZE as u32).to_le_bytes())?;

    // Double buffering lets us know whether the current chunk is the last.
    let mut cur = vec![0u8; CHUNK_SIZE];
    let mut next = vec![0u8; CHUNK_SIZE];
    let mut cur_len = read_full(&mut reader, &mut cur)?;
    let mut counter: u32 = 0;
    loop {
        let next_len = if cur_len == CHUNK_SIZE { read_full(&mut reader, &mut next)? } else { 0 };
        let last = next_len == 0;
        let ct = cipher
            .encrypt(&chunk_nonce(&prefix, counter, last), Payload { msg: &cur[..cur_len], aad })
            .map_err(|_| Error::Crypto)?;
        writer.write_all(&ct)?;
        on_bytes(cur_len as u64);
        if last {
            break;
        }
        counter = counter.checked_add(1).ok_or(Error::Crypto)?;
        std::mem::swap(&mut cur, &mut next);
        cur_len = next_len;
    }
    // Wipe plaintext buffers.
    zeroize::Zeroize::zeroize(&mut cur);
    zeroize::Zeroize::zeroize(&mut next);
    let file = writer.into_inner().map_err(|e| Error::Io(e.into_error()))?;
    file.sync_data()?;
    Ok(())
}

/// Decrypts a blob into `dst` (or only authenticates it when `dst` is None).
pub fn decrypt_file(
    key: &[u8; 32],
    aad: &[u8],
    src: &Path,
    dst: Option<&Path>,
    on_bytes: &dyn Fn(u64),
) -> Result<()> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let f = File::open(src)?;
    let total = f.metadata()?.len();
    let mut reader = BufReader::with_capacity(CHUNK_SIZE + 64, f);
    let mut header = [0u8; BLOB_HEADER_LEN];
    if read_full(&mut reader, &mut header)? != BLOB_HEADER_LEN || &header[..4] != BLOB_MAGIC {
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

    let mut writer = match dst {
        Some(p) => Some(BufWriter::with_capacity(chunk_size, File::create(p)?)),
        None => None,
    };
    let mut buf = vec![0u8; chunk_size + TAG_LEN];
    for i in 0..n_chunks {
        let last = i == n_chunks - 1;
        let want = if last { (payload - i * enc_chunk) as usize } else { enc_chunk as usize };
        if want < TAG_LEN {
            return Err(Error::Corrupt("truncated chunk".into()));
        }
        let got = read_full(&mut reader, &mut buf[..want])?;
        if got != want {
            return Err(Error::Corrupt("truncated blob".into()));
        }
        let mut pt = cipher
            .decrypt(&chunk_nonce(&prefix, i as u32, last), Payload { msg: &buf[..want], aad })
            .map_err(|_| Error::Crypto)?;
        if let Some(w) = writer.as_mut() {
            w.write_all(&pt)?;
        }
        on_bytes(pt.len() as u64);
        zeroize::Zeroize::zeroize(&mut pt);
    }
    if let Some(w) = writer {
        w.into_inner().map_err(|e| Error::Io(e.into_error()))?;
    }
    Ok(())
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
