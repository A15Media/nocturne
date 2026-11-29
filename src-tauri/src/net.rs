use crate::model::Settings;
use crate::tools::{self, Tools};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64U, Engine};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::Stdio;
use std::time::Duration;
use tauri::http::{Request, Response};

pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";
const MAX_SPAN: u64 = 6 * 1024 * 1024;

pub fn proxy_of(s: &Settings) -> Option<String> {
    if s.use_tor {
        return Some(format!("socks5h://{}:{}", s.tor_host.trim(), s.tor_port));
    }
    if s.use_proxy && !s.proxy_url.trim().is_empty() {
        let p = s.proxy_url.trim();
        return Some(if let Some(rest) = p.strip_prefix("socks5://") { format!("socks5h://{rest}") } else { p.to_string() });
    }
    None
}

pub fn client(proxy: Option<&str>, timeout: u64) -> Result<reqwest::blocking::Client, String> {
    let mut b = reqwest::blocking::Client::builder()
        .user_agent(UA)
        .timeout(Duration::from_secs(timeout))
        .connect_timeout(Duration::from_secs(15));
    if let Some(p) = proxy {
        b = b.proxy(reqwest::Proxy::all(p).map_err(|e| format!("bad proxy: {e}"))?);
    }
    b.build().map_err(|e| e.to_string())
}

pub fn get_text(url: &str, headers: &[(&str, String)], proxy: Option<&str>) -> Result<String, String> {
    let mut rq = client(proxy, 30)?.get(url);
    for (k, v) in headers {
        rq = rq.header(*k, v);
    }
    let r = rq.send().map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("HTTP {}", r.status().as_u16()));
    }
    r.text().map_err(|e| e.to_string())
}

pub fn get_bytes(url: &str, headers: &HashMap<String, String>, proxy: Option<&str>, cap: usize) -> Result<Vec<u8>, String> {
    let mut rq = client(proxy, 30)?.get(url);
    for (k, v) in headers {
        rq = rq.header(k, v);
    }
    let r = rq.send().map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("HTTP {}", r.status().as_u16()));
    }
    let mut out = Vec::new();
    r.take(cap as u64).read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn get_impersonated(t: &Tools, url: &str, proxy: Option<&str>) -> Result<String, String> {
    const PY: &str = r#"
import sys, json
from curl_cffi import requests
a = json.loads(sys.stdin.read())
kw = {"impersonate": "chrome", "timeout": 30}
if a.get("proxy"): kw["proxies"] = {"http": a["proxy"], "https": a["proxy"]}
r = requests.get(a["url"], **kw)
sys.stdout.buffer.write(json.dumps({"status": r.status_code, "text": r.text}).encode())
"#;
    let mut child = tools::cmd(&t.python, "python")?
        .args(["-I", "-c", PY])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let arg = serde_json::json!({ "url": url, "proxy": proxy }).to_string();
    child.stdin.take().unwrap().write_all(arg.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().last().unwrap_or("python helper failed");
        return Err(if last.contains("No module named") { "curl_cffi isn't installed (pip install curl_cffi)".into() } else { last.to_string() });
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let status = v["status"].as_u64().unwrap_or(0);
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    Ok(v["text"].as_str().unwrap_or("").to_string())
}

pub fn network_test(proxy: Option<&str>) -> serde_json::Value {
    let r = client(proxy, 25).and_then(|c| {
        c.get("https://api.ipify.org?format=json").send().and_then(|r| r.json::<serde_json::Value>()).map_err(|e| e.to_string())
    });
    match r {
        Ok(v) => serde_json::json!({ "ok": true, "ip": v["ip"], "proxy": proxy }),
        Err(e) => serde_json::json!({ "ok": false, "error": e.chars().take(200).collect::<String>(), "proxy": proxy }),
    }
}

pub fn proxy_path(url: &str, headers: &HashMap<String, String>) -> String {
    let h = if headers.is_empty() { String::new() } else { B64U.encode(serde_json::to_vec(headers).unwrap()) };
    format!("p?u={}&h={}", B64U.encode(url), h)
}

fn blocked_host(u: &url::Url) -> bool {
    match u.host() {
        Some(url::Host::Domain(d)) => {
            let d = d.to_ascii_lowercase();
            d == "localhost" || d.ends_with(".localhost")
        }
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified(),
        None => true,
    }
}

fn rewrite_m3u8(text: &str, base: &url::Url, headers: &HashMap<String, String>) -> String {
    let uri_re = regex::Regex::new(r#"URI="([^"]+)""#).unwrap();
    let abs = |u: &str| base.join(u).map(|x| x.to_string()).unwrap_or_else(|_| u.to_string());
    let mut out = String::with_capacity(text.len() * 2);
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('#') {
            out.push_str(&uri_re.replace_all(line, |c: &regex::Captures| format!("URI=\"{}\"", proxy_path(&abs(&c[1]), headers))));
        } else if !t.is_empty() {
            out.push_str(&proxy_path(&abs(t), headers));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Via {
    Rustls,
    Native,
    Chrome,
}

static HOST_VIA: std::sync::OnceLock<parking_lot::Mutex<HashMap<String, Via>>> = std::sync::OnceLock::new();
fn host_via() -> &'static parking_lot::Mutex<HashMap<String, Via>> {
    HOST_VIA.get_or_init(Default::default)
}

struct Up {
    status: u16,
    ctype: String,
    crange: Option<String>,
    final_url: url::Url,
    body: Vec<u8>,
}

fn blocked_status(s: u16) -> bool {
    matches!(s, 403 | 410 | 429 | 451)
}

fn fetch_reqwest(native: bool, proxy: Option<&str>, u: &url::Url, headers: &HashMap<String, String>, cap: u64) -> Result<Up, String> {
    let mut b = reqwest::blocking::Client::builder().user_agent(UA).timeout(Duration::from_secs(60)).connect_timeout(Duration::from_secs(15));
    b = if native { b.use_native_tls() } else { b.use_rustls_tls() };
    if let Some(p) = proxy {
        b = b.proxy(reqwest::Proxy::all(p).map_err(|e| format!("bad proxy: {e}"))?);
    }
    let mut rq = b.build().map_err(|e| e.to_string())?.get(u.clone());
    for (k, v) in headers {
        rq = rq.header(k, v);
    }
    let resp = rq.send().map_err(|e| {
        let why = if e.is_timeout() { "timed out" } else if e.is_connect() { "couldn't connect" } else { "request failed" };
        format!("{why}: {e}")
    })?;
    let hv = |k: &str| resp.headers().get(k).and_then(|v| v.to_str().ok()).map(String::from);
    let (status, ctype, crange, final_url) = (resp.status().as_u16(), hv("content-type").unwrap_or_default(), hv("content-range"), resp.url().clone());
    let mut body = Vec::new();
    resp.take(cap).read_to_end(&mut body).map_err(|e| e.to_string())?;
    Ok(Up { status, ctype, crange, final_url, body })
}

fn fetch_chrome(t: &Tools, proxy: Option<&str>, u: &url::Url, headers: &HashMap<String, String>, cap: u64) -> Result<Up, String> {
    use base64::engine::general_purpose::STANDARD;
    const PY: &str = r#"
import sys, json, base64
from curl_cffi import requests
a = json.loads(sys.stdin.read())
kw = {"impersonate": "chrome", "timeout": 45, "headers": a["headers"], "allow_redirects": True}
if a.get("proxy"): kw["proxies"] = {"http": a["proxy"], "https": a["proxy"]}
r = requests.get(a["url"], **kw)
sys.stdout.write(json.dumps({"status": r.status_code, "ctype": r.headers.get("content-type", ""), "crange": r.headers.get("content-range"), "url": str(r.url), "body": base64.b64encode(r.content[:a["cap"]]).decode()}))
"#;
    let hd: HashMap<&String, &String> = headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("user-agent")).collect();
    let mut child = tools::cmd(&t.python, "python")?
        .args(["-I", "-c", PY])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let arg = serde_json::json!({ "url": u.as_str(), "headers": hd, "proxy": proxy, "cap": cap }).to_string();
    child.stdin.take().unwrap().write_all(arg.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("chrome fetch failed").to_string());
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    Ok(Up {
        status: v["status"].as_u64().unwrap_or(0) as u16,
        ctype: v["ctype"].as_str().unwrap_or("").to_string(),
        crange: v["crange"].as_str().map(String::from),
        final_url: v["url"].as_str().and_then(|s| url::Url::parse(s).ok()).unwrap_or_else(|| u.clone()),
        body: STANDARD.decode(v["body"].as_str().unwrap_or("")).map_err(|e| e.to_string())?,
    })
}

fn fetch_adaptive(t: &Tools, proxy: Option<&str>, u: &url::Url, headers: &HashMap<String, String>, cap: u64) -> Result<Up, String> {
    let host = u.host_str().unwrap_or("").to_string();
    let order: &[Via] = match host_via().lock().get(&host) {
        Some(Via::Chrome) => &[Via::Chrome, Via::Native],
        Some(Via::Native) => &[Via::Native, Via::Chrome],
        _ => &[Via::Rustls, Via::Native, Via::Chrome],
    };
    let mut last: Option<Result<Up, String>> = None;
    for &via in order {
        if via == Via::Chrome && t.python.is_none() {
            continue;
        }
        let r = match via {
            Via::Chrome => fetch_chrome(t, proxy, u, headers, cap),
            v => fetch_reqwest(v == Via::Native, proxy, u, headers, cap),
        };
        match r {
            Ok(up) if !blocked_status(up.status) => {
                if via != Via::Rustls {
                    host_via().lock().insert(host, via);
                }
                return Ok(up);
            }
            other => last = Some(other),
        }
    }
    last.unwrap_or_else(|| Err("no fetch method available".into()))
}

pub fn handle(proxy: Option<String>, t: &Tools, req: Request<Vec<u8>>) -> Response<Vec<u8>> {
    match serve(proxy, t, &req) {
        Ok(r) => r,
        Err((code, msg)) => Response::builder()
            .status(code)
            .header("Access-Control-Allow-Origin", "*")
            .body(msg.into_bytes())
            .unwrap(),
    }
}

fn serve(proxy: Option<String>, t: &Tools, req: &Request<Vec<u8>>) -> Result<Response<Vec<u8>>, (u16, String)> {
    let q: HashMap<String, String> = url::form_urlencoded::parse(req.uri().query().unwrap_or("").as_bytes()).into_owned().collect();
    let target = q.get("u").and_then(|u| B64U.decode(u).ok()).and_then(|b| String::from_utf8(b).ok()).ok_or((400, "bad url".to_string()))?;
    let headers: HashMap<String, String> = q
        .get("h")
        .filter(|h| !h.is_empty())
        .and_then(|h| B64U.decode(h).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let parsed = url::Url::parse(&target).map_err(|_| (400, "bad url".to_string()))?;
    if !matches!(parsed.scheme(), "http" | "https") || blocked_host(&parsed) {
        return Err((400, "refused".into()));
    }

    let mut send_headers = headers.clone();
    if let Some(r) = req.headers().get("range").and_then(|h| h.to_str().ok()) {
        let capped = match r.strip_prefix("bytes=").and_then(|s| s.split_once('-')) {
            Some((a, "")) if !a.is_empty() => a.parse::<u64>().map(|s| format!("bytes={}-{}", s, s + MAX_SPAN - 1)).unwrap_or(r.to_string()),
            _ => r.to_string(),
        };
        send_headers.insert("Range".into(), capped);
    }
    let up = fetch_adaptive(t, proxy.as_deref(), &parsed, &send_headers, 64 << 20).map_err(|e| {
        let route = if proxy.is_some() { " (through your Tor/proxy; check Settings → Test route)" } else { "" };
        (502, format!("{e}{route}"))
    })?;
    let Up { status, ctype, crange, final_url, body } = up;
    let ctype = if ctype.is_empty() { "application/octet-stream".to_string() } else { ctype };
    let mut is_playlist = ctype.contains("mpegurl") || final_url.path().to_ascii_lowercase().ends_with(".m3u8");
    if !is_playlist && body.len() < 4 << 20 && body.trim_ascii_start().starts_with(b"#EXTM3U") {
        is_playlist = true;
    }
    if status >= 400 {
        let snippet: String = String::from_utf8_lossy(&body).chars().filter(|c| !c.is_control()).take(120).collect();
        return Err((status, format!("upstream HTTP {status} from {}: {snippet}", final_url.host_str().unwrap_or("?"))));
    }
    let mut b = Response::builder()
        .status(status)
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-store");
    if is_playlist {
        let text = rewrite_m3u8(&String::from_utf8_lossy(&body), &final_url, &headers);
        return Ok(b.header("Content-Type", "application/vnd.apple.mpegurl").body(text.into_bytes()).unwrap());
    }
    b = b.header("Content-Type", ctype).header("Accept-Ranges", "bytes");
    if let Some(cr) = crange {
        b = b.header("Content-Range", cr);
    }
    Ok(b.header("Content-Length", body.len().to_string()).body(body).unwrap())
}
