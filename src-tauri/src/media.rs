use crate::crypto::{EncReader, Key};
use crate::AppState;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::http::{response::Builder, Request, Response};
use tauri::{AppHandle, Manager};

const MAX_SPAN: u64 = 4 * 1024 * 1024;
const MAX_EXPLICIT: u64 = 64 * 1024 * 1024;

fn be32(b: &[u8], o: usize) -> Option<u64> {
    b.get(o..o + 4).map(|x| u32::from_be_bytes(x.try_into().unwrap()) as u64)
}
fn be64(b: &[u8], o: usize) -> Option<u64> {
    b.get(o..o + 8).map(|x| u64::from_be_bytes(x.try_into().unwrap()))
}

fn box_head(r: &mut EncReader, off: u64) -> Option<([u8; 4], u64, u64)> {
    if off + 8 > r.len {
        return None;
    }
    let h = r.read_range(off, (off + 15).min(r.len - 1)).ok()?;
    let mut t = [0u8; 4];
    t.copy_from_slice(&h[4..8]);
    let (size, hdr) = match be32(&h, 0)? {
        1 => (be64(&h, 8)?, 16),
        0 => (r.len - off, 8),
        s => (s, 8),
    };
    (size >= hdr).then_some((t, size, hdr))
}

fn children(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut v = Vec::new();
    let mut i = 0usize;
    while i + 8 <= b.len() {
        let Some(mut size) = be32(b, i).map(|s| s as usize) else { break };
        let mut hdr = 8;
        if size == 1 {
            size = be64(b, i + 8).unwrap_or(0) as usize;
            hdr = 16;
        } else if size == 0 {
            size = b.len() - i;
        }
        if size < hdr || i + size > b.len() {
            break;
        }
        let mut t = [0u8; 4];
        t.copy_from_slice(&b[i + 4..i + 8]);
        v.push((t, &b[i + hdr..i + size]));
        i += size;
    }
    v
}
fn child<'a>(b: &'a [u8], t: &[u8; 4]) -> Option<&'a [u8]> {
    children(b).into_iter().find(|(x, _)| x == t).map(|(_, p)| p)
}

pub fn fmp4_playlist(r: &mut EncReader, id: &str, duration: Option<f64>) -> Option<String> {
    let (t0, s0, _) = box_head(r, 0)?;
    if &t0 != b"ftyp" {
        return None;
    }
    let (t1, moov_size, moov_hdr) = box_head(r, s0)?;
    if &t1 != b"moov" || moov_size > 8 << 20 {
        return None;
    }
    let moov = r.read_range(s0 + moov_hdr, s0 + moov_size - 1).ok()?;
    child(&moov, b"mvex")?;
    let init_end = s0 + moov_size;

    let mut track: Option<(u64, u64, bool)> = None;
    for (t, trak) in children(&moov) {
        if &t != b"trak" {
            continue;
        }
        let tkhd = child(trak, b"tkhd")?;
        let tid = if tkhd.first() == Some(&1) { be32(tkhd, 20)? } else { be32(tkhd, 12)? };
        let mdia = child(trak, b"mdia")?;
        let mdhd = child(mdia, b"mdhd")?;
        let scale = if mdhd.first() == Some(&1) { be32(mdhd, 20)? } else { be32(mdhd, 12)? };
        let is_video = child(mdia, b"hdlr").and_then(|h| h.get(8..12)) == Some(b"vide");
        if track.is_none() || (is_video && !track.unwrap().2) {
            track = Some((tid, scale.max(1), is_video));
        }
    }
    let (tid, scale, _) = track?;

    let mut segs: Vec<(u64, f64)> = Vec::new();
    let mut end_of_media = r.len;
    let mut off = init_end;
    while let Some((t, size, hdr)) = box_head(r, off) {
        match &t {
            b"moof" => {
                if size > 4 << 20 {
                    return None;
                }
                let moof = r.read_range(off + hdr, off + size - 1).ok()?;
                let start = children(&moof).into_iter().filter(|(t, _)| t == b"traf").find_map(|(_, traf)| {
                    let tfhd = child(traf, b"tfhd")?;
                    if be32(tfhd, 4)? != tid {
                        return None;
                    }
                    let tfdt = child(traf, b"tfdt")?;
                    let dt = if tfdt.first() == Some(&1) { be64(tfdt, 4)? } else { be32(tfdt, 4)? };
                    Some(dt as f64 / scale as f64)
                });
                if let Some(s) = start {
                    segs.push((off, s));
                }
            }
            b"mdat" | b"free" | b"skip" | b"sidx" | b"styp" | b"prft" | b"emsg" => {}
            _ => {
                end_of_media = off;
                break;
            }
        }
        off += size;
    }
    if segs.is_empty() {
        return None;
    }
    let total = duration.unwrap_or_else(|| {
        let n = segs.len();
        if n > 1 { segs[n - 1].1 + (segs[n - 1].1 - segs[0].1) / (n - 1) as f64 } else { 10.0 }
    });
    let t_start = segs[0].1;
    let mut lines = Vec::with_capacity(segs.len() * 3);
    let mut target = 1f64;
    for (i, &(o, s)) in segs.iter().enumerate() {
        let (next_off, next_t) = segs.get(i + 1).map(|&(o2, s2)| (o2, s2)).unwrap_or((end_of_media, total.max(s + 0.1)));
        let dur = (next_t - s).max(0.001);
        target = target.max(dur);
        lines.push(format!("#EXTINF:{dur:.3},\n#EXT-X-BYTERANGE:{}@{o}\n/f/{id}", next_off - o));
    }
    let _ = t_start;
    Some(format!(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{}\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-MAP:URI=\"/f/{id}\",BYTERANGE=\"{init_end}@0\"\n{}\n#EXT-X-ENDLIST\n",
        target.ceil() as u64,
        lines.join("\n")
    ))
}

fn base() -> Builder {
    Response::builder()
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-store")
}

pub fn parse_range(s: &str, len: u64) -> Option<(u64, Option<u64>)> {
    let spec = s.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        if n == 0 {
            return None;
        }
        let n = n.min(len);
        return Some((len - n, Some(len - 1)));
    }
    Some((a.parse().ok()?, if b.is_empty() { None } else { Some(b.parse().ok()?) }))
}

pub fn handle(app: &AppHandle, req: Request<Vec<u8>>) -> Response<Vec<u8>> {
    match serve(app, &req) {
        Ok(r) => r,
        Err((c, m)) => base().status(c).body(m.into_bytes()).unwrap(),
    }
}

fn serve(app: &AppHandle, req: &Request<Vec<u8>>) -> Result<Response<Vec<u8>>, (u16, String)> {
    let path = req.uri().path().trim_matches('/');
    let (route, id) = path.split_once('/').ok_or((400, "bad path".to_string()))?;
    if id.len() != 24 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err((400, "bad id".into()));
    }
    let st = app.state::<AppState>();
    let (key, item, dir) = {
        let s = st.store.lock();
        let key = s.key().map_err(|e| (403, e))?;
        let item = s.index().map_err(|e| (403, e))?.item(id).cloned().ok_or((404, "not found".to_string()))?;
        (key, item, s.dir.clone())
    };
    let small = |blob: &crate::model::Blob, mime: &str| -> Result<Response<Vec<u8>>, (u16, String)> {
        let data = EncReader::open(&key, &dir.join(&blob.file), blob.len)
            .and_then(|mut r| r.read_all())
            .map_err(|e| (500, e))?;
        Ok(base().status(200).header("Content-Type", mime).body(data).unwrap())
    };
    match route {
        "t" => small(item.thumb.as_ref().ok_or((404, "no thumb".to_string()))?, "image/jpeg"),
        "s" => small(&item.sb.as_ref().ok_or((404, "no storyboard".to_string()))?.blob, "image/jpeg"),
        "m" => {
            let mut r = EncReader::open(&key, &dir.join(&item.file), item.size).map_err(|e| (500, e))?;
            let text = fmp4_playlist(&mut r, id, item.duration).ok_or((404, "not a fragmented mp4".to_string()))?;
            Ok(base().status(200).header("Content-Type", "application/vnd.apple.mpegurl").body(text.into_bytes()).unwrap())
        }
        "f" => {
            let mut r = EncReader::open(&key, &dir.join(&item.file), item.size).map_err(|e| (500, e))?;
            let len = r.len;
            let ok = |b: Builder| b.header("Content-Type", &item.mime).header("Accept-Ranges", "bytes");
            if len == 0 {
                return Ok(ok(base().status(200)).body(vec![]).unwrap());
            }
            match req.headers().get("range").and_then(|h| h.to_str().ok()) {
                Some(h) => {
                    let unsat = || base().status(416).header("Content-Range", format!("bytes */{len}")).body(vec![]).unwrap();
                    let Some((start, end)) = parse_range(h, len) else { return Ok(unsat()) };
                    if start >= len {
                        return Ok(unsat());
                    }
                    let end = match end {
                        None => (start + MAX_SPAN - 1).min(len - 1),
                        Some(e) => e.min(len - 1).min(start + MAX_EXPLICIT - 1),
                    };
                    let body = r.read_range(start, end).map_err(|e| (500, e))?;
                    Ok(ok(base().status(206))
                        .header("Content-Range", format!("bytes {start}-{end}/{len}"))
                        .header("Content-Length", body.len().to_string())
                        .body(body)
                        .unwrap())
                }
                None => {
                    if len > 512 << 20 {
                        return Err((413, "use range requests".into()));
                    }
                    let body = r.read_range(0, len - 1).map_err(|e| (500, e))?;
                    Ok(ok(base().status(200)).body(body).unwrap())
                }
            }
        }
        _ => Err((404, "unknown".into())),
    }
}

pub struct Loopback {
    pub url: String,
    stop: Arc<AtomicBool>,
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Loopback {
    pub fn start(key: Key, path: PathBuf, len: u64, mime: String) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let token = hex::encode(crate::crypto::random_bytes::<32>());
        let stop = Arc::new(AtomicBool::new(false));
        let (stop2, tok2) = (stop.clone(), token.clone());
        std::thread::spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((s, _)) => {
                        let (k, p, m, t, st) = (key.clone(), path.clone(), mime.clone(), tok2.clone(), stop2.clone());
                        std::thread::spawn(move || {
                            let _ = conn(s, &k, &p, len, &m, &t, &st);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(15)),
                }
            }
        });
        Ok(Self { url: format!("http://127.0.0.1:{port}/{token}"), stop })
    }
}

fn conn(s: TcpStream, key: &Key, path: &PathBuf, len: u64, mime: &str, token: &str, stop: &AtomicBool) -> std::io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_read_timeout(Some(Duration::from_secs(20)))?;
    let mut rd = BufReader::new(s.try_clone()?);
    let mut line = String::new();
    rd.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let mut range = None;
    loop {
        let mut h = String::new();
        if rd.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range = Some(v.trim().to_string());
            }
        }
    }
    let mut w = s;
    let want = format!("/{token}");
    let ok = target.len() == want.len() && target.bytes().zip(want.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0;
    if !ok || (method != "GET" && method != "HEAD") {
        return w.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    let (start, end, status) = match range.as_deref().and_then(|r| parse_range(r, len)) {
        Some((a, b)) if a < len => (a, b.unwrap_or(len - 1).min(len - 1), 206),
        Some(_) => {
            return w.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{len}\r\nConnection: close\r\n\r\n").as_bytes());
        }
        None => (0, len.saturating_sub(1), 200),
    };
    let body_len = if len == 0 { 0 } else { end - start + 1 };
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {body_len}\r\nConnection: close\r\n",
        if status == 206 { "Partial Content" } else { "OK" }
    );
    if status == 206 {
        head += &format!("Content-Range: bytes {start}-{end}/{len}\r\n");
    }
    head += "\r\n";
    w.write_all(head.as_bytes())?;
    if method == "HEAD" || len == 0 {
        return Ok(());
    }
    let mut r = EncReader::open(key, path, len).map_err(std::io::Error::other)?;
    let mut pos = start;
    while pos <= end && !stop.load(Ordering::SeqCst) {
        let e = (pos + (1 << 20) - 1).min(end);
        w.write_all(&r.read_range(pos, e).map_err(std::io::Error::other)?)?;
        pos = e + 1;
    }
    Ok(())
}
