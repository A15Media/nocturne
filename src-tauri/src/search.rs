use crate::net;
use crate::tools::{self, Tools};
use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

#[derive(Serialize, Clone, Default)]
pub struct Hit {
    pub id: Option<String>,
    pub title: String,
    pub url: String,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
    pub uploader: Option<String>,
    pub views: Option<u64>,
    pub referer: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct Source {
    pub key: String,
    pub name: String,
    pub adult: bool,
    pub orders: Vec<String>,
}

const ADULT: &[(&str, &str, &[&str])] = &[
    ("phsearch", "PornHub", &["relevance", "recent", "views", "rating"]),
    ("rgsearch", "RedGifs", &["trending", "latest", "top"]),
    ("xvsearch", "XVideos", &["relevance", "recent", "views", "rating"]),
    ("xhsearch", "XHamster", &["relevance", "recent", "views", "rating"]),
    ("xnsearch", "XNXX", &["relevance"]),
    ("epsearch", "Eporner", &["relevance", "recent", "views", "rating"]),
    ("ypsearch", "YouPorn", &["relevance"]),
];

static GENERAL: OnceLock<Vec<(String, String)>> = OnceLock::new();

fn general(t: &Tools) -> &'static Vec<(String, String)> {
    GENERAL.get_or_init(|| {
        const PY: &str = "import json\nfrom yt_dlp.extractor import gen_extractor_classes as g\nprint(json.dumps({ie.SEARCH_KEY:(ie.IE_NAME or ie.SEARCH_KEY).split(':')[0] for ie in g() if getattr(ie,'SEARCH_KEY',None)}))";
        let discovered = tools::cmd(&t.python, "python")
            .ok()
            .and_then(|mut c| c.args(["-I", "-c", PY]).output().ok())
            .and_then(|o| serde_json::from_slice::<std::collections::BTreeMap<String, String>>(&o.stdout).ok())
            .filter(|m| !m.is_empty());
        let mut v: Vec<(String, String)> = match discovered {
            Some(m) => m.into_iter().collect(),
            None => [("ytsearch", "youtube"), ("ytsearchdate", "youtube (newest)"), ("scsearch", "soundcloud"), ("nicosearch", "niconico"), ("bilisearch", "bilibili")]
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        };
        v.sort_by_key(|(k, n)| (k != "ytsearch", n.to_lowercase()));
        v
    })
}

pub fn sources(t: &Tools) -> Vec<Source> {
    let mut out: Vec<Source> = general(t)
        .iter()
        .map(|(k, n)| Source { key: k.clone(), name: n.clone(), adult: false, orders: vec![] })
        .collect();
    out.extend(ADULT.iter().map(|(k, n, o)| Source {
        key: k.to_string(),
        name: n.to_string(),
        adult: true,
        orders: o.iter().map(|s| s.to_string()).collect(),
    }));
    out
}

pub fn search(t: &Tools, proxy: Option<&str>, key: &str, q: &str, limit: usize, order: &str) -> Result<Vec<Hit>, String> {
    let limit = limit.clamp(1, 40);
    let r = match key {
        "phsearch" => pornhub(t, q, limit, order, proxy),
        "rgsearch" => redgifs(q, limit, order, proxy),
        "xvsearch" => xvideos(q, limit, order, proxy),
        "xhsearch" => xhamster(q, limit, order, proxy),
        "xnsearch" => xnxx(q, limit, proxy),
        "epsearch" => eporner(q, limit, order, proxy),
        "ypsearch" => youporn(q, limit, proxy),
        _ => return ytdlp_search(t, proxy, key, q, limit),
    };
    r.map_err(|e| format!("search failed: {e}"))
}

fn ytdlp_search(t: &Tools, proxy: Option<&str>, key: &str, q: &str, limit: usize) -> Result<Vec<Hit>, String> {
    if !general(t).iter().any(|(k, _)| k == key) {
        return Err(format!("unknown search source '{key}'"));
    }
    let mut c = tools::cmd(&t.ytdlp, "yt-dlp")?;
    c.args(["--no-update", "--flat-playlist", "-J", "--no-warnings"]);
    if let Some(p) = proxy {
        c.args(["--proxy", p]);
    }
    let out = c.arg(format!("{key}{limit}:{q}")).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let e = String::from_utf8_lossy(&out.stderr);
        return Err(e.lines().rev().find(|l| l.contains("ERROR")).unwrap_or("search failed").to_string());
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    Ok(v["entries"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let url = e["webpage_url"].as_str().or(e["url"].as_str())?.to_string();
                    let thumb = e["thumbnail"]
                        .as_str()
                        .map(String::from)
                        .or_else(|| e["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(String::from));
                    Some(Hit {
                        id: e["id"].as_str().map(String::from),
                        title: e["title"].as_str().unwrap_or(&url).to_string(),
                        url,
                        thumbnail: thumb,
                        duration: e["duration"].as_f64(),
                        uploader: e["uploader"].as_str().or(e["channel"].as_str()).map(String::from),
                        views: e["view_count"].as_u64(),
                        referer: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default())
}

pub fn unescape(s: &str) -> String {
    let re = Regex::new(r"&(#x[0-9a-fA-F]+|#[0-9]+|[a-zA-Z]+);").unwrap();
    re.replace_all(s, |c: &regex::Captures| {
        let e = &c[1];
        let ch = if let Some(h) = e.strip_prefix("#x").or(e.strip_prefix("#X")) {
            u32::from_str_radix(h, 16).ok().and_then(char::from_u32)
        } else if let Some(d) = e.strip_prefix('#') {
            d.parse().ok().and_then(char::from_u32)
        } else {
            match e {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => None,
            }
        };
        ch.map(String::from).unwrap_or_else(|| c[0].to_string())
    })
    .trim()
    .to_string()
}

fn slug_title(path: &str) -> String {
    let slug = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let slug = Regex::new(r"-xh[a-zA-Z0-9]+$").unwrap().replace(slug, "");
    let slug = slug.trim_start_matches("video-").replace(['-', '_'], " ");
    unescape(&slug)
        .split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn dur_secs(v: &serde_json::Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return Some(n);
    }
    let s = v.as_str()?;
    let mut secs = 0f64;
    for p in s.split(':') {
        secs = secs * 60.0 + p.trim().parse::<f64>().ok()?;
    }
    Some(secs)
}

fn join(base: &str, href: &str) -> String {
    url::Url::parse(base).and_then(|b| b.join(href)).map(|u| u.to_string()).unwrap_or_else(|_| href.to_string())
}

fn enc(q: &str) -> String {
    url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>().replace('+', "%20")
}

fn fetch(url: &str, proxy: Option<&str>) -> Result<String, String> {
    net::get_text(url, &[], proxy)
}

fn pornhub(t: &Tools, q: &str, limit: usize, order: &str, proxy: Option<&str>) -> Result<Vec<Hit>, String> {
    let ordering = match order {
        "recent" => "&ordering=newest",
        "views" => "&ordering=mostviewed",
        "rating" => "&ordering=rating",
        _ => "",
    };
    let url = format!("https://www.pornhub.com/webmasters/search?search={}&thumbsize=medium{ordering}", enc(q));
    let text = net::get_impersonated(t, &url, proxy)?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(v["videos"]
        .as_array()
        .map(|a| {
            a.iter()
                .take(limit)
                .map(|x| Hit {
                    id: x["video_id"].as_str().map(String::from),
                    title: unescape(x["title"].as_str().unwrap_or("")),
                    url: x["url"].as_str().unwrap_or("").to_string(),
                    thumbnail: x["default_thumb"].as_str().or(x["thumb"].as_str()).map(String::from),
                    duration: dur_secs(&x["duration"]),
                    views: x["views"].as_u64(),
                    referer: Some("https://www.pornhub.com/".into()),
                    ..Default::default()
                })
                .collect()
        })
        .unwrap_or_default())
}

fn redgifs(q: &str, limit: usize, order: &str, proxy: Option<&str>) -> Result<Vec<Hit>, String> {
    let order = if ["trending", "latest", "top"].contains(&order) { order } else { "trending" };
    let c = net::client(proxy, 30)?;
    let tok: serde_json::Value = c
        .get("https://api.redgifs.com/v2/auth/temporary")
        .send()
        .and_then(|r| r.json())
        .map_err(|e| e.to_string())?;
    let Some(tok) = tok["token"].as_str() else { return Ok(vec![]) };
    let mut out = Vec::new();
    for page in 1..=5 {
        if out.len() >= limit {
            break;
        }
        let v: serde_json::Value = c
            .get("https://api.redgifs.com/v2/gifs/search")
            .query(&[("search_text", q), ("order", order), ("page", &page.to_string())])
            .header("Authorization", format!("Bearer {tok}"))
            .header("Referer", "https://www.redgifs.com/")
            .header("Origin", "https://www.redgifs.com")
            .header("x-customheader", format!("https://www.redgifs.com/browse?tags={}", enc(q)))
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json())
            .map_err(|e| e.to_string())?;
        let gifs = v["gifs"].as_array().cloned().unwrap_or_default();
        if gifs.is_empty() {
            break;
        }
        for g in gifs {
            let Some(id) = g["id"].as_str() else { continue };
            let tags: Vec<&str> = g["tags"].as_array().map(|a| a.iter().filter_map(|t| t.as_str()).collect()).unwrap_or_default();
            out.push(Hit {
                id: Some(id.to_string()),
                title: if tags.is_empty() { "RedGifs".into() } else { unescape(&tags.join(" ")) },
                url: format!("https://www.redgifs.com/watch/{id}"),
                thumbnail: g["urls"]["thumbnail"].as_str().or(g["urls"]["poster"].as_str()).map(String::from),
                duration: dur_secs(&g["duration"]),
                uploader: g["userName"].as_str().map(String::from),
                views: g["views"].as_u64(),
                referer: Some("https://www.redgifs.com/".into()),
            });
            if out.len() >= limit {
                break;
            }
        }
    }
    Ok(out)
}

fn thumb_blocks(text: &str, base: &str, href_re: &str, limit: usize) -> Vec<Hit> {
    let split = Regex::new(r#"class="[^"]*thumb-block"#).unwrap();
    let href = Regex::new(href_re).unwrap();
    let thumb = Regex::new(r#"data-src="(https://[^"]+)""#).unwrap();
    let mut out = Vec::new();
    for chunk in split.split(text).skip(1) {
        let Some(m) = href.captures(chunk) else { continue };
        let h = unescape(&m[1]);
        let id = if let Some(seg) = h.split('/').nth(1).filter(|s| s.starts_with("video.")) {
            Some(seg.trim_start_matches("video.").to_string())
        } else if h.starts_with("/video-") {
            h.split('-').nth(1).map(|s| s.split('/').next().unwrap_or(s).to_string())
        } else {
            None
        };
        out.push(Hit {
            id,
            title: unescape(&m[2]),
            url: join(base, &h),
            thumbnail: thumb.captures(chunk).map(|c| unescape(&c[1])),
            referer: Some(format!("{base}/")),
            ..Default::default()
        });
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn xvideos(q: &str, limit: usize, order: &str, proxy: Option<&str>) -> Result<Vec<Hit>, String> {
    let sort = match order {
        "recent" => "&sort=uploaddate",
        "views" => "&sort=views",
        "rating" => "&sort=rating",
        _ => "",
    };
    let text = fetch(&format!("https://www.xvideos.com/?k={}{sort}", enc(q)), proxy)?;
    Ok(thumb_blocks(&text, "https://www.xvideos.com", r#"<p class="title">\s*<a href="([^"]+)" title="([^"]+)""#, limit))
}

fn xnxx(q: &str, limit: usize, proxy: Option<&str>) -> Result<Vec<Hit>, String> {
    let text = fetch(&format!("https://www.xnxx.com/search/{}", enc(q)), proxy)?;
    Ok(thumb_blocks(&text, "https://www.xnxx.com", r#"<a href="(/video[^"]+)" title="([^"]+)""#, limit))
}

fn xhamster(q: &str, limit: usize, order: &str, proxy: Option<&str>) -> Result<Vec<Hit>, String> {
    let sort = match order {
        "recent" => "?sort=newest",
        "views" => "?sort=views",
        "rating" => "?sort=rated",
        _ => "",
    };
    let text = fetch(&format!("https://xhamster.com/search/{}{sort}", enc(q)), proxy)?;
    let card = Regex::new(r#"<a[^>]+data-role="thumb-link"[^>]+href="(https://xhamster\.com/videos/[^"]+)"[^>]*>"#).unwrap();
    let label = Regex::new(r#"aria-label="([^"]*)""#).unwrap();
    let img = Regex::new(r#"<img[^>]+src="(https://[^"]+)""#).unwrap();
    let mut out: Vec<Hit> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for m in card.captures_iter(&text) {
        let href = unescape(&m[1]);
        if !seen.insert(href.clone()) {
            continue;
        }
        let whole = m.get(0).unwrap();
        let after = &text[whole.end()..(whole.end() + 2500).min(text.len())];
        out.push(Hit {
            id: href.trim_end_matches('/').rsplit('/').next().map(String::from),
            title: label.captures(whole.as_str()).map(|c| unescape(&c[1])).unwrap_or_else(|| slug_title(&href)),
            thumbnail: img.captures(after).map(|c| unescape(&c[1])),
            url: href,
            referer: Some("https://xhamster.com/".into()),
            ..Default::default()
        });
        if out.len() >= limit {
            break;
        }
    }
    if out.is_empty() {
        let plain = Regex::new(r#"href="(https://xhamster\.com/videos/[^"]+)""#).unwrap();
        for m in plain.captures_iter(&text) {
            let href = m[1].to_string();
            if href.contains("/search/") || !seen.insert(href.clone()) {
                continue;
            }
            out.push(Hit { id: href.rsplit('/').next().map(String::from), title: slug_title(&href), url: href, ..Default::default() });
            if out.len() >= limit {
                break;
            }
        }
    }
    Ok(out)
}

fn eporner(q: &str, limit: usize, order: &str, proxy: Option<&str>) -> Result<Vec<Hit>, String> {
    let sort = match order {
        "recent" => "?sort=latest",
        "views" => "?sort=views",
        "rating" => "?sort=top",
        _ => "",
    };
    let text = fetch(&format!("https://www.eporner.com/search/{}/{sort}", enc(q)), proxy)?;
    let card = Regex::new(r#"<a href="(/video-[^"]+)"[^>]*>\s*(<img[^>]+>)"#).unwrap();
    let dsrc = Regex::new(r#"data-src="(https?://[^"]+)""#).unwrap();
    let src = Regex::new(r#"src="(https?://[^"]+)""#).unwrap();
    let alt = Regex::new(r#"alt="([^"]*)""#).unwrap();
    let id_of = |h: &str| h.split('/').nth(1).map(|s| s.trim_start_matches("video-").to_string());
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for m in card.captures_iter(&text) {
        let href = unescape(&m[1]);
        if !seen.insert(href.clone()) {
            continue;
        }
        let img = &m[2];
        let title = alt.captures(img).map(|c| unescape(&c[1])).filter(|s| !s.is_empty()).unwrap_or_else(|| slug_title(&href));
        out.push(Hit {
            id: id_of(&href),
            title,
            url: join("https://www.eporner.com", &href),
            thumbnail: dsrc.captures(img).or_else(|| src.captures(img)).map(|c| unescape(&c[1])),
            referer: Some("https://www.eporner.com/".into()),
            ..Default::default()
        });
        if out.len() >= limit {
            break;
        }
    }
    if out.is_empty() {
        let plain = Regex::new(r#"href="(/video-[^"]+)""#).unwrap();
        for m in plain.captures_iter(&text) {
            let href = m[1].to_string();
            if !seen.insert(href.clone()) {
                continue;
            }
            out.push(Hit { id: id_of(&href), title: slug_title(&href), url: join("https://www.eporner.com", &href), ..Default::default() });
            if out.len() >= limit {
                break;
            }
        }
    }
    Ok(out)
}

fn youporn(q: &str, limit: usize, proxy: Option<&str>) -> Result<Vec<Hit>, String> {
    let text = fetch(&format!("https://www.youporn.com/search/?query={}", enc(q)), proxy)?;
    let art = Regex::new(r#"<article[^>]+class="[^"]*video-box[^"]*"[^>]*>"#).unwrap();
    let label = Regex::new(r#"aria-label="([^"]*)""#).unwrap();
    let link = Regex::new(r#"href="(/watch/(\d+)[^"]*)""#).unwrap();
    let thumb = Regex::new(r#"data-(?:src|poster)="(https?://[^"]+)""#).unwrap();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for m in art.find_iter(&text) {
        let body = &text[m.end()..(m.end() + 5000).min(text.len())];
        let Some(l) = link.captures(body) else { continue };
        let (href, vid) = (unescape(&l[1]), l[2].to_string());
        if !seen.insert(vid.clone()) {
            continue;
        }
        out.push(Hit {
            id: Some(vid),
            title: label.captures(m.as_str()).map(|c| unescape(&c[1])).unwrap_or_else(|| slug_title(&href)),
            url: join("https://www.youporn.com", &href),
            thumbnail: thumb.captures(body).map(|c| unescape(&c[1])),
            referer: Some("https://www.youporn.com/".into()),
            ..Default::default()
        });
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}
