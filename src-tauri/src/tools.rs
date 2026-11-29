use crate::model::Settings;
use serde::Serialize;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;

#[derive(Clone, Default, Serialize)]
pub struct Tools {
    pub ytdlp: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub python: Option<PathBuf>,
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join(format!("{name}.exe"));
        if p.is_file() && !p.to_string_lossy().contains("WindowsApps") {
            return Some(p);
        }
    }
    None
}

static AUTO: OnceLock<Tools> = OnceLock::new();

fn auto() -> &'static Tools {
    AUTO.get_or_init(|| Tools {
        ytdlp: which("yt-dlp"),
        ffmpeg: which("ffmpeg"),
        ffprobe: which("ffprobe"),
        python: which("python").or_else(|| which("python3")),
    })
}

pub fn resolve(s: &Settings) -> Tools {
    let pick = |o: &str, a: &Option<PathBuf>| {
        let o = o.trim();
        if !o.is_empty() && Path::new(o).is_file() { Some(PathBuf::from(o)) } else { a.clone() }
    };
    let a = auto();
    Tools {
        ytdlp: pick(&s.tool_ytdlp, &a.ytdlp),
        ffmpeg: pick(&s.tool_ffmpeg, &a.ffmpeg),
        ffprobe: pick(&s.tool_ffprobe, &a.ffprobe),
        python: pick(&s.tool_python, &a.python),
    }
}

pub fn no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

pub fn cmd(p: &Option<PathBuf>, what: &str) -> Result<Command, String> {
    let p = p.as_ref().ok_or_else(|| format!("{what} not found. Install it or set its path in Settings → Tools"))?;
    let mut c = Command::new(p);
    no_window(&mut c).stdin(Stdio::null());
    Ok(c)
}

pub fn kill_tree(pid: u32) {
    let _ = no_window(&mut Command::new("taskkill"))
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[derive(Default, Clone, Copy)]
pub struct Probe {
    pub duration: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

pub fn probe(t: &Tools, input: &str) -> Probe {
    let Ok(mut c) = cmd(&t.ffprobe, "ffprobe") else { return Probe::default() };
    let Ok(out) = c
        .args(["-v", "error", "-show_entries", "format=duration:stream=width,height,codec_type", "-of", "json", input])
        .output()
    else {
        return Probe::default();
    };
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let vs = v["streams"].as_array().and_then(|a| a.iter().find(|s| s["codec_type"] == "video").cloned());
    Probe {
        duration: v["format"]["duration"].as_str().and_then(|d| d.parse().ok()).filter(|d: &f64| *d > 0.0),
        width: vs.as_ref().and_then(|s| s["width"].as_u64()).map(|x| x as u32),
        height: vs.as_ref().and_then(|s| s["height"].as_u64()).map(|x| x as u32),
    }
}

fn ff_frame(t: &Tools, input: &str, seek: Option<f64>, vf: &str) -> Option<Vec<u8>> {
    let mut c = cmd(&t.ffmpeg, "ffmpeg").ok()?;
    c.args(["-v", "error", "-nostdin"]);
    if let Some(s) = seek {
        c.args(["-ss", &format!("{s:.2}")]);
    }
    let out = c
        .args(["-i", input, "-an", "-frames:v", "1", "-vf", vf, "-q:v", "4", "-f", "image2pipe", "-c:v", "mjpeg", "pipe:1"])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.status.success() && out.stdout.len() > 100).then_some(out.stdout)
}

pub fn thumbnail(t: &Tools, input: &str, kind: &str, duration: Option<f64>) -> Option<Vec<u8>> {
    match kind {
        "video" => {
            let at = duration.map(|d| (d * 0.15).clamp(0.0, 30.0)).unwrap_or(3.0);
            ff_frame(t, input, Some(at), "thumbnail=30,scale=640:-2").or_else(|| ff_frame(t, input, None, "scale=640:-2"))
        }
        "image" | "audio" => ff_frame(t, input, None, "scale='min(640,iw)':-2"),
        _ => None,
    }
}

pub fn thumb_from_bytes(t: &Tools, img: &[u8]) -> Option<Vec<u8>> {
    let mut child = cmd(&t.ffmpeg, "ffmpeg")
        .ok()?
        .args(["-v", "error", "-i", "pipe:0", "-frames:v", "1", "-vf", "scale='min(640,iw)':-2", "-q:v", "4", "-f", "image2pipe", "-c:v", "mjpeg", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let data = img.to_vec();
    let w = std::thread::spawn(move || {
        let _ = stdin.write_all(&data);
    });
    let mut out = Vec::new();
    child.stdout.take()?.read_to_end(&mut out).ok()?;
    let _ = w.join();
    let ok = child.wait().ok()?.success();
    (ok && out.len() > 100).then_some(out)
}

pub struct SbPlan {
    pub fast: bool,
    pub interval: f64,
    pub cols: u32,
    pub rows: u32,
    pub count: u32,
    pub tile_w: u32,
    pub tile_h: u32,
}

pub fn sb_plan(duration: f64, w: Option<u32>, h: Option<u32>) -> Option<SbPlan> {
    if duration < 2.0 {
        return None;
    }
    let (w, h) = (w.unwrap_or(16).max(1) as f64, h.unwrap_or(9).max(1) as f64);
    let tile_w = 160u32;
    let tile_h = (((tile_w as f64 * h / w) / 2.0).round() as u32 * 2).max(2);
    let count = (duration / 5.0).clamp(16.0, 100.0) as u32;
    let cols = 10;
    Some(SbPlan { fast: duration >= 300.0, interval: duration / count as f64, cols, rows: count.div_ceil(cols), count, tile_w, tile_h })
}

fn sb_args(plan: &SbPlan) -> Vec<String> {
    vec![
        "-an".into(),
        "-vf".into(),
        format!("fps=1/{:.4},scale={}:{},tile={}x{}", plan.interval, plan.tile_w, plan.tile_h, plan.cols, plan.rows),
        "-frames:v".into(),
        "1".into(),
        "-q:v".into(),
        "5".into(),
        "-f".into(),
        "image2pipe".into(),
        "-c:v".into(),
        "mjpeg".into(),
        "pipe:1".into(),
    ]
}

pub fn storyboard(t: &Tools, input: &str, plan: &SbPlan) -> Option<Vec<u8>> {
    let out = cmd(&t.ffmpeg, "ffmpeg")
        .ok()?
        .args(["-v", "error"])
        .args(if plan.fast { &["-skip_frame", "nokey"][..] } else { &[][..] })
        .args(["-i", input])
        .args(sb_args(plan))
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.status.success() && out.stdout.len() > 100).then_some(out.stdout)
}

pub struct SbFeed {
    pub child: Child,
    pub stdin: Option<std::process::ChildStdin>,
    reader: Option<std::thread::JoinHandle<Vec<u8>>>,
}

impl SbFeed {
    pub fn spawn(t: &Tools, plan: &SbPlan) -> Option<Self> {
        let mut child = cmd(&t.ffmpeg, "ffmpeg")
            .ok()?
            .args(["-v", "error"])
            .args(if plan.fast { &["-skip_frame", "nokey"][..] } else { &[][..] })
            .args(["-i", "pipe:0"])
            .args(sb_args(plan))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take();
        let mut stdout = child.stdout.take()?;
        let reader = std::thread::spawn(move || {
            let mut v = Vec::new();
            let _ = stdout.read_to_end(&mut v);
            v
        });
        Some(Self { child, stdin, reader: Some(reader) })
    }

    pub fn feed(&mut self, data: &[u8]) {
        if let Some(s) = self.stdin.as_mut() {
            if s.write_all(data).is_err() {
                self.stdin = None;
            }
        }
    }

    pub fn finish(mut self) -> Option<Vec<u8>> {
        self.stdin = None;
        let out = self.reader.take()?.join().ok()?;
        let _ = self.child.wait();
        (out.len() > 100).then_some(out)
    }
}

pub fn disk_free(path: &Path) -> Option<(u64, u64)> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let (mut free, mut total, mut tfree) = (0u64, 0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut tfree) } != 0 {
            return Some((free, total));
        }
    }
    let _ = path;
    None
}

pub fn version(t: &Option<PathBuf>, arg: &str) -> Option<String> {
    let out = cmd(t, "").ok()?.arg(arg).stderr(Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().next().map(|s| s.trim().to_string())
}

static IMPERSONATE: OnceLock<bool> = OnceLock::new();

pub fn can_impersonate(t: &Tools) -> bool {
    *IMPERSONATE.get_or_init(|| {
        let Ok(mut c) = cmd(&t.ytdlp, "yt-dlp") else { return false };
        let Ok(out) = c.args(["--no-update", "--list-impersonate-targets"]).output() else { return false };
        let s = String::from_utf8_lossy(&out.stdout);
        s.lines().any(|l| l.to_lowercase().starts_with("chrome") && !l.contains("unavailable"))
    })
}

pub const IMPERSONATE_HOSTS: &[&str] = &[
    "pornhub.com", "xvideos.com", "redtube.com", "youporn.com", "xhamster.com", "xnxx.com", "eporner.com", "redgifs.com", "spankbang.com",
];
