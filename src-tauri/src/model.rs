use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Blob {
    pub file: String,
    pub len: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Storyboard {
    pub blob: Blob,
    pub interval: f64,
    pub cols: u32,
    pub rows: u32,
    pub count: u32,
    pub tile_w: u32,
    pub tile_h: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub mime: String,
    pub size: u64,
    pub file: String,
    pub thumb: Option<Blob>,
    pub sb: Option<Storyboard>,
    pub duration: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub added: u64,
    pub favorite: bool,
    pub rating: u8,
    pub tags: Vec<String>,
    pub description: Option<String>,
    pub uploader: Option<String>,
    pub source: Option<String>,
    pub source_url: Option<String>,
    pub upload_date: Option<String>,
    pub views: Option<u64>,
    pub position: f64,
    pub watch_count: u32,
    pub last_watched: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub items: Vec<String>,
    pub created: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Sub {
    pub id: String,
    pub url: String,
    pub name: String,
    pub enabled: bool,
    pub last_checked: u64,
    pub last_found: u32,
    pub seen: Vec<String>,
    pub added: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Job {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub url: Option<String>,
    pub title: Option<String>,
    pub payload: serde_json::Value,
    pub progress: f64,
    pub speed: String,
    pub eta: String,
    pub note: String,
    pub error: Option<String>,
    pub created: u64,
    pub finished: Option<u64>,
    pub item_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct HistEntry {
    pub id: String,
    pub at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct OwnedSlots {
    pub primary: Option<u8>,
    pub recovery: Option<u8>,
    pub decoy: Option<u8>,
    pub duress: Option<u8>,
    pub primary_bound: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub concurrency: u32,
    pub quality: String,
    pub disk_min_gb: f64,
    pub sub_interval_min: u32,
    pub use_tor: bool,
    pub tor_host: String,
    pub tor_port: u16,
    pub use_proxy: bool,
    pub proxy_url: String,
    pub autoplay_next: bool,
    pub volume: f64,
    pub speed: f64,
    pub view_mode: String,
    pub autolock_min: u32,
    pub lock_on_minimize: bool,
    pub lock_on_blur: bool,
    pub block_capture: bool,
    pub delete_originals: bool,
    pub show_adult: bool,
    pub tool_ytdlp: String,
    pub tool_ffmpeg: String,
    pub tool_ffprobe: String,
    pub tool_python: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            concurrency: 2,
            quality: "best".into(),
            disk_min_gb: 2.0,
            sub_interval_min: 30,
            use_tor: false,
            tor_host: "127.0.0.1".into(),
            tor_port: 9050,
            use_proxy: false,
            proxy_url: String::new(),
            autoplay_next: true,
            volume: 1.0,
            speed: 1.0,
            view_mode: "grid".into(),
            autolock_min: 10,
            lock_on_minimize: true,
            lock_on_blur: false,
            block_capture: true,
            delete_originals: false,
            show_adult: true,
            tool_ytdlp: String::new(),
            tool_ffmpeg: String::new(),
            tool_ffprobe: String::new(),
            tool_python: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Index {
    pub items: Vec<Item>,
    pub collections: Vec<Collection>,
    pub subs: Vec<Sub>,
    pub jobs: Vec<Job>,
    pub history: Vec<HistEntry>,
    pub settings: Settings,
    pub cookies: Option<String>,
    pub slots: OwnedSlots,
    pub decoy_master: Option<String>,
}

impl Index {
    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }
    pub fn item_mut(&mut self, id: &str) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }
    pub fn job_mut(&mut self, id: &str) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|j| j.id == id)
    }
    pub fn files(&self) -> Vec<String> {
        let mut v = Vec::new();
        for it in &self.items {
            v.push(it.file.clone());
            if let Some(t) = &it.thumb {
                v.push(t.file.clone());
            }
            if let Some(s) = &it.sb {
                v.push(s.blob.file.clone());
            }
        }
        v
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
