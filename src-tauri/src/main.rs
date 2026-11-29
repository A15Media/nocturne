#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod crypto;
mod dpapi;
mod guard;
mod jobs;
mod media;
mod model;
mod net;
mod search;
mod store;
mod tools;

use model::{now, Collection, HistEntry, Item, Job, Settings, Sub};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use store::{SessKind, Store, UnlockInfo};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewWindow};

pub struct AppState {
    pub store: Mutex<Store>,
    pub jobs: jobs::Jobs,
}

type Res<T> = Result<T, String>;
type St<'a> = State<'a, AppState>;

async fn blocking<T, F>(f: F) -> Res<T>
where
    F: FnOnce() -> Res<T> + Send + 'static,
    T: Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn maint(st: &AppState) -> Res<()> {
    if st.jobs.maintenance.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("The vault is being re-keyed; try again when it finishes".into());
    }
    Ok(())
}

#[derive(Serialize)]
struct AppInfo {
    setup: bool,
    unlocked: bool,
    kind: Option<SessKind>,
    via_recovery: bool,
}

#[tauri::command]
fn app_state(st: St) -> AppInfo {
    let s = st.store.lock();
    AppInfo {
        setup: s.is_setup(),
        unlocked: s.session.is_some(),
        kind: s.session.as_ref().map(|x| x.kind),
        via_recovery: s.session.as_ref().is_some_and(|x| x.via_recovery),
    }
}

#[tauri::command]
async fn try_unlock(app: AppHandle, code: String) -> Res<Option<UnlockInfo>> {
    blocking(move || {
        let st = app.state::<AppState>();
        if st.store.lock().session.is_some() {
            return Ok(None);
        }
        let mut s = st.store.lock();
        let r = s.unlock(&code)?;
        if r.is_some() {
            if let Ok(idx) = s.index_mut() {
                for j in idx.jobs.iter_mut().filter(|j| j.status == "running") {
                    j.status = "interrupted".into();
                }
            }
            let _ = s.save();
        }
        Ok(r)
    })
    .await
}

#[tauri::command]
async fn create_vault(app: AppHandle, code: String, bind: bool) -> Res<String> {
    blocking(move || app.state::<AppState>().store.lock().create(&code, bind)).await
}

#[tauri::command]
fn lock(app: AppHandle) {
    guard::lock_now(&app, "user");
}

#[tauri::command]
async fn destroy_vault(app: AppHandle, code: Option<String>) -> Res<()> {
    blocking(move || {
        let st = app.state::<AppState>();
        st.jobs.cancel_all();
        let mut s = st.store.lock();
        if s.sess()?.kind == SessKind::Main {
            s.verify_code(code.as_deref().unwrap_or(""))?;
        }
        s.destroy_current()
    })
    .await
}

#[tauri::command]
fn security_info(st: St) -> Res<Value> {
    let s = st.store.lock();
    let sess = s.sess()?;
    let (bound, keyfile) = s.primary_flags();
    let (m, t, p) = s.params();
    let main = sess.kind == SessKind::Main;
    let o = &sess.index.slots;
    Ok(json!({
        "kind": sess.kind,
        "via_recovery": sess.via_recovery,
        "bound": bound,
        "keyfile": if main { s.machine.keyfile.clone() } else { None },
        "has_keyfile": keyfile && main,
        "has_recovery": !main || o.recovery.is_some(),
        "has_decoy": main && o.decoy.is_some(),
        "has_duress": main && o.duress.is_some(),
        "can_bind": s.can_bind(),
        "argon": { "memory_mib": m / 1024, "passes": t, "lanes": p },
        "min_code": store::MIN_CODE,
    }))
}

macro_rules! sec_cmd {
    ($name:ident, ($($arg:ident : $ty:ty),*), $ret:ty, |$s:ident| $body:expr) => {
        #[tauri::command]
        async fn $name(app: AppHandle, $($arg: $ty),*) -> Res<$ret> {
            blocking(move || {
                let st = app.state::<AppState>();
                maint(&st)?;
                let mut $s = st.store.lock();
                $body
            })
            .await
        }
    };
}

sec_cmd!(sec_change_code, (old: String, new: String, bind: bool), (), |s| s.change_code(&old, &new, bind));
sec_cmd!(sec_reset_code, (new: String, bind: bool), (), |s| s.reset_code(&new, bind));
sec_cmd!(sec_protection, (code: String, bind: bool, keyfile: Option<String>), (), |s| s.set_protection(&code, bind, keyfile));
sec_cmd!(sec_new_recovery, (code: String), String, |s| s.new_recovery(&code));
sec_cmd!(sec_set_decoy, (code: String, decoy: String), (), |s| s.set_decoy(&code, &decoy));
sec_cmd!(sec_remove_decoy, (code: String), (), |s| s.remove_decoy(&code));
sec_cmd!(sec_set_duress, (code: String, duress: String), (), |s| s.set_duress(&code, &duress));
sec_cmd!(sec_remove_duress, (code: String), (), |s| s.remove_duress(&code));

#[tauri::command]
async fn sec_rekey(app: AppHandle, code: String) -> Res<Job> {
    let app2 = app.clone();
    let code2 = code.clone();
    blocking(move || app2.state::<AppState>().store.lock().verify_code(&code2)).await?;
    let st = app.state::<AppState>();
    let j = jobs::new_job("rekey", None, Some("Rotate master key".into()), json!({}));
    st.jobs.set_secret(&j.id, code);
    jobs::push_job(&app, j)
}

#[tauri::command]
fn list_items(st: St) -> Res<Vec<Item>> {
    let s = st.store.lock();
    let mut v = s.index()?.items.clone();
    v.sort_by(|a, b| b.added.cmp(&a.added));
    Ok(v)
}

#[tauri::command]
fn list_collections(st: St) -> Res<Vec<Collection>> {
    Ok(st.store.lock().index()?.collections.clone())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ItemPatch {
    name: Option<String>,
    favorite: Option<bool>,
    rating: Option<u8>,
    tags: Option<Vec<String>>,
}

#[tauri::command]
fn update_item(st: St, id: String, patch: ItemPatch) -> Res<Item> {
    let mut s = st.store.lock();
    let it = {
        let it = s.index_mut()?.item_mut(&id).ok_or("not found")?;
        if let Some(n) = patch.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            it.name = n.to_string();
        }
        if let Some(f) = patch.favorite {
            it.favorite = f;
        }
        if let Some(r) = patch.rating {
            it.rating = r.min(5);
        }
        if let Some(t) = patch.tags {
            it.tags = t.into_iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).take(60).collect();
        }
        it.clone()
    };
    s.save()?;
    Ok(it)
}

#[tauri::command]
fn delete_items(st: St, ids: Vec<String>) -> Res<()> {
    maint(&st)?;
    let mut s = st.store.lock();
    let idx = s.index_mut()?;
    let doomed: Vec<Item> = idx.items.iter().filter(|i| ids.contains(&i.id)).cloned().collect();
    idx.items.retain(|i| !ids.contains(&i.id));
    for c in idx.collections.iter_mut() {
        c.items.retain(|i| !ids.contains(i));
    }
    idx.history.retain(|h| !ids.contains(&h.id));
    s.save()?;
    for it in doomed {
        for f in [Some(it.file), it.thumb.map(|t| t.file), it.sb.map(|x| x.blob.file)].into_iter().flatten() {
            let _ = std::fs::remove_file(s.p(&f));
        }
    }
    Ok(())
}

#[tauri::command]
async fn export_item(app: AppHandle, id: String, dest: String) -> Res<()> {
    blocking(move || {
        let st = app.state::<AppState>();
        let (key, path, len) = {
            let s = st.store.lock();
            let it = s.index()?.item(&id).ok_or("not found")?.clone();
            (s.key()?, s.p(&it.file), it.size)
        };
        let mut r = crypto::EncReader::open(&key, &path, len)?;
        let mut out = std::io::BufWriter::new(std::fs::File::create(&dest).map_err(|e| e.to_string())?);
        r.pump(|b| std::io::Write::write_all(&mut out, b).map_err(|e| e.to_string()))?;
        std::io::Write::flush(&mut out).map_err(|e| e.to_string())
    })
    .await
}

fn collect_files(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                collect_files(&e.path(), out);
            }
        }
    } else if p.is_file() {
        out.push(p.to_path_buf());
    }
}

fn classify(path: &Path) -> (&'static str, &'static str) {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" | "mov" => ("video", "video/mp4"),
        "webm" => ("video", "video/webm"),
        "mkv" => ("video", "video/x-matroska"),
        "avi" => ("video", "video/x-msvideo"),
        "ts" | "m2ts" => ("video", "video/mp2t"),
        "wmv" => ("video", "video/x-ms-wmv"),
        "flv" => ("video", "video/x-flv"),
        "3gp" => ("video", "video/3gpp"),
        "jpg" | "jpeg" => ("image", "image/jpeg"),
        "png" => ("image", "image/png"),
        "gif" => ("image", "image/gif"),
        "webp" => ("image", "image/webp"),
        "bmp" => ("image", "image/bmp"),
        "avif" => ("image", "image/avif"),
        "mp3" => ("audio", "audio/mpeg"),
        "m4a" | "aac" => ("audio", "audio/mp4"),
        "wav" => ("audio", "audio/wav"),
        "flac" => ("audio", "audio/flac"),
        "ogg" | "opus" => ("audio", "audio/ogg"),
        _ => ("file", "application/octet-stream"),
    }
}

fn shred(path: &Path) {
    if let Ok(len) = std::fs::metadata(path).map(|m| m.len()) {
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(path) {
            let block = vec![0u8; 1 << 20];
            let mut left = len;
            while left > 0 {
                let n = left.min(block.len() as u64) as usize;
                if std::io::Write::write_all(&mut f, &block[..n]).is_err() {
                    break;
                }
                left -= n as u64;
            }
            let _ = f.sync_all();
        }
    }
    let _ = std::fs::remove_file(path);
}

fn ingest_file(app: &AppHandle, src: &Path, progress: impl FnMut(u64, u64)) -> Res<Item> {
    let st = app.state::<AppState>();
    let (key, dir, t) = {
        let s = st.store.lock();
        (s.key()?, s.dir.clone(), tools::resolve(&s.index()?.settings))
    };
    let (kind, mime) = classify(src);
    let input = src.to_string_lossy().to_string();
    let probe = if matches!(kind, "video" | "audio") { tools::probe(&t, &input) } else { tools::Probe::default() };
    let thumb = tools::thumbnail(&t, &input, kind, probe.duration).and_then(|j| jobs::write_blob(&key, &dir, &j).ok());
    let sb = (kind == "video")
        .then(|| probe.duration.and_then(|d| tools::sb_plan(d, probe.width, probe.height)))
        .flatten()
        .and_then(|plan| {
            let jpg = tools::storyboard(&t, &input, &plan)?;
            let blob = jobs::write_blob(&key, &dir, &jpg).ok()?;
            Some(model::Storyboard { blob, interval: plan.interval, cols: plan.cols, rows: plan.rows, count: plan.count, tile_w: plan.tile_w, tile_h: plan.tile_h })
        });
    let name = format!("f_{}", hex::encode(crypto::random_bytes::<8>()));
    let size = match crypto::encrypt_file(&key, src, &dir.join(&name), progress) {
        Ok(n) => n,
        Err(e) => {
            let _ = std::fs::remove_file(dir.join(&name));
            return Err(e);
        }
    };
    let item = Item {
        id: crypto::random_id(),
        name: src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        kind: kind.into(),
        mime: mime.into(),
        size,
        file: name,
        thumb,
        sb,
        duration: probe.duration,
        width: probe.width,
        height: probe.height,
        added: now(),
        source: Some("local".into()),
        ..Default::default()
    };
    let mut s = st.store.lock();
    if s.key().ok() != Some(key) {
        drop(s);
        for f in [Some(item.file.clone()), item.thumb.map(|t| t.file), item.sb.map(|x| x.blob.file)].into_iter().flatten() {
            let _ = std::fs::remove_file(dir.join(f));
        }
        return Err("vault was locked during import".into());
    }
    s.index_mut()?.items.push(item.clone());
    s.save()?;
    Ok(item)
}

#[tauri::command]
async fn import_files(app: AppHandle, paths: Vec<String>) -> Res<Value> {
    blocking(move || {
        let st = app.state::<AppState>();
        maint(&st)?;
        let delete = st.store.lock().index()?.settings.delete_originals;
        let mut files = Vec::new();
        for p in &paths {
            collect_files(Path::new(p), &mut files);
        }
        let count = files.len();
        let (mut items, mut errors) = (Vec::new(), Vec::new());
        for (i, f) in files.iter().enumerate() {
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let _ = app.emit("ingest", json!({ "i": i, "count": count, "name": name, "done": 0, "total": 1 }));
            let mut last = Instant::now();
            let r = ingest_file(&app, f, |done, total| {
                if last.elapsed() > Duration::from_millis(120) {
                    last = Instant::now();
                    let _ = app.emit("ingest", json!({ "i": i, "count": count, "name": name, "done": done, "total": total }));
                }
            });
            match r {
                Ok(it) => {
                    if delete {
                        shred(f);
                    }
                    items.push(it);
                }
                Err(e) => errors.push(format!("{name}: {e}")),
            }
        }
        Ok(json!({ "items": items, "errors": errors }))
    })
    .await
}

#[tauri::command]
fn save_position(st: St, id: String, position: f64) -> Res<()> {
    let mut s = st.store.lock();
    if let Some(it) = s.index_mut()?.item_mut(&id) {
        it.position = position.max(0.0);
    }
    s.save()
}

#[tauri::command]
fn mark_played(st: St, id: String) -> Res<Item> {
    let mut s = st.store.lock();
    let idx = s.index_mut()?;
    let it = {
        let it = idx.item_mut(&id).ok_or("not found")?;
        it.watch_count += 1;
        it.last_watched = Some(now());
        it.clone()
    };
    idx.history.retain(|h| h.id != id);
    idx.history.insert(0, HistEntry { id, at: now() });
    idx.history.truncate(200);
    s.save()?;
    Ok(it)
}

#[tauri::command]
async fn refetch_item(app: AppHandle, id: String) -> Res<Item> {
    blocking(move || {
        let st = app.state::<AppState>();
        let (url, t, settings, cookies, dir) = {
            let s = st.store.lock();
            let idx = s.index()?;
            let url = idx.item(&id).and_then(|i| i.source_url.clone()).filter(|u| u.starts_with("http")).ok_or("This item has no source link")?;
            (url, tools::resolve(&idx.settings), idx.settings.clone(), idx.cookies.clone(), s.dir.clone())
        };
        let v = jobs::ytdlp_json(&t, &settings, &cookies, &dir, &url, false, None)?;
        let mut s = st.store.lock();
        let it = {
            let it = s.index_mut()?.item_mut(&id).ok_or("not found")?;
            if let Some(x) = v["title"].as_str() {
                it.name = x.to_string();
            }
            it.description = v["description"].as_str().map(|s| s.chars().take(5000).collect()).or(it.description.take());
            it.uploader = v["uploader"].as_str().map(String::from).or(it.uploader.take());
            it.views = v["view_count"].as_u64().or(it.views);
            if let Some(tags) = v["tags"].as_array() {
                it.tags = tags.iter().filter_map(|t| t.as_str().map(String::from)).take(40).collect();
            }
            it.duration = it.duration.or(v["duration"].as_f64());
            it.clone()
        };
        s.save()?;
        Ok(it)
    })
    .await
}

#[tauri::command]
async fn save_screenshot(app: AppHandle, id: String, data: String, at: f64) -> Res<Item> {
    use base64::Engine;
    blocking(move || {
        let bytes = base64::engine::general_purpose::STANDARD.decode(data.split(',').next_back().unwrap_or("")).map_err(|e| e.to_string())?;
        if bytes.len() > 40 << 20 {
            return Err("screenshot too large".into());
        }
        let st = app.state::<AppState>();
        let (key, dir, src) = {
            let s = st.store.lock();
            (s.key()?, s.dir.clone(), s.index()?.item(&id).cloned().ok_or("not found")?)
        };
        let t = tools::resolve(&st.store.lock().index()?.settings);
        let file = jobs::write_blob(&key, &dir, &bytes)?;
        let thumb = tools::thumb_from_bytes(&t, &bytes).and_then(|j| jobs::write_blob(&key, &dir, &j).ok());
        let stem = src.name.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or(src.name.clone());
        let s_ = at.max(0.0) as u64;
        let item = Item {
            id: crypto::random_id(),
            name: format!("{stem} · {}:{:02}.png", s_ / 60, s_ % 60),
            kind: "image".into(),
            mime: "image/png".into(),
            size: file.len,
            file: file.file,
            thumb,
            added: now(),
            tags: src.tags.clone(),
            source: src.source.clone(),
            source_url: src.source_url.clone(),
            ..Default::default()
        };
        let mut s = st.store.lock();
        s.index_mut()?.items.push(item.clone());
        s.save()?;
        Ok(item)
    })
    .await
}

#[tauri::command]
fn create_collection(st: St, name: String) -> Res<Collection> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("empty name".into());
    }
    let mut s = st.store.lock();
    let c = Collection { id: hex::encode(crypto::random_bytes::<6>()), name, items: vec![], created: now() };
    s.index_mut()?.collections.push(c.clone());
    s.save()?;
    Ok(c)
}

#[tauri::command]
fn update_collection(st: St, id: String, name: Option<String>, add: Vec<String>, remove: Vec<String>) -> Res<Collection> {
    let mut s = st.store.lock();
    let c = {
        let c = s.index_mut()?.collections.iter_mut().find(|c| c.id == id).ok_or("no such collection")?;
        if let Some(n) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
            c.name = n;
        }
        for a in add {
            if !c.items.contains(&a) {
                c.items.push(a);
            }
        }
        c.items.retain(|i| !remove.contains(i));
        c.clone()
    };
    s.save()?;
    Ok(c)
}

#[tauri::command]
fn delete_collection(st: St, id: String) -> Res<()> {
    let mut s = st.store.lock();
    s.index_mut()?.collections.retain(|c| c.id != id);
    s.save()
}

fn web_ctx(st: &AppState) -> Res<(tools::Tools, Option<String>, Settings, Option<String>, PathBuf)> {
    let s = st.store.lock();
    let i = s.index()?;
    Ok((tools::resolve(&i.settings), net::proxy_of(&i.settings), i.settings.clone(), i.cookies.clone(), s.dir.clone()))
}

#[tauri::command]
async fn search_sources(app: AppHandle) -> Res<Vec<search::Source>> {
    blocking(move || {
        let (t, ..) = web_ctx(&app.state::<AppState>())?;
        Ok(search::sources(&t))
    })
    .await
}

#[tauri::command]
async fn run_search(app: AppHandle, key: String, q: String, limit: usize, order: String) -> Res<Vec<Value>> {
    blocking(move || {
        let (t, proxy, ..) = web_ctx(&app.state::<AppState>())?;
        let hits = search::search(&t, proxy.as_deref(), &key, q.trim(), limit, &order)?;
        Ok(hits
            .into_iter()
            .map(|h| {
                let mut v = serde_json::to_value(&h).unwrap();
                if let Some(th) = &h.thumbnail {
                    let mut hd = HashMap::new();
                    hd.insert("Referer".to_string(), h.referer.clone().unwrap_or_else(|| h.url.clone()));
                    v["thumbnail"] = json!(net::proxy_path(th, &hd));
                }
                v
            })
            .collect())
    })
    .await
}

#[tauri::command]
async fn link_info(app: AppHandle, url: String) -> Res<Value> {
    blocking(move || {
        let (t, _, settings, cookies, dir) = web_ctx(&app.state::<AppState>())?;
        let d = jobs::ytdlp_json(&t, &settings, &cookies, &dir, url.trim(), false, None)?;
        let base_headers: HashMap<String, String> = serde_json::from_value(d["http_headers"].clone()).unwrap_or_default();
        let mut formats: Vec<Value> = d["formats"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| {
                let u = f["url"].as_str()?;
                let hd: HashMap<String, String> = serde_json::from_value(f["http_headers"].clone()).unwrap_or(base_headers.clone());
                let v = f["vcodec"].as_str().unwrap_or("");
                let a = f["acodec"].as_str().unwrap_or("");
                let proto = f["protocol"].as_str().unwrap_or("");
                Some(json!({
                    "format_id": f["format_id"], "ext": f["ext"], "height": f["height"], "width": f["width"],
                    "tbr": f["tbr"], "vcodec": v, "acodec": a, "note": f["format_note"], "protocol": proto,
                    "filesize": f["filesize"].as_u64().or(f["filesize_approx"].as_u64()),
                    "has_video": v != "none" && !v.is_empty() || (v.is_empty() && f["height"].is_number()),
                    "has_audio": a != "none" && !a.is_empty() || (a.is_empty() && proto.contains("m3u8")),
                    "stream": net::proxy_path(u, &hd),
                    "hls": proto.contains("m3u8"),
                }))
            })
            .collect();
        formats.sort_by_key(|f| std::cmp::Reverse(f["height"].as_u64().unwrap_or(0)));
        let thumb = d["thumbnail"].as_str().map(|th| {
            let mut hd = HashMap::new();
            hd.insert("Referer".to_string(), url.clone());
            net::proxy_path(th, &hd)
        });
        Ok(json!({
            "id": d["id"], "title": d["title"], "description": d["description"], "duration": d["duration"],
            "thumbnail": thumb, "webpage_url": d["webpage_url"], "uploader": d["uploader"].as_str().or(d["channel"].as_str()),
            "source": d["extractor_key"], "tags": d["tags"], "categories": d["categories"], "views": d["view_count"],
            "upload_date": d["upload_date"], "formats": formats,
        }))
    })
    .await
}

#[tauri::command]
async fn enqueue(app: AppHandle, urls: Vec<String>, format_id: Option<String>, has_audio: Option<bool>, title: Option<String>) -> Res<Value> {
    maint(&app.state::<AppState>())?;
    blocking(move || jobs::enqueue(&app, urls, format_id, has_audio, title)).await
}

#[tauri::command]
fn list_jobs(st: St) -> Res<Vec<Job>> {
    let s = st.store.lock();
    let mut v = s.index()?.jobs.clone();
    v.sort_by(|a, b| b.created.cmp(&a.created));
    v.truncate(300);
    Ok(v)
}

#[tauri::command]
fn cancel_job(app: AppHandle, id: String) -> Res<()> {
    let st = app.state::<AppState>();
    st.jobs.cancel(&id);
    let mut s = st.store.lock();
    let snap = s.index_mut()?.job_mut(&id).filter(|j| j.status == "queued").map(|j| {
        j.status = "cancelled".into();
        j.clone()
    });
    s.save()?;
    drop(s);
    if let Some(j) = snap {
        let _ = app.emit("job", j);
    }
    Ok(())
}

#[tauri::command]
fn retry_job(app: AppHandle, id: String) -> Res<()> {
    let st = app.state::<AppState>();
    let mut s = st.store.lock();
    let j = {
        let j = s.index_mut()?.job_mut(&id).ok_or("no such job")?;
        if j.kind == "rekey" {
            return Err("Start a new re-key from Security".into());
        }
        if j.status == "running" {
            return Ok(());
        }
        j.status = "queued".into();
        j.error = None;
        j.progress = 0.0;
        j.note.clear();
        j.created = now();
        j.clone()
    };
    s.save()?;
    drop(s);
    let _ = app.emit("job", j);
    Ok(())
}

#[tauri::command]
fn remove_job(st: St, id: String) -> Res<()> {
    st.jobs.cancel(&id);
    let mut s = st.store.lock();
    s.index_mut()?.jobs.retain(|j| j.id != id);
    s.save()
}

#[tauri::command]
fn clear_finished(st: St) -> Res<usize> {
    let mut s = st.store.lock();
    let idx = s.index_mut()?;
    let before = idx.jobs.len();
    idx.jobs.retain(|j| j.status == "queued" || j.status == "running");
    let n = before - idx.jobs.len();
    s.save()?;
    Ok(n)
}

#[tauri::command]
fn tool_job(app: AppHandle, kind: String, id: String, start: Option<f64>, end: Option<f64>) -> Res<Job> {
    maint(&app.state::<AppState>())?;
    if !["clip", "convert", "audio"].contains(&kind.as_str()) {
        return Err("unknown tool".into());
    }
    let title = {
        let st = app.state::<AppState>();
        let s = st.store.lock();
        s.index()?.item(&id).map(|i| format!("{kind} · {}", i.name)).ok_or("not found")?
    };
    jobs::push_job(&app, jobs::new_job(&kind, None, Some(title), json!({ "id": id, "start": start, "end": end })))
}

#[tauri::command]
fn regen_previews(app: AppHandle) -> Res<Job> {
    jobs::push_job(&app, jobs::new_job("previews", None, Some("Generate thumbnails & hover previews".into()), json!({})))
}

#[tauri::command]
fn update_ytdlp(app: AppHandle) -> Res<Job> {
    jobs::push_job(&app, jobs::new_job("ytdlp-update", None, Some("Update yt-dlp".into()), json!({})))
}

#[tauri::command]
fn list_subs(st: St) -> Res<Vec<Sub>> {
    Ok(st.store.lock().index()?.subs.iter().map(|s| Sub { seen: vec![], ..s.clone() }).collect())
}

#[tauri::command]
async fn add_sub(app: AppHandle, url: String, name: Option<String>) -> Res<Sub> {
    let url = url.trim().to_string();
    if !url.starts_with("http") {
        return Err("Paste a channel or playlist link".into());
    }
    let sub = Sub {
        id: hex::encode(crypto::random_bytes::<6>()),
        name: name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| url.clone()),
        url,
        enabled: true,
        added: now(),
        ..Default::default()
    };
    {
        let st = app.state::<AppState>();
        let mut s = st.store.lock();
        s.index_mut()?.subs.push(sub.clone());
        s.save()?;
    }
    let (app2, id) = (app.clone(), sub.id.clone());
    blocking(move || jobs::baseline_sub(&app2, &id)).await.ok();
    Ok(sub)
}

#[tauri::command]
fn update_sub(st: St, id: String, enabled: Option<bool>, name: Option<String>) -> Res<()> {
    let mut s = st.store.lock();
    if let Some(x) = s.index_mut()?.subs.iter_mut().find(|x| x.id == id) {
        if let Some(e) = enabled {
            x.enabled = e;
        }
        if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
            x.name = n;
        }
    }
    s.save()
}

#[tauri::command]
fn delete_sub(st: St, id: String) -> Res<()> {
    let mut s = st.store.lock();
    s.index_mut()?.subs.retain(|x| x.id != id);
    s.save()
}

#[tauri::command]
async fn check_sub_now(app: AppHandle, id: String) -> Res<usize> {
    blocking(move || {
        let sub = {
            let st = app.state::<AppState>();
            let s = st.store.lock();
            s.index()?.subs.iter().find(|x| x.id == id).cloned().ok_or("no such subscription")?
        };
        jobs::check_sub(&app, &sub)
    })
    .await
}

#[tauri::command]
fn get_settings(st: St) -> Res<Value> {
    let s = st.store.lock();
    let i = s.index()?;
    Ok(json!({ "settings": i.settings, "cookies": i.cookies.as_ref().map(|c| c.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).count()) }))
}

#[tauri::command]
fn set_settings(app: AppHandle, settings: Settings) -> Res<()> {
    let st = app.state::<AppState>();
    let block = settings.block_capture;
    let mut s = st.store.lock();
    s.index_mut()?.settings = settings;
    s.save()?;
    drop(s);
    if let Some(w) = app.get_webview_window("main") {
        guard::set_capture_block(&w, block);
    }
    Ok(())
}

#[tauri::command]
fn set_cookies(st: St, text: Option<String>) -> Res<()> {
    let mut s = st.store.lock();
    s.index_mut()?.cookies = text.filter(|t| !t.trim().is_empty());
    s.save()
}

#[tauri::command]
async fn network_test(app: AppHandle) -> Res<Value> {
    blocking(move || {
        let (_, proxy, ..) = web_ctx(&app.state::<AppState>())?;
        Ok(net::network_test(proxy.as_deref()))
    })
    .await
}

#[tauri::command]
async fn tools_info(app: AppHandle) -> Res<Value> {
    blocking(move || {
        let (t, ..) = web_ctx(&app.state::<AppState>())?;
        Ok(json!({
            "paths": t,
            "app": env!("CARGO_PKG_VERSION"),
            "ytdlp": tools::version(&t.ytdlp, "--version"),
            "ffmpeg": tools::version(&t.ffmpeg, "-version").map(|v| v.split_whitespace().take(3).collect::<Vec<_>>().join(" ")),
            "impersonation": tools::can_impersonate(&t),
        }))
    })
    .await
}

#[tauri::command]
fn stats(st: St) -> Res<Value> {
    let s = st.store.lock();
    let i = s.index()?;
    let mut by: HashMap<String, (u64, u64, f64)> = HashMap::new();
    for it in &i.items {
        let e = by.entry(it.source.clone().unwrap_or_else(|| "unknown".into())).or_default();
        e.0 += 1;
        e.1 += it.size;
        e.2 += it.duration.unwrap_or(0.0);
    }
    let mut sources: Vec<Value> = by.into_iter().map(|(k, (c, b, d))| json!({ "source": k, "count": c, "bytes": b, "duration": d })).collect();
    sources.sort_by_key(|v| std::cmp::Reverse(v["count"].as_u64().unwrap_or(0)));
    let mut top: Vec<&Item> = i.items.iter().filter(|x| x.watch_count > 0).collect();
    top.sort_by_key(|x| std::cmp::Reverse(x.watch_count));
    let disk = tools::disk_free(&s.dir);
    let kinds: Vec<Value> = ["video", "image", "audio", "file"]
        .iter()
        .map(|k| json!({ "kind": k, "count": i.items.iter().filter(|x| x.kind == *k).count() }))
        .collect();
    Ok(json!({
        "count": i.items.len(),
        "bytes": i.items.iter().map(|x| x.size).sum::<u64>(),
        "duration": i.items.iter().filter_map(|x| x.duration).sum::<f64>(),
        "kinds": kinds,
        "sources": sources,
        "plays": i.items.iter().map(|x| x.watch_count as u64).sum::<u64>(),
        "top": top.iter().take(8).map(|x| json!({ "id": x.id, "name": x.name, "plays": x.watch_count })).collect::<Vec<_>>(),
        "history": i.history.iter().take(30).filter_map(|h| i.item(&h.id).map(|x| json!({ "id": x.id, "name": x.name, "at": h.at }))).collect::<Vec<_>>(),
        "disk": disk.map(|(f, t)| json!({ "free": f, "total": t })),
    }))
}

fn ease(t: f64) -> f64 {
    if t >= 1.0 { 1.0 } else { 1.0 - 2f64.powf(-10.0 * t) }
}

fn morph(win: &WebviewWindow, tw: f64, th: f64, ms: u64) -> tauri::Result<()> {
    let sf = win.scale_factor()?;
    let size = win.inner_size()?.to_logical::<f64>(sf);
    let pos = win.outer_position()?.to_logical::<f64>(sf);
    let (cx0, cy0) = (pos.x + size.width / 2.0, pos.y + size.height / 2.0);
    let (mut cx1, mut cy1) = (cx0, cy0);
    if let Some(m) = win.current_monitor()? {
        let mp = m.position().to_logical::<f64>(sf);
        let ms_ = m.size().to_logical::<f64>(sf);
        cx1 = cx1.clamp(mp.x + tw / 2.0 + 8.0, (mp.x + ms_.width - tw / 2.0 - 8.0).max(mp.x + tw / 2.0 + 8.0));
        cy1 = cy1.clamp(mp.y + th / 2.0 + 8.0, (mp.y + ms_.height - th / 2.0 - 48.0).max(mp.y + th / 2.0 + 8.0));
    }
    let start = Instant::now();
    loop {
        let t = (start.elapsed().as_secs_f64() * 1000.0 / ms as f64).min(1.0);
        let k = ease(t);
        let w = size.width + (tw - size.width) * k;
        let h = size.height + (th - size.height) * k;
        win.set_size(LogicalSize::new(w, h))?;
        win.set_position(LogicalPosition::new(cx0 + (cx1 - cx0) * k - w / 2.0, cy0 + (cy1 - cy0) * k - h / 2.0))?;
        if t >= 1.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(7));
    }
    Ok(())
}

#[tauri::command]
async fn set_mode(app: AppHandle, window: WebviewWindow, vault: bool) -> Res<()> {
    blocking(move || {
        let e = |e: tauri::Error| e.to_string();
        if vault {
            let block = app.state::<AppState>().store.lock().index().map(|i| i.settings.block_capture).unwrap_or(true);
            guard::set_capture_block(&window, block);
            window.set_decorations(false).map_err(e)?;
            window.set_resizable(true).map_err(e)?;
            window.set_maximizable(true).map_err(e)?;
            let sf = window.scale_factor().unwrap_or(1.0);
            let (w, h) = match window.current_monitor().ok().flatten() {
                Some(m) => {
                    let s = m.size().to_logical::<f64>(sf);
                    (1320f64.min(s.width * 0.9), 840f64.min(s.height * 0.86))
                }
                None => (1320.0, 840.0),
            };
            morph(&window, w, h, 560).map_err(e)?;
            window.set_min_size(Some(LogicalSize::new(900.0, 600.0))).map_err(e)?;
        } else {
            guard::set_capture_block(&window, false);
            if window.is_maximized().unwrap_or(false) {
                window.unmaximize().map_err(e)?;
            }
            window.set_min_size(None::<LogicalSize<f64>>).map_err(e)?;
            if !window.is_minimized().unwrap_or(false) {
                morph(&window, 340.0, 540.0, 380).map_err(e)?;
            }
            window.set_decorations(true).map_err(e)?;
            window.set_resizable(false).map_err(e)?;
            window.set_maximizable(false).map_err(e)?;
            window.set_size(LogicalSize::new(340.0, 540.0)).map_err(e)?;
        }
        Ok(())
    })
    .await
}

fn main() {
    use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
    let panic_key = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Space);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, sc, ev| {
                    if *sc == panic_key && ev.state() == ShortcutState::Pressed {
                        guard::lock_now(app, "panic");
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.minimize();
                        }
                    }
                })
                .build(),
        )
        .setup(move |app| {
            #[allow(unused_mut)]
            let mut dir = app.path().app_data_dir()?.join("Cache").join("Cache_Data");
            #[cfg(debug_assertions)]
            if let Ok(d) = std::env::var("CALC_DATA_DIR") {
                dir = PathBuf::from(d);
            }
            app.manage(AppState { store: Mutex::new(Store::new(dir)), jobs: jobs::Jobs::default() });
            let _ = app.global_shortcut().register(panic_key);
            jobs::spawn_dispatcher(app.handle().clone());
            jobs::spawn_sub_loop(app.handle().clone());
            guard::spawn_watch(app.handle().clone());
            Ok(())
        })
        .on_window_event(guard::on_window_event)
        .register_asynchronous_uri_scheme_protocol("res", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || responder.respond(media::handle(&app, req)));
        })
        .register_asynchronous_uri_scheme_protocol("net", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let ctx = {
                    let st = app.state::<AppState>();
                    let s = st.store.lock();
                    s.index().map(|i| (net::proxy_of(&i.settings), tools::resolve(&i.settings)))
                };
                responder.respond(match ctx {
                    Ok((p, t)) => net::handle(p, &t, req),
                    Err(_) => tauri::http::Response::builder().status(403).body(Vec::new()).unwrap(),
                })
            });
        })
        .invoke_handler(tauri::generate_handler![
            app_state, try_unlock, create_vault, lock, destroy_vault, set_mode,
            security_info, sec_change_code, sec_reset_code, sec_protection, sec_new_recovery,
            sec_set_decoy, sec_remove_decoy, sec_set_duress, sec_remove_duress, sec_rekey,
            list_items, list_collections, update_item, delete_items, export_item, import_files,
            save_position, mark_played, refetch_item, save_screenshot,
            create_collection, update_collection, delete_collection,
            search_sources, run_search, link_info, enqueue, list_jobs, cancel_job, retry_job,
            remove_job, clear_finished, tool_job, regen_previews, update_ytdlp,
            list_subs, add_sub, update_sub, delete_sub, check_sub_now,
            get_settings, set_settings, set_cookies, network_test, tools_info, stats
        ])
        .run(tauri::generate_context!())
        .expect("error while running application");
}
