use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use hkdf::Hkdf;
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Instant;
use zeroize::Zeroizing;

pub type Key = Zeroizing<[u8; 32]>;

pub const CHUNK: usize = 64 * 1024;
const TAG: usize = 16;
pub const HDR: usize = 16;

pub fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    rand::thread_rng().fill_bytes(&mut b);
    b
}

pub fn fill_random(buf: &mut [u8]) {
    rand::thread_rng().fill_bytes(buf);
}

pub fn random_id() -> String {
    hex::encode(random_bytes::<12>())
}

pub fn new_key() -> Key {
    Zeroizing::new(random_bytes::<32>())
}

pub fn key_from(bytes: &[u8]) -> Option<Key> {
    (bytes.len() == 32).then(|| {
        let mut k = Zeroizing::new([0u8; 32]);
        k.copy_from_slice(bytes);
        k
    })
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

pub fn argon(password: &str, salt: &[u8], m: u32, t: u32, p: u32) -> Result<Key, String> {
    let params = Params::new(m, t, p, Some(32)).map_err(es)?;
    let a = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; 32]);
    a.hash_password_into(password.as_bytes(), salt, out.as_mut()).map_err(es)?;
    Ok(out)
}

pub fn calibrate() -> (u32, u32, u32) {
    let m = 256 * 1024;
    let t0 = Instant::now();
    let _ = argon("calibration", &[0u8; 16], m, 1, 1);
    let one = t0.elapsed().as_secs_f64().max(0.02);
    let t = ((1.0 / one).round() as u32).clamp(2, 10);
    (m, t, 1)
}

pub fn hkdf(ikm: &[&[u8]], info: &[u8]) -> Key {
    let joined = Zeroizing::new(ikm.concat());
    let hk = Hkdf::<Sha256>::new(None, &joined);
    let mut out = Zeroizing::new([0u8; 32]);
    hk.expand(info, out.as_mut()).expect("hkdf length");
    out
}

pub fn subkey(master: &Key, info: &[u8]) -> Key {
    hkdf(&[master.as_ref()], info)
}

fn cipher(key: &Key) -> Aes256Gcm {
    Aes256Gcm::new_from_slice(key.as_ref()).expect("32-byte key")
}

pub fn seal(key: &Key, msg: &[u8], aad: &[u8]) -> Vec<u8> {
    let nonce = random_bytes::<12>();
    let mut out = nonce.to_vec();
    out.extend(
        cipher(key)
            .encrypt(Nonce::from_slice(&nonce), Payload { msg, aad })
            .expect("aes-gcm"),
    );
    out
}

pub fn open(key: &Key, data: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 12 + TAG {
        return Err("ciphertext too short".into());
    }
    cipher(key)
        .decrypt(Nonce::from_slice(&data[..12]), Payload { msg: &data[12..], aad })
        .map_err(|_| "decryption failed".to_string())
}

pub fn padme(len: u64) -> u64 {
    if len < 4 {
        return len;
    }
    let e = 63 - len.leading_zeros() as u64;
    let s = 64 - e.leading_zeros() as u64;
    let z = e - s;
    let mask = (1u64 << z) - 1;
    (len + mask) & !mask
}

fn n_chunks(plain: u64) -> u64 {
    plain.div_ceil(CHUNK as u64).max(1)
}

fn chunk_nonce(i: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&i.to_be_bytes());
    n
}

fn file_key(master: &Key, header: &[u8]) -> Key {
    let mut info = b"f".to_vec();
    info.extend_from_slice(header);
    subkey(master, &info)
}

pub struct EncWriter<W: Write> {
    out: W,
    cipher: Aes256Gcm,
    buf: Vec<u8>,
    counter: u64,
    total: u64,
}

impl<W: Write> EncWriter<W> {
    pub fn new(master: &Key, mut out: W) -> Result<Self, String> {
        let header = random_bytes::<HDR>();
        out.write_all(&header).map_err(es)?;
        Ok(Self { out, cipher: cipher(&file_key(master, &header)), buf: Vec::with_capacity(CHUNK), counter: 0, total: 0 })
    }

    fn flush_chunk(&mut self, last: bool) -> Result<(), String> {
        let ct = self
            .cipher
            .encrypt(Nonce::from_slice(&chunk_nonce(self.counter)), Payload { msg: &self.buf, aad: &[last as u8] })
            .map_err(|_| "encrypt failed".to_string())?;
        self.out.write_all(&ct).map_err(es)?;
        self.counter += 1;
        self.buf.clear();
        Ok(())
    }

    pub fn write(&mut self, mut data: &[u8]) -> Result<(), String> {
        while !data.is_empty() {
            if self.buf.len() == CHUNK {
                self.flush_chunk(false)?;
            }
            let take = (CHUNK - self.buf.len()).min(data.len());
            self.buf.extend_from_slice(&data[..take]);
            self.total += take as u64;
            data = &data[take..];
        }
        Ok(())
    }

    pub fn written(&self) -> u64 {
        self.total
    }

    pub fn finish(mut self) -> Result<(W, u64), String> {
        self.flush_chunk(true)?;
        let ct_len = HDR as u64 + self.counter * TAG as u64 + self.total;
        let mut pad = padme(ct_len) - ct_len;
        let mut block = vec![0u8; 64 * 1024];
        while pad > 0 {
            let n = pad.min(block.len() as u64) as usize;
            fill_random(&mut block[..n]);
            self.out.write_all(&block[..n]).map_err(es)?;
            pad -= n as u64;
        }
        self.out.flush().map_err(es)?;
        Ok((self.out, self.total))
    }
}

pub fn write_blob(master: &Key, dst: &Path, data: &[u8]) -> Result<u64, String> {
    let mut w = EncWriter::new(master, BufWriter::new(File::create(dst).map_err(es)?))?;
    w.write(data)?;
    let (out, len) = w.finish()?;
    out.into_inner().map_err(es)?.sync_all().map_err(es)?;
    Ok(len)
}

pub fn encrypt_file(master: &Key, src: &Path, dst: &Path, mut progress: impl FnMut(u64, u64)) -> Result<u64, String> {
    let f = File::open(src).map_err(es)?;
    let total = f.metadata().map_err(es)?.len();
    let mut input = BufReader::with_capacity(1 << 20, f);
    let mut w = EncWriter::new(master, BufWriter::with_capacity(1 << 20, File::create(dst).map_err(es)?))?;
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        let n = input.read(&mut buf).map_err(es)?;
        if n == 0 {
            break;
        }
        w.write(&buf[..n])?;
        done += n as u64;
        progress(done, total);
    }
    let (out, len) = w.finish()?;
    out.into_inner().map_err(es)?.sync_all().map_err(es)?;
    Ok(len)
}

pub struct EncReader {
    file: File,
    cipher: Aes256Gcm,
    pub len: u64,
    n: u64,
}

impl EncReader {
    pub fn open(master: &Key, path: &Path, plain_len: u64) -> Result<Self, String> {
        let mut file = File::open(path).map_err(es)?;
        let mut header = [0u8; HDR];
        file.read_exact(&mut header).map_err(es)?;
        Ok(Self { file, cipher: cipher(&file_key(master, &header)), len: plain_len, n: n_chunks(plain_len) })
    }

    pub fn read_range(&mut self, start: u64, end: u64) -> Result<Vec<u8>, String> {
        if start > end || end >= self.len {
            return Err("range out of bounds".into());
        }
        let c = CHUNK as u64;
        let (first, last) = (start / c, end / c);
        let plen = |i: u64| (self.len - i * c).min(c);
        let ct_len: u64 = (first..=last).map(|i| plen(i) + TAG as u64).sum();
        let mut ct = vec![0u8; ct_len as usize];
        self.file.seek(SeekFrom::Start(HDR as u64 + first * (c + TAG as u64))).map_err(es)?;
        self.file.read_exact(&mut ct).map_err(es)?;
        let mut out = Vec::with_capacity((end - start + 1) as usize);
        let mut pos = 0usize;
        for i in first..=last {
            let p = plen(i);
            let clen = p as usize + TAG;
            let pt = self
                .cipher
                .decrypt(
                    Nonce::from_slice(&chunk_nonce(i)),
                    Payload { msg: &ct[pos..pos + clen], aad: &[(i == self.n - 1) as u8] },
                )
                .map_err(|_| "chunk authentication failed".to_string())?;
            pos += clen;
            let cs = i * c;
            let a = (start.max(cs) - cs) as usize;
            let b = (end.min(cs + p - 1) - cs) as usize;
            out.extend_from_slice(&pt[a..=b]);
        }
        Ok(out)
    }

    pub fn read_all(&mut self) -> Result<Vec<u8>, String> {
        if self.len == 0 {
            let mut tag = [0u8; TAG];
            self.file.seek(SeekFrom::Start(HDR as u64)).map_err(es)?;
            self.file.read_exact(&mut tag).map_err(es)?;
            self.cipher
                .decrypt(Nonce::from_slice(&chunk_nonce(0)), Payload { msg: &tag, aad: &[1] })
                .map_err(|_| "chunk authentication failed".to_string())?;
            return Ok(Vec::new());
        }
        self.read_range(0, self.len - 1)
    }

    pub fn pump(&mut self, mut sink: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
        let step = CHUNK as u64 * 16;
        let mut pos = 0;
        while pos < self.len {
            let end = (pos + step).min(self.len) - 1;
            sink(&self.read_range(pos, end)?)?;
            pos = end + 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_tamper() {
        let dir = std::env::temp_dir().join(format!("ct-{}", random_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let key = new_key();
        for &n in &[0usize, 1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK, 200_000] {
            let data: Vec<u8> = (0..n).map(|i| (i * 31 % 251) as u8).collect();
            let p = dir.join(format!("f{n}"));
            let len = write_blob(&key, &p, &data).unwrap();
            assert_eq!(len, n as u64);
            let disk = std::fs::metadata(&p).unwrap().len();
            assert!(disk >= (HDR + n) as u64);
            let mut r = EncReader::open(&key, &p, len).unwrap();
            assert_eq!(r.read_all().unwrap(), data);
            if n > 10 {
                assert_eq!(r.read_range(3, 9).unwrap(), data[3..=9].to_vec());
            }
            assert!(EncReader::open(&new_key(), &p, len).unwrap().read_all().is_err());
            if n > CHUNK + 1 {
                assert!(EncReader::open(&key, &p, CHUNK as u64).unwrap().read_all().is_err());
            }
            let mut bytes = std::fs::read(&p).unwrap();
            bytes[HDR + 2] ^= 1;
            std::fs::write(&p, &bytes).unwrap();
            assert!(EncReader::open(&key, &p, len).unwrap().read_all().is_err());
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn padme_bounds() {
        for l in [4u64, 100, 1000, 65_536, 1_000_000, 123_456_789] {
            let p = padme(l);
            assert!(p >= l && (p - l) as f64 <= l as f64 * 0.13, "{l} -> {p}");
        }
    }
}
