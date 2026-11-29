use crate::crypto::{self, EncReader, EncWriter, Key};
use crate::media::Loopback;
use crate::model::{now, Blob, Item, Job, Settings, Storyboard, Sub};
use crate::tools::{self, SbFeed, Tools};
use crate::{net, AppState};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Default)]
pub struct Jobs {
    ctl: Mutex<HashMap<String, Ctl>>,
    secrets: Mutex<HashMap<String, String>>,
    pub maintenance: AtomicBool,
}

#[derive(Clone, Default)]
pub struct Ctl {
    cancel: Arc<AtomicBool>,
    pids: Arc<Mutex<Vec<u32>>>,
}

impl Ctl {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
    fn track(&self, c: &Child) {
        self.pids.lock().push(c.id());
    }
}

impl Jobs {
    pub fn cancel(&self, id: &str) {
        if let Some(c) = self.ctl.lock().get(id) {
            c.cancel.store(true, Ordering::SeqCst);
            for pid in c.pids.lock().iter() {
                tools::kill_tree(*pid);
            }
        }
    }
    pub fn cancel_all(&self) {
        let ids: Vec<String> = self.ctl.lock().keys().cloned().collect();
        for id in ids {
            self.cancel(&id);
        }
    }
    pub fn running(&self) -> usize {
        self.ctl.lock().len()
    }
    pub fn set_secret(&self, id: &str, code: String) {
        self.secrets.lock().insert(id.to_string(), code);
    }
}

fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

const CANCELLED: &str = "\u{0}cancelled";

pub fn new_job(kind: &str, url: Option<String>, title: Option<String>, payload: Value) -> Job {
    Job {
        id: hex::encode(crypto::random_bytes::<6>()),
        kind: kind.into(),
        status: "queued".into(),
        url,
        title,
        payload,
        created: now(),
        ..Default::default()
    }
}

fn emit(app: &AppHandle, j: &Job) {
    let _ = app.emit("job", j);
}

fn update(app: &AppHandle, id: &str, persist: bool, f: impl FnOnce(&mut Job)) {
    let st = app.state::<AppState>();
    let mut s = st.store.lock();
    let Ok(idx) = s.index_mut() else { return };
    let Some(j) = idx.job_mut(id) else { return };
    f(j);
    let snapshot = j.clone();
    if persist {
        let _ = s.save();
    }
    drop(s);
    emit(app, &snapshot);
}

struct Ctx {
    key: Key,
    dir: PathBuf,
    settings: Settings,
    tools: Tools,
    proxy: Option<String>,
    cookies: Option<String>,
}

fn ctx(app: &AppHandle) -> Result<Ctx, String> {
    let st = app.state::<AppState>();
    let s = st.store.lock();
    let idx = s.index()?;
    Ok(Ctx {
        key: s.key()?,
        dir: s.dir.clone(),
        tools: tools::resolve(&idx.settings),
        proxy: net::proxy_of(&idx.settings),
        cookies: idx.cookies.clone(),
        settings: idx.settings.clone(),
    })
}

fn add_item(app: &AppHandle, key: &Key, item: Item) -> Result<(), String> {
    let st = app.state::<AppState>();
    let mut s = st.store.lock();
    if s.key().ok().as_ref() != Some(key) {
        return Err("vault was locked".into());
    }
    s.index_mut()?.items.push(item);
    s.save()?;
    drop(s);
    let _ = app.emit("library", ());
    Ok(())
}

fn disk_guard(c: &Ctx) -> Result<(), String> {
    if let Some((free, _)) = tools::disk_free(&c.dir) {
        if (free as f64) < c.settings.disk_min_gb * 1024f64.powi(3) {
            return Err(format!("Less than {} GB free on disk; refusing to download", c.settings.disk_min_gb));
        }
    }
    Ok(())
}

pub fn write_blob(key: &Key, dir: &Path, data: &[u8]) -> Result<Blob, String> {
    let name = format!("f_{}", hex::encode(crypto::random_bytes::<8>()));
    let len = crypto::write_blob(key, &dir.join(&name), data)?;
    Ok(Blob { file: name, len })
}

struct TempFile(PathBuf);
impl Drop for TempFile {
    fn drop(&mut self) {
        if let Ok(len) = std::fs::metadata(&self.0).map(|m| m.len()) {
            let _ = std::fs::write(&self.0, vec![0u8; len as usize]);
        }
        let _ = std::fs::remove_file(&self.0);
    }
}

fn ytdlp_base(c: &Ctx, url: &str, cookie: &Option<TempFile>) -> Result<std::process::Command, String> {
    let mut cmd = tools::cmd(&c.tools.ytdlp, "yt-dlp")?;
    cmd.args(["--no-update", "--no-warnings", "--no-colors", "--encoding", "utf-8"]).env("PYTHONIOENCODING", "utf-8");
    if let Some(p) = &c.proxy {
        cmd.args(["--proxy", p]);
    }
    if let Some(t) = cookie {
        cmd.arg("--cookies").arg(&t.0);
    }
    let lower = url.to_lowercase();
    if tools::IMPERSONATE_HOSTS.iter().any(|h| lower.contains(h)) && tools::can_impersonate(&c.tools) {
        cmd.args(["--impersonate", "chrome"]);
    }
    Ok(cmd)
}

fn cookie_file(c: &Ctx) -> Option<TempFile> {
    let text = c.cookies.as_ref()?;
    let p = c.dir.join(format!("t_{}", hex::encode(crypto::random_bytes::<6>())));
    std::fs::write(&p, text).ok()?;
    Some(TempFile(p))
}

pub fn ytdlp_json(c_tools: &Tools, settings: &Settings, cookies: &Option<String>, dir: &Path, url: &str, flat: bool, ctl: Option<&Ctl>) -> Result<Value, String> {
    let c = Ctx { key: crypto::new_key(), dir: dir.to_path_buf(), settings: settings.clone(), tools: c_tools.clone(), proxy: net::proxy_of(settings), cookies: cookies.clone() };
    let ck = cookie_file(&c);
    let mut cmd = ytdlp_base(&c, url, &ck)?;
    cmd.arg("-J");
    if flat {
        cmd.args(["--flat-playlist", "--playlist-items", "1-100"]);
    } else {
        cmd.arg("--no-playlist");
    }
    let child = cmd.arg("--").arg(url).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(es)?;
    if let Some(k) = ctl {
        k.track(&child);
    }
    let out = child.wait_with_output().map_err(es)?;
    if ctl.is_some_and(|k| k.cancelled()) {
        return Err(CANCELLED.into());
    }
    if !out.status.success() {
        let e = String::from_utf8_lossy(&out.stderr);
        let line = e.lines().rev().find(|l| l.contains("ERROR")).unwrap_or("yt-dlp failed").trim();
        return Err(line.trim_start_matches("ERROR:").trim().to_string());
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("bad yt-dlp output: {e}"))
}

pub fn spawn_dispatcher(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(400));
        let st = app.state::<AppState>();
        if st.jobs.maintenance.load(Ordering::SeqCst) {
            continue;
        }
        let next = {
            let mut s = st.store.lock();
            let Ok(idx) = s.index_mut() else { continue };
            let limit = idx.settings.concurrency.clamp(1, 8) as usize;
            if st.jobs.running() >= limit {
                continue;
            }
            let Some(j) = idx.jobs.iter_mut().filter(|j| j.status == "queued").min_by_key(|j| j.created) else { continue };
            if j.kind == "rekey" && st.jobs.running() > 0 {
                continue;
            }
            j.status = "running".into();
            j.error = None;
            j.progress = 0.0;
            let j = j.clone();
            let _ = s.save();
            j
        };
        emit(&app, &next);
        let ctl = Ctl::default();
        st.jobs.ctl.lock().insert(next.id.clone(), ctl.clone());
        if next.kind == "rekey" {
            st.jobs.maintenance.store(true, Ordering::SeqCst);
        }
        let app2 = app.clone();
        std::thread::spawn(move || run(app2, next, ctl));
    });
}

fn run(app: AppHandle, job: Job, ctl: Ctl) {
    let res = match job.kind.as_str() {
        "download" => run_download(&app, &job, &ctl),
        "clip" | "convert" | "audio" => run_tool(&app, &job, &ctl),
        "previews" => run_previews(&app, &job, &ctl),
        "rekey" => run_rekey(&app, &job, &ctl),
        "ytdlp-update" => run_ytdlp_update(&app, &job, &ctl),
        k => Err(format!("unknown job kind {k}")),
    };
    let st = app.state::<AppState>();
    st.jobs.ctl.lock().remove(&job.id);
    st.jobs.secrets.lock().remove(&job.id);
    if job.kind == "rekey" {
        st.jobs.maintenance.store(false, Ordering::SeqCst);
    }
    let cancelled = ctl.cancelled();
    update(&app, &job.id, true, |j| {
        j.finished = Some(now());
        j.speed.clear();
        j.eta.clear();
        match res {
            Ok(item) => {
                j.status = "done".into();
                j.progress = 100.0;
                j.item_id = item;
                j.note.clear();
            }
            Err(_) if cancelled => j.status = "cancelled".into(),
            Err(e) => {
                j.status = "error".into();
                j.error = Some(e);
            }
        }
    });
}

fn quality_format(q: &str) -> &'static str {
    match q {
        "2160" => "bv*[height<=2160]+ba/b[height<=2160]/bv*+ba/b",
        "1080" => "bv*[height<=1080]+ba/b[height<=1080]/bv*+ba/b",
        "720" => "bv*[height<=720]+ba/b[height<=720]/bv*+ba/b",
        "480" => "bv*[height<=480]+ba/b[height<=480]/bv*+ba/b",
        "audio" => "ba/b",
        _ => "bv*+ba/b",
    }
}

fn parse_upload_date(s: Option<&str>) -> Option<String> {
    let s = s?;
    (s.len() == 8).then(|| format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..]))
}

fn run_download(app: &AppHandle, job: &Job, ctl: &Ctl) -> Result<Option<String>, String> {
    let c = ctx(app)?;
    disk_guard(&c)?;
    let url = job.url.clone().ok_or("no url")?;
    update(app, &job.id, false, |j| j.note = "Reading metadata…".into());
    let info = ytdlp_json(&c.tools, &c.settings, &c.cookies, &c.dir, &url, false, Some(ctl))?;
    let title = info["title"].as_str().map(String::from).or(job.title.clone()).unwrap_or_else(|| url.clone());
    update(app, &job.id, true, |j| {
        j.title = Some(title.clone());
        j.note = "Downloading".into();
    });

    let fmt_id = job.payload["format_id"].as_str().map(String::from);
    let audio_only = c.settings.quality == "audio" || job.payload["audio_only"].as_bool().unwrap_or(false);
    let format = match &fmt_id {
        Some(f) if job.payload["has_audio"].as_bool() == Some(false) => format!("{f}+ba/{f}"),
        Some(f) => f.clone(),
        None => quality_format(if audio_only { "audio" } else { &c.settings.quality }).to_string(),
    };
    let no_video = info["vcodec"].as_str() == Some("none") && info["formats"].as_array().is_none_or(|f| f.iter().all(|x| x["vcodec"].as_str() == Some("none")));
    let audio_only = audio_only || no_video;
    let duration = info["duration"].as_f64();
    let (w, h) = (info["width"].as_u64().map(|x| x as u32), info["height"].as_u64().map(|x| x as u32));
    let est = info["filesize"].as_u64().or(info["filesize_approx"].as_u64());

    let thumb = info["thumbnail"].as_str().and_then(|t| {
        let mut hd = HashMap::new();
        hd.insert("Referer".to_string(), url.clone());
        let img = net::get_bytes(t, &hd, c.proxy.as_deref(), 8 << 20).ok()?;
        let jpg = tools::thumb_from_bytes(&c.tools, &img)?;
        write_blob(&c.key, &c.dir, &jpg).ok()
    });

    let cookie = cookie_file(&c);
    let modes = [("native", false), ("ffmpeg", false), ("native", true)];
    let mut last_err = String::new();
    let mut result = None;
    for (i, (downloader, transcode)) in modes.iter().enumerate() {
        if ctl.cancelled() {
            break;
        }
        if i > 0 {
            update(app, &job.id, false, |j| {
                j.note = if *transcode { "Retrying with transcode…".into() } else { "Retrying with ffmpeg downloader…".into() };
                j.progress = 0.0;
            });
        }
        let mut yt = ytdlp_base(&c, &url, &cookie)?;
        yt.args(["--no-playlist", "--newline", "--progress", "--progress-template", "download:PROG|%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s", "-f", &format, "-o", "-"]);
        if *downloader == "ffmpeg" {
            yt.args(["--downloader", "ffmpeg"]);
        }
        yt.arg("--").arg(&url);
        match stream_pipeline(app, &job.id, ctl, &c, yt, audio_only, *transcode, duration, w, h, est) {
            Ok(r) => {
                result = Some(r);
                break;
            }
            Err(e) if e == CANCELLED => return Err(e),
            Err(e) => last_err = e,
        }
    }
    let Some((file, size, sb)) = result else {
        if let Some(t) = &thumb {
            let _ = std::fs::remove_file(c.dir.join(&t.file));
        }
        return Err(if ctl.cancelled() { CANCELLED.into() } else { last_err });
    };

    let id = crypto::random_id();
    let tags: Vec<String> = info["tags"].as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).take(40).collect()).unwrap_or_default();
    let item = Item {
        id: id.clone(),
        name: title,
        kind: if audio_only { "audio" } else { "video" }.into(),
        mime: if audio_only { "audio/mp4" } else { "video/mp4" }.into(),
        size,
        file: file.clone(),
        thumb,
        sb,
        duration,
        width: w,
        height: h,
        added: now(),
        tags,
        description: info["description"].as_str().map(|s| s.chars().take(5000).collect()),
        uploader: info["uploader"].as_str().or(info["channel"].as_str()).map(String::from),
        source: info["extractor_key"].as_str().or(info["extractor"].as_str()).map(|s| s.split(':').next().unwrap_or(s).to_string()),
        source_url: info["webpage_url"].as_str().map(String::from).or(Some(url)),
        upload_date: parse_upload_date(info["upload_date"].as_str()),
        views: info["view_count"].as_u64(),
        ..Default::default()
    };
    if let Err(e) = add_item(app, &c.key, item.clone()) {
        for f in [Some(item.file.clone()), item.thumb.map(|t| t.file), item.sb.map(|s| s.blob.file)].into_iter().flatten() {
            let _ = std::fs::remove_file(c.dir.join(f));
        }
        return Err(e);
    }
    Ok(Some(id))
}

fn remux_args(audio_only: bool, transcode: bool) -> Vec<&'static str> {
    let mut a = vec!["-v", "error", "-i", "pipe:0"];
    if audio_only {
        a.extend(["-map", "0:a:0", "-vn"]);
    } else {
        a.extend(["-map", "0:v:0?", "-map", "0:a:0?"]);
    }
    if transcode {
        if !audio_only {
            a.extend(["-c:v", "libx264", "-preset", "veryfast", "-crf", "21", "-pix_fmt", "yuv420p"]);
        }
        a.extend(["-c:a", "aac", "-b:a", "192k"]);
    } else {
        a.extend(["-c", "copy"]);
    }
    a.extend(["-f", "mp4", "-movflags", "frag_keyframe+empty_moov+default_base_moof", "pipe:1"]);
    a
}

type StreamOut = (String, u64, Option<Storyboard>);

#[allow(clippy::too_many_arguments)]
fn stream_pipeline(
    app: &AppHandle,
    job_id: &str,
    ctl: &Ctl,
    c: &Ctx,
    mut yt: std::process::Command,
    audio_only: bool,
    transcode: bool,
    duration: Option<f64>,
    w: Option<u32>,
    h: Option<u32>,
    est: Option<u64>,
) -> Result<StreamOut, String> {
    let mut ytc = yt.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("couldn't start yt-dlp: {e}"))?;
    ctl.track(&ytc);
    let ff = c.tools.ffmpeg.as_ref().ok_or("ffmpeg not found")?;
    let mut remux = std::process::Command::new(ff);
    tools::no_window(&mut remux);
    let mut rx = remux
        .args(remux_args(audio_only, transcode))
        .stdin(Stdio::from(ytc.stdout.take().unwrap()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("couldn't start ffmpeg: {e}"))?;
    ctl.track(&rx);

    let saw_progress = Arc::new(AtomicBool::new(false));
    let yt_err = Arc::new(Mutex::new(String::new()));
    {
        let (app, id, sp, ye) = (app.clone(), job_id.to_string(), saw_progress.clone(), yt_err.clone());
        let stderr = ytc.stderr.take().unwrap();
        std::thread::spawn(move || {
            let mut last = Instant::now() - Duration::from_secs(1);
            for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line).trim().to_string();
                if let Some(rest) = line.strip_prefix("PROG|") {
                    let mut p = rest.split('|');
                    let pct: String = p.next().unwrap_or("").chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
                    let (speed, eta) = (p.next().unwrap_or("").trim().to_string(), p.next().unwrap_or("").trim().to_string());
                    if let Ok(v) = pct.parse::<f64>() {
                        sp.store(true, Ordering::SeqCst);
                        if last.elapsed() > Duration::from_millis(200) {
                            last = Instant::now();
                            update(&app, &id, false, |j| {
                                j.progress = v.min(99.5);
                                j.speed = speed;
                                j.eta = eta;
                                j.note = "Downloading → encrypting".into();
                            });
                        }
                    }
                } else if line.contains("ERROR") {
                    *ye.lock() = line.trim_start_matches("ERROR:").trim().to_string();
                }
            }
        });
    }
    let rx_err = Arc::new(Mutex::new(String::new()));
    {
        let re = rx_err.clone();
        let stderr = rx.stderr.take().unwrap();
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = BufReader::new(stderr).read_to_string(&mut s);
            *re.lock() = s;
        });
    }

    let plan = (!audio_only).then(|| duration.and_then(|d| tools::sb_plan(d, w, h))).flatten();
    let mut sb = plan.as_ref().and_then(|p| SbFeed::spawn(&c.tools, p));

    let (name, path) = {
        let n = format!("f_{}", hex::encode(crypto::random_bytes::<8>()));
        let p = c.dir.join(&n);
        (n, p)
    };
    let cleanup = |sb: Option<SbFeed>| {
        if let Some(s) = sb {
            let mut ch = s.child;
            let _ = ch.kill();
        }
        let _ = std::fs::remove_file(&path);
    };
    let mut writer = EncWriter::new(&c.key, BufWriter::with_capacity(1 << 20, File::create(&path).map_err(es)?))?;
    let mut out = rx.stdout.take().unwrap();
    let mut buf = vec![0u8; 256 * 1024];
    let mut last = Instant::now();
    loop {
        if ctl.cancelled() {
            tools::kill_tree(ytc.id());
            let _ = rx.kill();
            cleanup(sb);
            return Err(CANCELLED.into());
        }
        let n = match out.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                cleanup(sb);
                return Err(e.to_string());
            }
        };
        if let Err(e) = writer.write(&buf[..n]) {
            tools::kill_tree(ytc.id());
            cleanup(sb);
            return Err(e);
        }
        if let Some(s) = sb.as_mut() {
            s.feed(&buf[..n]);
        }
        if !saw_progress.load(Ordering::SeqCst) && last.elapsed() > Duration::from_millis(400) {
            last = Instant::now();
            let done = writer.written();
            update(app, job_id, false, |j| {
                j.progress = est.map(|e| (done as f64 * 100.0 / e as f64).min(99.0)).unwrap_or(0.0);
                j.speed = format!("{:.1} MB", done as f64 / 1e6);
                j.note = "Downloading → encrypting".into();
            });
        }
    }
    let yt_ok = ytc.wait().map(|s| s.success()).unwrap_or(false);
    let rx_ok = rx.wait().map(|s| s.success()).unwrap_or(false);
    let written = writer.written();
    if ctl.cancelled() {
        cleanup(sb);
        return Err(CANCELLED.into());
    }
    if !yt_ok || !rx_ok || written == 0 {
        cleanup(sb);
        let ye = yt_err.lock().clone();
        let re = rx_err.lock().lines().last().unwrap_or("").to_string();
        return Err(if !ye.is_empty() { ye } else if !re.is_empty() { format!("ffmpeg: {re}") } else { "download failed".into() });
    }
    let (bw, size) = writer.finish()?;
    bw.into_inner().map_err(es)?.sync_all().map_err(es)?;
    let sb = match (sb, plan) {
        (Some(feed), Some(p)) => feed.finish().and_then(|jpg| write_blob(&c.key, &c.dir, &jpg).ok()).map(|blob| Storyboard {
            blob,
            interval: p.interval,
            cols: p.cols,
            rows: p.rows,
            count: p.count,
            tile_w: p.tile_w,
            tile_h: p.tile_h,
        }),
        _ => None,
    };
    Ok((name, size, sb))
}

fn item_snapshot(app: &AppHandle, id: &str) -> Result<Item, String> {
    let st = app.state::<AppState>();
    let s = st.store.lock();
    s.index()?.item(id).cloned().ok_or_else(|| "item not found".into())
}

fn fmt_ts(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn ffmpeg_to_vault(app: &AppHandle, job_id: &str, ctl: &Ctl, c: &Ctx, args: Vec<String>, out_dur: Option<f64>, sb_plan: Option<tools::SbPlan>) -> Result<StreamOut, String> {
    let mut child = tools::cmd(&c.tools.ffmpeg, "ffmpeg")?
        .args(["-v", "error", "-nostats", "-progress", "pipe:2"])
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(es)?;
    ctl.track(&child);
    let err = Arc::new(Mutex::new(Vec::<String>::new()));
    {
        let (app, id, err) = (app.clone(), job_id.to_string(), err.clone());
        let stderr = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            let mut last = Instant::now();
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Some(us) = line.strip_prefix("out_time_us=") {
                    if let (Ok(us), Some(d)) = (us.trim().parse::<f64>(), out_dur) {
                        if last.elapsed() > Duration::from_millis(250) {
                            last = Instant::now();
                            update(&app, &id, false, |j| j.progress = (us / 1e6 / d * 100.0).clamp(0.0, 99.0));
                        }
                    }
                } else if !line.contains('=') {
                    let mut e = err.lock();
                    e.push(line);
                    if e.len() > 5 {
                        e.remove(0);
                    }
                }
            }
        });
    }
    let mut sb = sb_plan.as_ref().and_then(|p| SbFeed::spawn(&c.tools, p));
    let (name, path) = {
        let n = format!("f_{}", hex::encode(crypto::random_bytes::<8>()));
        (n.clone(), c.dir.join(n))
    };
    let mut w = EncWriter::new(&c.key, BufWriter::with_capacity(1 << 20, File::create(&path).map_err(es)?))?;
    let mut out = child.stdout.take().unwrap();
    let mut buf = vec![0u8; 256 * 1024];
    let fail = |path: &Path| {
        let _ = std::fs::remove_file(path);
    };
    loop {
        if ctl.cancelled() {
            let _ = child.kill();
            fail(&path);
            return Err(CANCELLED.into());
        }
        match out.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                w.write(&buf[..n])?;
                if let Some(s) = sb.as_mut() {
                    s.feed(&buf[..n]);
                }
            }
            Err(e) => {
                fail(&path);
                return Err(e.to_string());
            }
        }
    }
    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
    if !ok || w.written() == 0 {
        fail(&path);
        return Err(format!("ffmpeg failed: {}", err.lock().join(" ").trim()));
    }
    let (bw, size) = w.finish()?;
    bw.into_inner().map_err(es)?.sync_all().map_err(es)?;
    let sb = match (sb, sb_plan) {
        (Some(f), Some(p)) => f.finish().and_then(|j| write_blob(&c.key, &c.dir, &j).ok()).map(|blob| Storyboard {
            blob,
            interval: p.interval,
            cols: p.cols,
            rows: p.rows,
            count: p.count,
            tile_w: p.tile_w,
            tile_h: p.tile_h,
        }),
        _ => None,
    };
    Ok((name, size, sb))
}

fn run_tool(app: &AppHandle, job: &Job, ctl: &Ctl) -> Result<Option<String>, String> {
    let c = ctx(app)?;
    disk_guard(&c)?;
    let src = item_snapshot(app, job.payload["id"].as_str().ok_or("no item")?)?;
    let lb = Loopback::start(c.key.clone(), c.dir.join(&src.file), src.size, src.mime.clone())?;
    let stem = src.name.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or(src.name.clone());
    let frag = ["-f", "mp4", "-movflags", "frag_keyframe+empty_moov+default_base_moof", "pipe:1"].map(String::from);
    let s = |x: &str| x.to_string();

    let (result, name, kind, mime, dur, thumb_at) = match job.kind.as_str() {
        "clip" => {
            let a = job.payload["start"].as_f64().unwrap_or(0.0);
            let b = job.payload["end"].as_f64().unwrap_or(0.0);
            if b <= a {
                return Err("end must be after start".into());
            }
            let mut args = vec![s("-ss"), format!("{a:.3}"), s("-i"), lb.url.clone(), s("-t"), format!("{:.3}", b - a), s("-map"), s("0:v:0?"), s("-map"), s("0:a:0?"), s("-c"), s("copy")];
            args.extend(frag.clone());
            let plan = (src.kind == "video").then(|| tools::sb_plan(b - a, src.width, src.height)).flatten();
            let r = ffmpeg_to_vault(app, &job.id, ctl, &c, args, Some(b - a), plan);
            (r, format!("{stem} · clip {}–{}.mp4", fmt_ts(a), fmt_ts(b)), src.kind.clone(), src.mime.clone(), Some(b - a), Some(a))
        }
        "convert" => {
            let plan = src.duration.and_then(|d| tools::sb_plan(d, src.width, src.height));
            let mut copy = vec![s("-i"), lb.url.clone(), s("-map"), s("0:v:0?"), s("-map"), s("0:a:0?"), s("-c"), s("copy")];
            copy.extend(frag.clone());
            let mut r = ffmpeg_to_vault(app, &job.id, ctl, &c, copy, src.duration, plan);
            if r.as_ref().is_err_and(|e| e != CANCELLED) {
                update(app, &job.id, false, |j| j.note = "Remux failed, transcoding…".into());
                let mut enc = vec![s("-i"), lb.url.clone(), s("-map"), s("0:v:0?"), s("-map"), s("0:a:0?"), s("-c:v"), s("libx264"), s("-preset"), s("fast"), s("-crf"), s("20"), s("-pix_fmt"), s("yuv420p"), s("-c:a"), s("aac"), s("-b:a"), s("192k")];
                enc.extend(frag.clone());
                r = ffmpeg_to_vault(app, &job.id, ctl, &c, enc, src.duration, src.duration.and_then(|d| tools::sb_plan(d, src.width, src.height)));
            }
            (r, format!("{stem}.mp4"), "video".into(), "video/mp4".into(), src.duration, None)
        }
        "audio" => {
            let args = vec![s("-i"), lb.url.clone(), s("-vn"), s("-c:a"), s("libmp3lame"), s("-q:a"), s("2"), s("-f"), s("mp3"), s("pipe:1")];
            let r = ffmpeg_to_vault(app, &job.id, ctl, &c, args, src.duration, None);
            (r, format!("{stem}.mp3"), "audio".into(), "audio/mpeg".into(), src.duration, None)
        }
        k => return Err(format!("unknown tool {k}")),
    };
    let (file, size, sb) = result?;
    let thumb = match (thumb_at, src.kind.as_str()) {
        (Some(at), "video") => frame_at(&c.tools, &lb.url, at).and_then(|jpg| write_blob(&c.key, &c.dir, &jpg).ok()),
        _ => src.thumb.as_ref().and_then(|t| {
            let data = EncReader::open(&c.key, &c.dir.join(&t.file), t.len).and_then(|mut r| r.read_all()).ok()?;
            write_blob(&c.key, &c.dir, &data).ok()
        }),
    };
    drop(lb);
    let id = crypto::random_id();
    let item = Item {
        id: id.clone(),
        name,
        kind,
        mime,
        size,
        file,
        thumb,
        sb,
        duration: dur,
        width: src.width,
        height: src.height,
        added: now(),
        tags: src.tags.clone(),
        description: src.description.clone(),
        uploader: src.uploader.clone(),
        source: src.source.clone(),
        source_url: src.source_url.clone(),
        upload_date: src.upload_date.clone(),
        ..Default::default()
    };
    add_item(app, &c.key, item)?;
    Ok(Some(id))
}

fn frame_at(t: &Tools, input: &str, at: f64) -> Option<Vec<u8>> {
    let out = tools::cmd(&t.ffmpeg, "ffmpeg")
        .ok()?
        .args(["-v", "error", "-ss", &format!("{:.2}", at + 0.5), "-i", input, "-frames:v", "1", "-vf", "scale=640:-2", "-q:v", "4", "-f", "image2pipe", "-c:v", "mjpeg", "pipe:1"])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.status.success() && out.stdout.len() > 100).then_some(out.stdout)
}

fn run_previews(app: &AppHandle, job: &Job, ctl: &Ctl) -> Result<Option<String>, String> {
    let c = ctx(app)?;
    let todo: Vec<Item> = {
        let st = app.state::<AppState>();
        let s = st.store.lock();
        s.index()?.items.iter().filter(|i| i.kind == "video" && (i.thumb.is_none() || i.sb.is_none())).cloned().collect()
    };
    let n = todo.len().max(1);
    let mut fixed = 0;
    for (i, it) in todo.iter().enumerate() {
        if ctl.cancelled() {
            return Err(CANCELLED.into());
        }
        update(app, &job.id, false, |j| {
            j.progress = i as f64 * 100.0 / n as f64;
            j.note = format!("{} of {}: {}", i + 1, todo.len(), it.name);
        });
        let Ok(lb) = Loopback::start(c.key.clone(), c.dir.join(&it.file), it.size, it.mime.clone()) else { continue };
        let mut p = tools::Probe { duration: it.duration, width: it.width, height: it.height };
        if p.duration.is_none() || p.width.is_none() {
            p = tools::probe(&c.tools, &lb.url);
        }
        let thumb = if it.thumb.is_none() { tools::thumbnail(&c.tools, &lb.url, "video", p.duration).and_then(|j| write_blob(&c.key, &c.dir, &j).ok()) } else { None };
        let sb = if it.sb.is_none() {
            p.duration.and_then(|d| tools::sb_plan(d, p.width, p.height)).and_then(|plan| {
                let jpg = tools::storyboard(&c.tools, &lb.url, &plan)?;
                let blob = write_blob(&c.key, &c.dir, &jpg).ok()?;
                Some(Storyboard { blob, interval: plan.interval, cols: plan.cols, rows: plan.rows, count: plan.count, tile_w: plan.tile_w, tile_h: plan.tile_h })
            })
        } else {
            None
        };
        drop(lb);
        let st = app.state::<AppState>();
        let mut s = st.store.lock();
        if let Ok(idx) = s.index_mut() {
            if let Some(x) = idx.item_mut(&it.id) {
                if thumb.is_some() {
                    x.thumb = thumb;
                    fixed += 1;
                }
                if sb.is_some() {
                    x.sb = sb;
                }
                x.duration = x.duration.or(p.duration);
                x.width = x.width.or(p.width);
                x.height = x.height.or(p.height);
            }
            let _ = s.save();
        }
    }
    let _ = app.emit("library", ());
    update(app, &job.id, false, |j| j.note = format!("Updated {fixed} thumbnail(s) and previews"));
    Ok(None)
}

fn run_rekey(app: &AppHandle, job: &Job, ctl: &Ctl) -> Result<Option<String>, String> {
    let st = app.state::<AppState>();
    let code = st.jobs.secrets.lock().get(&job.id).cloned().ok_or("Re-key was interrupted; start it again")?;
    let (old_key, dir, index) = {
        let s = st.store.lock();
        s.verify_code(&code)?;
        (s.key()?, s.dir.clone(), s.index()?.clone())
    };
    let new_key = crypto::new_key();
    let mut new_index = index.clone();
    let mut created: Vec<String> = Vec::new();
    let total: u64 = index.items.iter().map(|i| i.size).sum::<u64>().max(1);
    let mut done = 0u64;
    let reenc = |blob_file: &str, len: u64, created: &mut Vec<String>, done: &mut u64| -> Result<String, String> {
        if ctl.cancelled() {
            return Err(CANCELLED.into());
        }
        let mut r = EncReader::open(&old_key, &dir.join(blob_file), len)?;
        let name = format!("f_{}", hex::encode(crypto::random_bytes::<8>()));
        let mut w = EncWriter::new(&new_key, BufWriter::with_capacity(1 << 20, File::create(dir.join(&name)).map_err(es)?))?;
        created.push(name.clone());
        let mut last = Instant::now();
        r.pump(|b| {
            *done += b.len() as u64;
            if last.elapsed() > Duration::from_millis(300) {
                last = Instant::now();
                update(app, &job.id, false, |j| j.progress = (*done as f64 * 100.0 / total as f64).min(99.0));
            }
            w.write(b)
        })?;
        let (bw, _) = w.finish()?;
        bw.into_inner().map_err(es)?.sync_all().map_err(es)?;
        Ok(name)
    };
    let res: Result<(), String> = (|| {
        for it in new_index.items.iter_mut() {
            it.file = reenc(&it.file, it.size, &mut created, &mut done)?;
            if let Some(t) = it.thumb.as_mut() {
                t.file = reenc(&t.file, t.len, &mut created, &mut 0)?;
            }
            if let Some(s) = it.sb.as_mut() {
                s.blob.file = reenc(&s.blob.file, s.blob.len, &mut created, &mut 0)?;
            }
        }
        Ok(())
    })();
    if let Err(e) = res {
        for f in &created {
            let _ = std::fs::remove_file(dir.join(f));
        }
        return Err(e);
    }
    let old_files = index.files();
    let rc = {
        let mut s = st.store.lock();
        if let Some(j) = new_index.job_mut(&job.id) {
            j.status = "done".into();
        }
        s.commit_rekey(&code, new_key, new_index)
    };
    let rc = match rc {
        Ok(rc) => rc,
        Err(e) => {
            for f in &created {
                let _ = std::fs::remove_file(dir.join(f));
            }
            return Err(e);
        }
    };
    for f in old_files {
        let _ = std::fs::remove_file(dir.join(f));
    }
    let _ = app.emit("recovery-key", rc);
    let _ = app.emit("library", ());
    Ok(None)
}

fn run_ytdlp_update(app: &AppHandle, job: &Job, ctl: &Ctl) -> Result<Option<String>, String> {
    let c = ctx(app)?;
    let pip_install = c.tools.ytdlp.as_ref().is_some_and(|p| p.to_string_lossy().to_lowercase().contains("python"));
    let mut cmd = if pip_install && c.tools.python.is_some() {
        let mut x = tools::cmd(&c.tools.python, "python")?;
        x.args(["-m", "pip", "install", "-U", "--disable-pip-version-check", "yt-dlp", "curl_cffi"]);
        x
    } else {
        let mut x = tools::cmd(&c.tools.ytdlp, "yt-dlp")?;
        x.arg("-U");
        x
    };
    update(app, &job.id, false, |j| j.note = "Updating…".into());
    let child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(es)?;
    ctl.track(&child);
    let out = child.wait_with_output().map_err(es)?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let tail = text.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("").to_string();
    if !out.status.success() {
        return Err(tail);
    }
    let v = tools::version(&c.tools.ytdlp, "--version").unwrap_or_default();
    update(app, &job.id, false, |j| j.note = format!("yt-dlp {v}. {tail}"));
    Ok(None)
}

pub fn enqueue(app: &AppHandle, urls: Vec<String>, format_id: Option<String>, has_audio: Option<bool>, title: Option<String>) -> Result<Value, String> {
    let urls: Vec<String> = urls.into_iter().map(|u| u.trim().to_string()).filter(|u| u.starts_with("http://") || u.starts_with("https://")).collect();
    if urls.is_empty() {
        return Err("No valid links".into());
    }
    let (t, settings, cookies, dir) = {
        let st = app.state::<AppState>();
        let s = st.store.lock();
        let idx = s.index()?;
        (tools::resolve(&idx.settings), idx.settings.clone(), idx.cookies.clone(), s.dir.clone())
    };
    let mut entries: Vec<(String, Option<String>)> = Vec::new();
    if urls.len() == 1 && format_id.is_none() {
        match ytdlp_json(&t, &settings, &cookies, &dir, &urls[0], true, None) {
            Ok(v) if v["_type"] == "playlist" => {
                for e in v["entries"].as_array().into_iter().flatten() {
                    if let Some(u) = e["url"].as_str().or(e["webpage_url"].as_str()) {
                        entries.push((u.to_string(), e["title"].as_str().map(String::from)));
                    }
                }
            }
            _ => {}
        }
    }
    if entries.is_empty() {
        entries = urls.into_iter().map(|u| (u, title.clone())).collect();
    }
    let st = app.state::<AppState>();
    let mut s = st.store.lock();
    let idx = s.index_mut()?;
    let (mut queued, mut skipped) = (Vec::new(), Vec::new());
    for (u, ti) in entries.into_iter().take(100) {
        if idx.jobs.iter().any(|j| j.kind == "download" && j.url.as_deref() == Some(&u) && (j.status == "queued" || j.status == "running")) {
            skipped.push(u);
            continue;
        }
        let audio_only = format_id.as_deref() == Some("ba/b");
        let j = new_job("download", Some(u), ti, json!({ "format_id": format_id, "has_audio": has_audio, "audio_only": audio_only }));
        queued.push(j.id.clone());
        idx.jobs.push(j);
    }
    let snapshot: Vec<Job> = idx.jobs.iter().filter(|j| queued.contains(&j.id)).cloned().collect();
    s.save()?;
    drop(s);
    for j in &snapshot {
        emit(app, j);
    }
    Ok(json!({ "queued": queued, "skipped": skipped }))
}

pub fn push_job(app: &AppHandle, j: Job) -> Result<Job, String> {
    let st = app.state::<AppState>();
    let mut s = st.store.lock();
    s.index_mut()?.jobs.push(j.clone());
    s.save()?;
    drop(s);
    emit(app, &j);
    Ok(j)
}

fn sub_entries(app: &AppHandle, url: &str) -> Result<Vec<(String, String, Option<String>)>, String> {
    let (t, settings, cookies, dir) = {
        let st = app.state::<AppState>();
        let s = st.store.lock();
        let idx = s.index()?;
        (tools::resolve(&idx.settings), idx.settings.clone(), idx.cookies.clone(), s.dir.clone())
    };
    let v = ytdlp_json(&t, &settings, &cookies, &dir, url, true, None)?;
    Ok(v["entries"]
        .as_array()
        .map(|a| {
            a.iter()
                .take(50)
                .filter_map(|e| {
                    let u = e["url"].as_str().or(e["webpage_url"].as_str())?.to_string();
                    Some((e["id"].as_str().unwrap_or(&u).to_string(), u, e["title"].as_str().map(String::from)))
                })
                .collect()
        })
        .unwrap_or_default())
}

pub fn baseline_sub(app: &AppHandle, sub_id: &str) -> Result<(), String> {
    let url = {
        let st = app.state::<AppState>();
        let s = st.store.lock();
        s.index()?.subs.iter().find(|x| x.id == sub_id).map(|x| x.url.clone()).ok_or("no such subscription")?
    };
    let entries = sub_entries(app, &url)?;
    let st = app.state::<AppState>();
    let mut s = st.store.lock();
    if let Some(sub) = s.index_mut()?.subs.iter_mut().find(|x| x.id == sub_id) {
        sub.seen = entries.into_iter().map(|e| e.0).collect();
        sub.last_checked = now();
    }
    s.save()
}

pub fn check_sub(app: &AppHandle, sub: &Sub) -> Result<usize, String> {
    let entries = sub_entries(app, &sub.url)?;
    let fresh: Vec<_> = entries.iter().filter(|e| !sub.seen.contains(&e.0)).cloned().collect();
    let urls: Vec<String> = fresh.iter().take(20).map(|e| e.1.clone()).collect();
    let n = urls.len();
    {
        let st = app.state::<AppState>();
        let mut s = st.store.lock();
        let idx = s.index_mut()?;
        for (_, u, t) in fresh.iter().take(20) {
            if !idx.jobs.iter().any(|j| j.url.as_deref() == Some(u) && (j.status == "queued" || j.status == "running")) {
                idx.jobs.push(new_job("download", Some(u.clone()), t.clone(), json!({})));
            }
        }
        if let Some(x) = idx.subs.iter_mut().find(|x| x.id == sub.id) {
            x.seen.extend(fresh.iter().map(|e| e.0.clone()));
            let len = x.seen.len();
            if len > 2000 {
                x.seen.drain(..len - 2000);
            }
            x.last_checked = now();
            x.last_found = n as u32;
        }
        s.save()?;
    }
    let _ = app.emit("subs", ());
    let _ = app.emit("jobs-changed", ());
    Ok(n)
}

pub fn spawn_sub_loop(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(60));
        let st = app.state::<AppState>();
        if st.jobs.maintenance.load(Ordering::SeqCst) {
            continue;
        }
        let due: Vec<Sub> = {
            let s = st.store.lock();
            let Ok(idx) = s.index() else { continue };
            let every = idx.settings.sub_interval_min.max(5) as u64 * 60;
            idx.subs.iter().filter(|x| x.enabled && now().saturating_sub(x.last_checked) >= every).cloned().collect()
        };
        for sub in due {
            if check_sub(&app, &sub).is_err() {
                let mut s = st.store.lock();
                if let Ok(idx) = s.index_mut() {
                    if let Some(x) = idx.subs.iter_mut().find(|x| x.id == sub.id) {
                        x.last_checked = now();
                    }
                    let _ = s.save();
                }
            }
        }
    });
}
