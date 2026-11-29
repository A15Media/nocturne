use crate::crypto::{self, Key};
use crate::dpapi;
use crate::model::{now, Index, OwnedSlots};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

pub const SLOTS: usize = 8;
const PAYLOAD: usize = 96;
const SLOT_LEN: usize = 12 + PAYLOAD + 16;
const KS_HDR: usize = 4 + 12 + 32;
const KS_LEN: usize = KS_HDR + SLOTS * SLOT_LEN;
const KS_MAGIC: [u8; 4] = [0x30, 0x5c, 0x72, 0xa7];
const IDX_BUCKET: usize = 64 * 1024;

pub const K_PRIMARY: u8 = 1;
pub const K_RECOVERY: u8 = 2;
pub const K_DECOY: u8 = 3;
pub const K_DURESS: u8 = 4;
pub const MIN_CODE: usize = 12;

fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data).map_err(es)?;
    fs::rename(&tmp, path).map_err(es)
}

struct KeyFile {
    m: u32,
    t: u32,
    p: u32,
    salt: [u8; 32],
    slots: Vec<[u8; SLOT_LEN]>,
}

impl KeyFile {
    fn fresh(m: u32, t: u32, p: u32) -> Self {
        let mut slots = vec![[0u8; SLOT_LEN]; SLOTS];
        for s in &mut slots {
            crypto::fill_random(s);
        }
        Self { m, t, p, salt: crypto::random_bytes(), slots }
    }

    fn parse(b: &[u8]) -> Option<Self> {
        if b.len() != KS_LEN || b[..4] != KS_MAGIC {
            return None;
        }
        let u = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let mut salt = [0u8; 32];
        salt.copy_from_slice(&b[16..48]);
        let slots = (0..SLOTS)
            .map(|i| {
                let mut s = [0u8; SLOT_LEN];
                s.copy_from_slice(&b[KS_HDR + i * SLOT_LEN..KS_HDR + (i + 1) * SLOT_LEN]);
                s
            })
            .collect();
        Some(Self { m: u(4), t: u(8), p: u(12), salt, slots })
    }

    fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(KS_LEN);
        b.extend_from_slice(&KS_MAGIC);
        b.extend_from_slice(&self.m.to_le_bytes());
        b.extend_from_slice(&self.t.to_le_bytes());
        b.extend_from_slice(&self.p.to_le_bytes());
        b.extend_from_slice(&self.salt);
        for s in &self.slots {
            b.extend_from_slice(s);
        }
        b
    }

    fn wipe(&mut self, i: usize) {
        crypto::fill_random(&mut self.slots[i]);
    }
}

#[derive(Clone)]
struct Payload {
    kind: u8,
    index_no: u8,
    bound: bool,
    keyfile: bool,
    extra: u8,
    master: Key,
}

impl Payload {
    fn encode(&self) -> Zeroizing<Vec<u8>> {
        let mut v = Zeroizing::new(vec![0u8; PAYLOAD]);
        crypto::fill_random(&mut v[40..]);
        v[0] = self.kind;
        v[1] = self.index_no;
        v[2] = self.bound as u8;
        v[3] = self.keyfile as u8;
        v[4] = self.extra;
        v[8..40].copy_from_slice(self.master.as_ref());
        v
    }
    fn decode(v: &[u8]) -> Option<Self> {
        if v.len() != PAYLOAD || !(K_PRIMARY..=K_DURESS).contains(&v[0]) {
            return None;
        }
        Some(Self {
            kind: v[0],
            index_no: v[1],
            bound: v[2] == 1,
            keyfile: v[3] == 1,
            extra: v[4],
            master: crypto::key_from(&v[8..40])?,
        })
    }
}

fn kek(argon: &Key, i: usize, bind: Option<&Key>, kf: Option<&[u8; 32]>) -> Key {
    let mut parts: Vec<&[u8]> = vec![argon.as_ref()];
    if let Some(b) = bind {
        parts.push(b.as_ref());
    }
    if let Some(k) = kf {
        parts.push(k);
    }
    crypto::hkdf(&parts, &[b"slot".as_slice(), &[i as u8, bind.is_some() as u8, kf.is_some() as u8]].concat())
}

fn seal_slot(argon: &Key, i: usize, bind: Option<&Key>, kf: Option<&[u8; 32]>, p: &Payload) -> [u8; SLOT_LEN] {
    let ct = crypto::seal(&kek(argon, i, bind, kf), &p.encode(), &[i as u8]);
    let mut s = [0u8; SLOT_LEN];
    s.copy_from_slice(&ct);
    s
}

#[derive(Serialize, Deserialize, Default)]
struct MachineDisk {
    secret: String,
    setup: bool,
    keyfile: Option<String>,
}

pub struct Machine {
    secret: Option<Key>,
    pub setup: bool,
    pub keyfile: Option<String>,
    pub foreign: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessKind {
    Main,
    Decoy,
}

pub struct Session {
    pub key: Key,
    pub slot: u8,
    pub index_no: u8,
    pub kind: SessKind,
    pub via_recovery: bool,
    pub index: Index,
}

#[derive(Serialize)]
pub struct UnlockInfo {
    pub kind: SessKind,
    pub via_recovery: bool,
}

pub struct Store {
    pub dir: PathBuf,
    pub machine: Machine,
    pub session: Option<Session>,
}

pub fn recovery_code() -> String {
    let mut s = String::with_capacity(40);
    while s.len() < 40 {
        let b = crypto::random_bytes::<1>()[0];
        if b < 250 {
            s.push(char::from(b'0' + b % 10));
        }
    }
    s
}

fn keyfile_hash(path: &str) -> Option<[u8; 32]> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > 64 * 1024 * 1024 {
        return None;
    }
    Some(crypto::sha256(&fs::read(path).ok()?))
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        let mut s = Self {
            dir,
            machine: Machine { secret: None, setup: false, keyfile: None, foreign: false },
            session: None,
        };
        s.machine = s.load_machine();
        if KeyFile::parse(&fs::read(s.p("data_0")).unwrap_or_default()).is_none() {
            let _ = write_atomic(&s.p("data_0"), &KeyFile::fresh(256 * 1024, 3, 1).bytes());
        }
        for n in 0..2 {
            if !s.index_path(n).exists() {
                s.randomize_index(n);
            }
        }
        if let Ok(rd) = fs::read_dir(&s.dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with("t_") || n.ends_with(".tmp") {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
        s
    }

    pub fn p(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    pub fn new_file(&self) -> (String, PathBuf) {
        let name = format!("f_{}", hex::encode(crypto::random_bytes::<8>()));
        let path = self.p(&name);
        (name, path)
    }

    fn index_path(&self, no: u8) -> PathBuf {
        self.p(if no == 0 { "data_1" } else { "data_2" })
    }

    fn load_machine(&self) -> Machine {
        let path = self.p("data_3");
        if let Ok(raw) = fs::read(&path) {
            return match dpapi::unprotect(&raw).ok().and_then(|b| serde_json::from_slice::<MachineDisk>(&b).ok()) {
                Some(d) => Machine {
                    secret: hex::decode(&d.secret).ok().and_then(|b| crypto::key_from(&b)),
                    setup: d.setup,
                    keyfile: d.keyfile,
                    foreign: false,
                },
                None => Machine { secret: None, setup: true, keyfile: None, foreign: true },
            };
        }
        let m = Machine { secret: Some(crypto::new_key()), setup: false, keyfile: None, foreign: false };
        self.save_machine_raw(&m);
        m
    }

    fn save_machine_raw(&self, m: &Machine) {
        let Some(secret) = &m.secret else { return };
        let d = MachineDisk { secret: hex::encode(secret.as_ref()), setup: m.setup, keyfile: m.keyfile.clone() };
        let json = Zeroizing::new(serde_json::to_vec(&d).unwrap());
        if let Ok(p) = dpapi::protect(&json) {
            let _ = write_atomic(&self.p("data_3"), &p);
        }
    }

    fn save_machine(&self) {
        self.save_machine_raw(&self.machine);
    }

    pub fn is_setup(&self) -> bool {
        self.machine.setup || self.machine.foreign
    }

    pub fn can_bind(&self) -> bool {
        self.machine.secret.is_some()
    }

    fn read_keys(&self) -> Result<KeyFile, String> {
        KeyFile::parse(&fs::read(self.p("data_0")).map_err(es)?).ok_or_else(|| "key file corrupt".to_string())
    }

    fn write_keys(&self, kf: &KeyFile) -> Result<(), String> {
        write_atomic(&self.p("data_0"), &kf.bytes())
    }

    fn derive(&self, kf: &KeyFile, code: &str) -> Result<Key, String> {
        crypto::argon(code, &kf.salt, kf.m, kf.t, kf.p)
    }

    fn kf_hash(&self) -> Option<[u8; 32]> {
        self.machine.keyfile.as_deref().and_then(keyfile_hash)
    }

    fn find(&self, kf: &KeyFile, argon: &Key) -> Option<(usize, Payload)> {
        let bind = self.machine.secret.clone();
        let kfh = self.kf_hash();
        let mut combos: Vec<(Option<&Key>, Option<&[u8; 32]>)> = vec![(None, None)];
        if let Some(b) = &bind {
            combos.push((Some(b), None));
        }
        if let Some(k) = &kfh {
            combos.push((None, Some(k)));
            if let Some(b) = &bind {
                combos.push((Some(b), Some(k)));
            }
        }
        for i in 0..SLOTS {
            for (b, k) in &combos {
                if let Ok(pt) = crypto::open(&kek(argon, i, *b, *k), &kf.slots[i], &[i as u8]) {
                    if let Some(p) = Payload::decode(&Zeroizing::new(pt)) {
                        return Some((i, p));
                    }
                }
            }
        }
        None
    }

    fn load_index(&self, no: u8, key: &Key) -> Result<Index, String> {
        let path = self.index_path(no);
        let ikey = crypto::subkey(key, b"index");
        let aad = [b'i', no];
        let try_open = |p: &Path| -> Option<Index> {
            let pt = Zeroizing::new(crypto::open(&ikey, &fs::read(p).ok()?, &aad).ok()?);
            let n = u32::from_le_bytes(pt.get(..4)?.try_into().ok()?) as usize;
            serde_json::from_slice(pt.get(4..4 + n)?).ok()
        };
        if let Some(i) = try_open(&path) {
            return Ok(i);
        }
        let next = path.with_extension("next");
        if let Some(i) = try_open(&next) {
            let _ = fs::rename(&next, &path);
            return Ok(i);
        }
        Err("index unreadable".into())
    }

    fn write_index_to(&self, path: &Path, no: u8, key: &Key, index: &Index) -> Result<(), String> {
        let json = Zeroizing::new(serde_json::to_vec(index).map_err(es)?);
        let body = 4 + json.len();
        let padded = body.div_ceil(IDX_BUCKET) * IDX_BUCKET - 28;
        let mut pt = Zeroizing::new(vec![0u8; padded.max(body)]);
        pt[..4].copy_from_slice(&(json.len() as u32).to_le_bytes());
        pt[4..body].copy_from_slice(&json);
        let sealed = crypto::seal(&crypto::subkey(key, b"index"), &pt, &[b'i', no]);
        write_atomic(path, &sealed)
    }

    fn write_index(&self, no: u8, key: &Key, index: &Index) -> Result<(), String> {
        self.write_index_to(&self.index_path(no), no, key, index)
    }

    fn randomize_index(&self, no: u8) {
        let mut junk = vec![0u8; IDX_BUCKET];
        crypto::fill_random(&mut junk);
        let _ = write_atomic(&self.index_path(no), &junk);
    }

    pub fn save(&self) -> Result<(), String> {
        let s = self.session.as_ref().ok_or("vault is locked")?;
        self.write_index(s.index_no, &s.key, &s.index)
    }

    pub fn sess(&self) -> Result<&Session, String> {
        self.session.as_ref().ok_or_else(|| "vault is locked".to_string())
    }
    pub fn sess_mut(&mut self) -> Result<&mut Session, String> {
        self.session.as_mut().ok_or_else(|| "vault is locked".to_string())
    }
    pub fn key(&self) -> Result<Key, String> {
        Ok(self.sess()?.key.clone())
    }
    pub fn index(&self) -> Result<&Index, String> {
        Ok(&self.sess()?.index)
    }
    pub fn index_mut(&mut self) -> Result<&mut Index, String> {
        Ok(&mut self.sess_mut()?.index)
    }
    fn main(&self) -> Result<&Session, String> {
        let s = self.sess()?;
        if s.kind != SessKind::Main {
            return Err("not available".into());
        }
        Ok(s)
    }

    pub fn lock(&mut self) {
        self.session = None;
    }

    pub fn create(&mut self, code: &str, bind: bool) -> Result<String, String> {
        if code.chars().count() < MIN_CODE {
            return Err(format!("code needs at least {MIN_CODE} keys"));
        }
        let (m, t, p) = crypto::calibrate();
        let mut kf = KeyFile::fresh(m, t, p);
        let master = crypto::new_key();
        let argon = self.derive(&kf, code)?;
        let recovery = recovery_code();
        let argon_r = self.derive(&kf, &recovery)?;

        let bind_key = if bind { self.machine.secret.clone() } else { None };
        let mut order: Vec<usize> = (0..SLOTS).collect();
        shuffle(&mut order);
        let (pi, ri) = (order[0], order[1]);
        let mk = |kind| Payload { kind, index_no: 0, bound: false, keyfile: false, extra: 255, master: master.clone() };
        kf.slots[pi] = seal_slot(&argon, pi, bind_key.as_ref(), None, &Payload { bound: bind_key.is_some(), ..mk(K_PRIMARY) });
        kf.slots[ri] = seal_slot(&argon_r, ri, None, None, &mk(K_RECOVERY));

        let index = Index {
            slots: OwnedSlots { primary: Some(pi as u8), recovery: Some(ri as u8), primary_bound: bind_key.is_some(), ..Default::default() },
            ..Default::default()
        };
        self.write_index(0, &master, &index)?;
        self.randomize_index(1);
        self.write_keys(&kf)?;
        self.machine.setup = true;
        self.machine.keyfile = None;
        self.save_machine();
        self.session = Some(Session { key: master, slot: pi as u8, index_no: 0, kind: SessKind::Main, via_recovery: false, index });
        Ok(recovery)
    }

    pub fn unlock(&mut self, code: &str) -> Result<Option<UnlockInfo>, String> {
        let kf = self.read_keys()?;
        let argon = self.derive(&kf, code)?;
        let Some((i, p)) = self.find(&kf, &argon) else { return Ok(None) };
        match p.kind {
            K_DURESS => self.duress(kf, &argon, i, p).map(Some),
            kind => {
                let index_no = if kind == K_DECOY { 1 } else { 0 };
                let index = self.load_index(index_no, &p.master)?;
                let sk = if kind == K_DECOY { SessKind::Decoy } else { SessKind::Main };
                self.session = Some(Session { key: p.master, slot: i as u8, index_no, kind: sk, via_recovery: kind == K_RECOVERY, index });
                Ok(Some(UnlockInfo { kind: sk, via_recovery: kind == K_RECOVERY }))
            }
        }
    }

    fn duress(&mut self, mut kf: KeyFile, argon: &Key, slot: usize, p: Payload) -> Result<UnlockInfo, String> {
        let keep = p.extra as usize;
        for i in 0..SLOTS {
            if i != keep {
                kf.wipe(i);
            }
        }
        self.randomize_index(0);
        let decoy = if keep < SLOTS { self.load_index(1, &p.master).ok() } else { None };
        let info = match decoy {
            Some(index) => {
                self.write_keys(&kf)?;
                self.session = Some(Session { key: p.master.clone(), slot: keep as u8, index_no: 1, kind: SessKind::Decoy, via_recovery: false, index });
                UnlockInfo { kind: SessKind::Decoy, via_recovery: false }
            }
            None => {
                let master = crypto::new_key();
                let bind = if p.bound { self.machine.secret.clone() } else { None };
                kf.slots[slot] = seal_slot(argon, slot, bind.as_ref(), None, &Payload {
                    kind: K_PRIMARY, index_no: 0, bound: bind.is_some(), keyfile: false, extra: 255, master: master.clone(),
                });
                let index = Index {
                    slots: OwnedSlots { primary: Some(slot as u8), primary_bound: bind.is_some(), ..Default::default() },
                    ..Default::default()
                };
                self.write_index(0, &master, &index)?;
                self.randomize_index(1);
                self.write_keys(&kf)?;
                self.machine.keyfile = None;
                self.save_machine();
                self.session = Some(Session { key: master, slot: slot as u8, index_no: 0, kind: SessKind::Main, via_recovery: false, index });
                UnlockInfo { kind: SessKind::Main, via_recovery: false }
            }
        };
        let keep_files = self.index()?.files();
        let dir = self.dir.clone();
        std::thread::spawn(move || {
            if let Ok(rd) = fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.starts_with("f_") && !keep_files.contains(&n) {
                        let _ = fs::remove_file(e.path());
                    }
                }
            }
        });
        Ok(info)
    }

    fn verify(&self, code: &str) -> Result<(KeyFile, Key), String> {
        let s = self.main()?;
        let kf = self.read_keys()?;
        let argon = self.derive(&kf, code)?;
        match self.find(&kf, &argon) {
            Some((i, p)) if p.kind == K_PRIMARY && Some(i as u8) == s.index.slots.primary && p.master == s.key => Ok((kf, argon)),
            _ => Err("Current code is wrong".into()),
        }
    }

    fn free_slot(&self, owned: &OwnedSlots, reuse: Option<u8>) -> usize {
        if let Some(r) = reuse {
            return r as usize;
        }
        let used: Vec<u8> = [owned.primary, owned.recovery, owned.decoy, owned.duress].into_iter().flatten().collect();
        let mut free: Vec<usize> = (0..SLOTS).filter(|i| !used.contains(&(*i as u8))).collect();
        shuffle(&mut free);
        free[0]
    }

    fn ensure_unused(&self, kf: &KeyFile, argon: &Key, allow: Option<u8>) -> Result<(), String> {
        match self.find(kf, argon) {
            Some((i, _)) if Some(i as u8) != allow => Err("That code is already in use for something else".into()),
            _ => Ok(()),
        }
    }

    fn write_primary(&mut self, mut kf: KeyFile, argon: &Key, bind: bool, keyfile: Option<String>) -> Result<(), String> {
        let (key, owned) = {
            let s = self.main()?;
            (s.key.clone(), s.index.slots.clone())
        };
        let slot = self.free_slot(&owned, owned.primary);
        let bind_key = if bind { self.machine.secret.clone() } else { None };
        let kfh = keyfile.as_deref().map(|p| keyfile_hash(p).ok_or("Can't read that keyfile")).transpose()?;
        kf.slots[slot] = seal_slot(argon, slot, bind_key.as_ref(), kfh.as_ref(), &Payload {
            kind: K_PRIMARY, index_no: 0, bound: bind_key.is_some(), keyfile: kfh.is_some(), extra: 255, master: key,
        });
        self.write_keys(&kf)?;
        self.machine.keyfile = keyfile;
        self.save_machine();
        let s = self.sess_mut()?;
        s.index.slots.primary = Some(slot as u8);
        s.index.slots.primary_bound = bind_key.is_some();
        s.via_recovery = false;
        self.save()
    }

    pub fn primary_flags(&self) -> (bool, bool) {
        match self.session.as_ref() {
            Some(s) => (s.index.slots.primary_bound, self.machine.keyfile.is_some()),
            None => (false, false),
        }
    }

    pub fn change_code(&mut self, old: &str, new: &str, bind: bool) -> Result<(), String> {
        check_code(new)?;
        let (kf, _) = self.verify(old)?;
        let argon = self.derive(&kf, new)?;
        let primary = self.main()?.index.slots.primary;
        self.ensure_unused(&kf, &argon, primary)?;
        let keyfile = self.machine.keyfile.clone();
        self.write_primary(kf, &argon, bind, keyfile)
    }

    pub fn reset_code(&mut self, new: &str, bind: bool) -> Result<(), String> {
        check_code(new)?;
        if !self.main()?.via_recovery {
            return Err("Only available after unlocking with the recovery key".into());
        }
        let kf = self.read_keys()?;
        let argon = self.derive(&kf, new)?;
        let primary = self.main()?.index.slots.primary;
        self.ensure_unused(&kf, &argon, primary)?;
        self.write_primary(kf, &argon, bind, None)
    }

    pub fn set_protection(&mut self, code: &str, bind: bool, keyfile: Option<String>) -> Result<(), String> {
        let (kf, argon) = self.verify(code)?;
        self.write_primary(kf, &argon, bind, keyfile)
    }

    pub fn new_recovery(&mut self, code: &str) -> Result<String, String> {
        let (mut kf, _) = self.verify(code)?;
        let (key, owned) = {
            let s = self.main()?;
            (s.key.clone(), s.index.slots.clone())
        };
        let rc = recovery_code();
        let argon = self.derive(&kf, &rc)?;
        let slot = self.free_slot(&owned, owned.recovery);
        kf.slots[slot] = seal_slot(&argon, slot, None, None, &Payload { kind: K_RECOVERY, index_no: 0, bound: false, keyfile: false, extra: 255, master: key });
        self.write_keys(&kf)?;
        self.index_mut()?.slots.recovery = Some(slot as u8);
        self.save()?;
        Ok(rc)
    }

    pub fn set_decoy(&mut self, code: &str, decoy_code: &str) -> Result<(), String> {
        check_code(decoy_code)?;
        let (mut kf, _) = self.verify(code)?;
        let argon = self.derive(&kf, decoy_code)?;
        let owned = self.main()?.index.slots.clone();
        self.ensure_unused(&kf, &argon, owned.decoy)?;
        let bind = self.machine.secret.clone();
        let master = match self.main()?.index.decoy_master.as_deref().and_then(|h| hex::decode(h).ok()).and_then(|b| crypto::key_from(&b)) {
            Some(k) => k,
            None => {
                let k = crypto::new_key();
                let di = Index { slots: OwnedSlots { primary_bound: bind.is_some(), ..Default::default() }, ..Default::default() };
                self.write_index(1, &k, &di)?;
                k
            }
        };
        let slot = self.free_slot(&owned, owned.decoy);
        kf.slots[slot] = seal_slot(&argon, slot, bind.as_ref(), None, &Payload { kind: K_DECOY, index_no: 1, bound: bind.is_some(), keyfile: false, extra: 255, master: master.clone() });
        if let Some(d) = owned.duress {
            kf.wipe(d as usize);
        }
        self.write_keys(&kf)?;
        let idx = self.index_mut()?;
        idx.slots.decoy = Some(slot as u8);
        idx.slots.duress = None;
        idx.decoy_master = Some(hex::encode(master.as_ref()));
        self.save()
    }

    pub fn remove_decoy(&mut self, code: &str) -> Result<(), String> {
        let (mut kf, _) = self.verify(code)?;
        let owned = self.main()?.index.slots.clone();
        if let Some(k) = self.main()?.index.decoy_master.as_deref().and_then(|h| hex::decode(h).ok()).and_then(|b| crypto::key_from(&b)) {
            if let Ok(di) = self.load_index(1, &k) {
                for f in di.files() {
                    let _ = fs::remove_file(self.p(&f));
                }
            }
        }
        for s in [owned.decoy, owned.duress].into_iter().flatten() {
            kf.wipe(s as usize);
        }
        self.write_keys(&kf)?;
        self.randomize_index(1);
        let idx = self.index_mut()?;
        idx.slots.decoy = None;
        idx.slots.duress = None;
        idx.decoy_master = None;
        self.save()
    }

    pub fn set_duress(&mut self, code: &str, duress_code: &str) -> Result<(), String> {
        check_code(duress_code)?;
        let (mut kf, _) = self.verify(code)?;
        let argon = self.derive(&kf, duress_code)?;
        let (owned, decoy_master) = {
            let s = self.main()?;
            (s.index.slots.clone(), s.index.decoy_master.clone())
        };
        self.ensure_unused(&kf, &argon, owned.duress)?;
        let master = decoy_master.as_deref().and_then(|h| hex::decode(h).ok()).and_then(|b| crypto::key_from(&b)).unwrap_or_else(crypto::new_key);
        let bind = self.machine.secret.clone();
        let slot = self.free_slot(&owned, owned.duress);
        kf.slots[slot] = seal_slot(&argon, slot, bind.as_ref(), None, &Payload {
            kind: K_DURESS, index_no: 1, bound: bind.is_some(), keyfile: false, extra: owned.decoy.unwrap_or(255), master,
        });
        self.write_keys(&kf)?;
        self.index_mut()?.slots.duress = Some(slot as u8);
        self.save()
    }

    pub fn remove_duress(&mut self, code: &str) -> Result<(), String> {
        let (mut kf, _) = self.verify(code)?;
        if let Some(d) = self.main()?.index.slots.duress {
            kf.wipe(d as usize);
            self.write_keys(&kf)?;
        }
        self.index_mut()?.slots.duress = None;
        self.save()
    }

    pub fn commit_rekey(&mut self, code: &str, new_master: Key, mut index: Index) -> Result<String, String> {
        let (mut kf, argon) = self.verify(code)?;
        let (bound, keyfile) = (index.slots.primary_bound && self.machine.secret.is_some(), self.machine.keyfile.clone());
        let owned = index.slots.clone();
        let rc = recovery_code();
        let argon_r = self.derive(&kf, &rc)?;
        let pslot = owned.primary.unwrap_or(0) as usize;
        let rslot = self.free_slot(&owned, owned.recovery);
        let kfh = keyfile.as_deref().and_then(keyfile_hash);
        let bind = if bound { self.machine.secret.clone() } else { None };
        kf.slots[pslot] = seal_slot(&argon, pslot, bind.as_ref(), kfh.as_ref(), &Payload {
            kind: K_PRIMARY, index_no: 0, bound: bind.is_some(), keyfile: kfh.is_some(), extra: 255, master: new_master.clone(),
        });
        kf.slots[rslot] = seal_slot(&argon_r, rslot, None, None, &Payload { kind: K_RECOVERY, index_no: 0, bound: false, keyfile: false, extra: 255, master: new_master.clone() });
        index.slots.recovery = Some(rslot as u8);
        let next = self.index_path(0).with_extension("next");
        self.write_index_to(&next, 0, &new_master, &index)?;
        self.write_keys(&kf)?;
        fs::rename(&next, self.index_path(0)).map_err(es)?;
        let s = self.sess_mut()?;
        s.key = new_master;
        s.index = index;
        Ok(rc)
    }

    pub fn verify_code(&self, code: &str) -> Result<(), String> {
        self.verify(code).map(|_| ())
    }

    pub fn destroy(&mut self) -> Result<(), String> {
        self.sess()?;
        self.session = None;
        if let Ok(rd) = fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with("f_") {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
        self.write_keys(&KeyFile::fresh(256 * 1024, 3, 1))?;
        self.randomize_index(0);
        self.randomize_index(1);
        self.machine.setup = false;
        self.machine.keyfile = None;
        if self.machine.foreign {
            self.machine = Machine { secret: Some(crypto::new_key()), setup: false, keyfile: None, foreign: false };
        }
        self.save_machine();
        Ok(())
    }

    pub fn destroy_current(&mut self) -> Result<(), String> {
        let s = self.sess()?;
        if s.kind == SessKind::Main {
            return self.destroy();
        }
        let (files, slot) = (s.index.files(), s.slot);
        let mut kf = self.read_keys()?;
        kf.wipe(slot as usize);
        self.write_keys(&kf)?;
        self.randomize_index(1);
        for f in files {
            let _ = fs::remove_file(self.p(&f));
        }
        self.session = None;
        self.machine.setup = false;
        self.save_machine();
        Ok(())
    }

    pub fn params(&self) -> (u32, u32, u32) {
        self.read_keys().map(|k| (k.m, k.t, k.p)).unwrap_or((0, 0, 0))
    }

    pub fn created_hint(&self) -> u64 {
        now()
    }
}

pub fn check_code(code: &str) -> Result<(), String> {
    let n = code.chars().count();
    if n < MIN_CODE {
        return Err(format!("Codes need at least {MIN_CODE} keys (you used {n})"));
    }
    if code.chars().all(|c| c == code.chars().next().unwrap()) {
        return Err("Don't use the same key over and over".into());
    }
    Ok(())
}

fn shuffle<T>(v: &mut [T]) {
    for i in (1..v.len()).rev() {
        let j = (u32::from_le_bytes(crypto::random_bytes::<4>()) as usize) % (i + 1);
        v.swap(i, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("st-{}", crypto::random_id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn full_slot_lifecycle() {
        let dir = tmp();
        let mut s = Store::new(dir.clone());
        let ks_len = fs::metadata(dir.join("data_0")).unwrap().len();
        let rc = s.create("1337*42+9876", true).unwrap();
        assert_eq!(fs::metadata(dir.join("data_0")).unwrap().len(), ks_len, "key file size must never change");
        s.index_mut().unwrap().settings.concurrency = 5;
        s.save().unwrap();
        s.lock();

        assert!(s.unlock("1337*42+9875").unwrap().is_none());
        let u = s.unlock("1337*42+9876").unwrap().unwrap();
        assert!(u.kind == SessKind::Main && !u.via_recovery);
        assert_eq!(s.index().unwrap().settings.concurrency, 5);
        s.lock();
        assert!(s.unlock(&rc).unwrap().unwrap().via_recovery);

        s.set_decoy("1337*42+9876", "000000000001+").unwrap();
        s.set_duress("1337*42+9876", "999999999999-").unwrap();
        s.lock();
        assert!(s.unlock("000000000001+").unwrap().unwrap().kind == SessKind::Decoy);
        assert_eq!(s.index().unwrap().settings.concurrency, 2);
        s.lock();
        assert_eq!(fs::metadata(dir.join("data_0")).unwrap().len(), ks_len);

        assert!(s.unlock("999999999999-").unwrap().unwrap().kind == SessKind::Decoy);
        s.lock();
        assert!(s.unlock("1337*42+9876").unwrap().is_none());
        assert!(s.unlock(&rc).unwrap().is_none());
        assert!(s.unlock("000000000001+").unwrap().is_some());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn duress_without_decoy_becomes_empty_vault() {
        let dir = tmp();
        let mut s = Store::new(dir.clone());
        s.create("123456789012", false).unwrap();
        s.index_mut().unwrap().settings.concurrency = 7;
        s.save().unwrap();
        s.set_duress("123456789012", "210987654321").unwrap();
        s.lock();
        assert!(s.unlock("210987654321").unwrap().unwrap().kind == SessKind::Main);
        assert_eq!(s.index().unwrap().settings.concurrency, 2, "fresh vault");
        s.lock();
        assert!(s.unlock("123456789012").unwrap().is_none());
        assert!(s.unlock("210987654321").unwrap().is_some(), "duress code now opens the empty vault");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn change_code_and_rebind() {
        let dir = tmp();
        let mut s = Store::new(dir.clone());
        s.create("111122223333", true).unwrap();
        s.change_code("111122223333", "444455556666", false).unwrap();
        s.lock();
        assert!(s.unlock("111122223333").unwrap().is_none());
        assert!(s.unlock("444455556666").unwrap().is_some());
        s.set_protection("444455556666", true, None).unwrap();
        s.lock();
        assert!(s.unlock("444455556666").unwrap().is_some());
        fs::remove_dir_all(&dir).ok();
    }
}
