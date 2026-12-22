//! Keeping settings the same on each of the owner's devices, through a sync server of their own.
//!
//! Off until its user enters the server's address and this device's token: until then nothing is
//! sent anywhere. The server keeps whole JSON documents under a key, each with a revision; a write
//! names the revision it replaces and is refused with 412 if another device got there first. What
//! goes in a document, and how two of them are put together, is decided here.
//!
//! Everything is kept on the device first. A changed setting is saved at once, as ever, and only
//! told to the server later; what hasn't been told is whatever differs from the last copy both
//! sides agreed on, so it outlives a restart without a queue of its own.
//!
//! The same on every platform. What differs, such as where the token is kept, is each platform's
//! [`Host`].

use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What sync needs from the Drift it's part of. Called from any thread.
pub trait Host: Send + Sync {
    /// Drift's data folder, where what was agreed with the server is kept.
    fn data_dir(&self) -> PathBuf;
    /// Whether this copy was started for development, with `DRIFT_DEV`.
    fn dev(&self) -> bool;
    /// Whether this is a private window's process, which never syncs.
    fn private(&self) -> bool;
    /// The settings as last saved.
    fn settings(&self) -> Value;
    /// Asks a server for something once. Nothing is followed, and no cookies are kept.
    fn request(&self, verb: &str, url: &str, headers: &[(&str, String)], body: Option<&[u8]>, limit: usize) -> Result<Reply, String>;
    /// Sends an event to the interface.
    fn emit(&self, event: Value);
    /// Sends an event to the interface and to Drift's own pages.
    fn tell(&self, event: Value);
    /// Keeps the token where only this user can read it. False if it couldn't be kept.
    fn keep_token(&self, token: &str) -> bool;
    /// The token that was kept, unless there's none or it can't be read.
    fn token(&self) -> Option<String>;
    fn forget_token(&self);
}

/// A server's answer.
pub struct Reply {
    pub status: u32,
    /// Its `Sync-Revision` header, empty where there was none.
    pub revision: String,
    pub body: Vec<u8>,
}

static HOST: OnceLock<Box<dyn Host>> = OnceLock::new();

/// Says which Drift this is part of. Has to come before anything else here; until it does, sync
/// is off.
pub fn set_host(host: impl Host + 'static) {
    let _ = HOST.set(Box::new(host));
}

fn host() -> Option<&'static dyn Host> {
    HOST.get().map(|host| &**host)
}

/// A private window's process, or one that never said what it's part of.
fn barred() -> bool {
    host().is_none_or(Host::private)
}

/// The version of the document's own shape. A document of a later shape is left alone.
const SCHEMA: i64 = 1;
/// How many times a write that lost a race is put together again and sent, before giving up for now.
const TRIES: usize = 4;
/// The server takes no more than this.
const LARGEST: usize = 256 * 1024;

/// What a setting holds, so a value of the wrong kind from elsewhere is passed over.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Switch,
    Number,
    Text,
    List,
    Table,
}

/// The settings that travel. Only these: a setting that isn't listed stays on the device, so a new
/// one never leaves it by accident. Left out on purpose: what belongs to one PC (`downloads`,
/// `gpu`, `flags`, `updates`), what one install has been shown (`welcome`, `updateSeen`,
/// `offeredBlocker`), what opens the locked workspaces (`lockWith`, `lockAfter`), the news
/// sources with their sign-ins and private calendar addresses (`live`), `routes`, which name
/// workspaces that don't travel yet, and `aiTools`: letting AI tools in is said on each PC.
pub const TRAVELS: &[(&str, Kind)] = &[
    ("theme", Kind::Text),
    ("siteTheme", Kind::Text),
    ("moveTop", Kind::Switch),
    ("moveAlt", Kind::Switch),
    ("tabCycle", Kind::Text),
    ("newTabRow", Kind::Text),
    ("libraryPanel", Kind::Switch),
    ("libraryKind", Kind::Text),
    ("sleep", Kind::Number),
    ("unload", Kind::Number),
    ("restCovered", Kind::Switch),
    ("awake", Kind::List),
    ("glanceKey", Kind::Text),
    ("splitKey", Kind::Text),
    ("clickFirst", Kind::Text),
    ("glanceLeaving", Kind::Switch),
    ("search", Kind::Text),
    ("bangs", Kind::List),
    ("suggest", Kind::Switch),
    ("oftenFirst", Kind::Switch),
    ("tracking", Kind::Text),
    ("hideCookies", Kind::Switch),
    ("httpsOnly", Kind::Switch),
    ("smartScreen", Kind::Switch),
    ("secureDns", Kind::Switch),
    ("savePasswords", Kind::Switch),
    ("autofill", Kind::Switch),
    ("clearOnExit", Kind::Switch),
    ("clearKinds", Kind::List),
    ("keepSites", Kind::List),
    ("translate", Kind::Table),
    ("mediaKeys", Kind::Switch),
    ("autoplay", Kind::Switch),
    ("popOut", Kind::Switch),
    ("keepPages", Kind::Switch),
    ("swipe", Kind::Switch),
    ("statusBar", Kind::Switch),
    ("vimKeys", Kind::Switch),
    ("vimOff", Kind::List),
    ("vimBinds", Kind::Table),
    ("siteKeys", Kind::Switch),
    ("shortcuts", Kind::Table),
    ("commands", Kind::Table),
    ("letters", Kind::Table),
    ("shot", Kind::Table),
];

fn fits(kind: Kind, value: &Value) -> bool {
    match kind {
        Kind::Switch => value.is_boolean(),
        Kind::Number => value.as_f64().is_some_and(f64::is_finite),
        Kind::Text => value.is_string(),
        Kind::List => value.is_array(),
        Kind::Table => value.is_object(),
    }
}

/// The settings of this device that travel, as they are in `settings`.
pub fn travelling(settings: &Value) -> Map<String, Value> {
    TRAVELS.iter().filter_map(|(key, kind)| settings.get(*key).filter(|value| fits(*kind, value)).map(|value| (key.to_string(), value.clone()))).collect()
}

// ---------- Putting two copies together ----------

/// A document as the server keeps it: `{ schema, settings: { key: value }, changed: { key: time } }`,
/// `changed` saying when each setting was last changed, in milliseconds since 1970. Whatever else
/// is in it, and settings this version doesn't know, are kept as they are.
fn part<'a>(document: &'a Value, name: &str) -> Option<&'a Map<String, Value>> {
    document.get(name).and_then(Value::as_object)
}

fn time(map: Option<&Map<String, Value>>, key: &str) -> i64 {
    map.and_then(|map| map.get(key)).and_then(Value::as_i64).unwrap_or(0)
}

/// What came of putting the copies together.
#[derive(Debug, PartialEq)]
pub struct Merged {
    /// The document as it should now be on the server.
    pub document: Value,
    /// Settings to change on this device: the other side's, for those it changed.
    pub apply: Map<String, Value>,
    /// Settings this device had changed that the other side changed more lately: these lose.
    pub lost: Vec<String>,
    /// The document differs from what the server has, and has to be sent.
    pub send: bool,
}

/// Puts this device's settings together with the server's, setting by setting, against `base`,
/// the last copy both agreed on (`Null` for none). `touched` is when each of this device's own
/// changes was made: a setting that isn't in it wasn't changed here, however it differs, and the
/// server's stands, so what came from there but was never put in place isn't sent back as news.
/// One the server has never had goes there all the same.
///
/// A setting changed on one side only takes that side's value. One changed on both sides, to
/// different values, takes the one changed last, by the times kept with them; on a tie the
/// server's stands. Every device decides the same way, and the loser takes the winner's value, so
/// two of them can't go back and forth. `remote` is `Null` when the server has no document.
pub fn merge(base: &Value, local: &Map<String, Value>, touched: &Map<String, Value>, remote: &Value, now: i64) -> Merged {
    let mut document = match remote {
        Value::Object(_) => remote.clone(),
        _ => json!({ "schema": SCHEMA }),
    };
    if !document.get("schema").is_some_and(Value::is_i64) {
        document["schema"] = json!(SCHEMA);
    }
    for name in ["settings", "changed"] {
        if !document.get(name).is_some_and(Value::is_object) {
            document[name] = json!({});
        }
    }
    let (base_settings, remote_settings, remote_changed) = (part(base, "settings"), part(remote, "settings"), part(remote, "changed"));
    let mut apply = Map::new();
    let mut lost = Vec::new();
    let mut won = false;
    for (key, kind) in TRAVELS {
        let key = *key;
        let was = base_settings.and_then(|map| map.get(key));
        let theirs = remote_settings.and_then(|map| map.get(key));
        let ours = local.get(key).filter(|value| fits(*kind, value));
        let changed_here = ours.is_some() && ours != was && (touched.contains_key(key) || (was.is_none() && theirs.is_none()));
        let changed_there = theirs != was;
        let at = time(Some(touched), key);
        if changed_here && ours != theirs && (!changed_there || at > time(remote_changed, key)) {
            document["settings"][key] = ours.cloned().unwrap_or(Value::Null);
            document["changed"][key] = json!(if at > 0 { at } else { now });
            won = true;
        } else {
            if changed_here && ours != theirs {
                lost.push(key.to_string());
            }
            // What the server has stands, and comes here if it's of the right kind.
            if let Some(theirs) = theirs.filter(|value| fits(*kind, value))
                && Some(theirs) != ours
            {
                apply.insert(key.to_string(), theirs.clone());
            }
        }
    }
    let send = won || !remote.is_object();
    Merged { document, apply, lost, send }
}

// ---------- What's kept ----------

/// One document's side of things: the server's revision of it, the copy both agreed on, and when
/// each change not yet sent was made.
#[derive(Clone, Default)]
struct Doc {
    revision: u64,
    base: Value,
    touched: Map<String, Value>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Status {
    Off,
    Ready,
    Working,
    Offline,
    Refused,
    Broken,
    Newer,
    Full,
    Address,
    Locked,
}

impl Status {
    fn name(self) -> &'static str {
        match self {
            Status::Off => "off",
            Status::Ready => "ready",
            Status::Working => "working",
            Status::Offline => "offline",
            Status::Refused => "refused",
            Status::Broken => "broken",
            Status::Newer => "newer",
            Status::Full => "full",
            Status::Address => "address",
            Status::Locked => "locked",
        }
    }
}

struct Shared {
    server: String,
    /// The device's token, once it has been read: it never leaves the host, but to the server.
    token: String,
    doc: Doc,
    /// When it last went through.
    last: i64,
    status: Status,
    /// The travelling settings as last saved, to tell which have just changed.
    seen: Map<String, Value>,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
/// The settings as the interface began with them, its defaults for the ones never saved included.
static KNOWN: Mutex<Option<Map<String, Value>>> = Mutex::new(None);
/// Whether the window can be seen. Kept whether or not sync is on, since it can be set up, or
/// begin, while the window is already out of sight.
static VISIBLE: AtomicBool = AtomicBool::new(true);
static WORKER: OnceLock<Mutex<Sender<Ask>>> = OnceLock::new();

fn shared<T>(act: impl FnOnce(&mut Option<Shared>) -> T) -> T {
    let mut guard = SHARED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    act(&mut guard)
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

/// The document settings are kept in. A test copy can be given another, so tests never write the
/// one real installs use.
fn key() -> String {
    if host().is_some_and(Host::dev)
        && let Some(key) = std::env::var("DRIFT_SYNC_KEY").ok().filter(|key| plain_key(key))
    {
        return key;
    }
    "settings".into()
}

fn plain_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    !bytes.is_empty() && bytes.len() <= 64 && bytes[0].is_ascii_alphanumeric() && bytes.iter().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-' || *byte == b'_')
}

fn state_path() -> Option<PathBuf> {
    host().map(|host| host.data_dir().join("sync.json"))
}

/// Writes a file whole or not at all.
pub fn write(path: &Path, bytes: &[u8]) -> bool {
    let beside = path.with_extension("new");
    std::fs::write(&beside, bytes).is_ok() && std::fs::rename(&beside, path).is_ok()
}

/// Writes down what's kept, all but the token, which has a file of its own.
fn persist(shared: &Shared) {
    let key = key();
    let value = json!({
        "server": shared.server,
        "last": shared.last,
        "documents": { key: { "revision": shared.doc.revision, "base": shared.doc.base, "touched": shared.doc.touched } },
    });
    if let Some(path) = state_path() {
        write(&path, value.to_string().as_bytes());
    }
}

fn local_settings() -> Map<String, Value> {
    host().map(|host| travelling(&host.settings())).unwrap_or_default()
}

/// Reads what was kept, if sync has been set up here.
fn restore() -> Option<Shared> {
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(state_path()?).ok()?).ok()?;
    let server = kept.get("server").and_then(Value::as_str).filter(|server| usable(server).is_ok())?.to_string();
    let token = host()?.token();
    let doc = kept.get("documents").and_then(|documents| documents.get(key())).cloned().unwrap_or(Value::Null);
    Some(Shared {
        server,
        status: if token.is_some() { Status::Ready } else { Status::Locked },
        token: token.unwrap_or_default(),
        doc: Doc {
            revision: doc.get("revision").and_then(Value::as_u64).unwrap_or(0),
            base: doc.get("base").cloned().unwrap_or(Value::Null),
            touched: doc.get("touched").and_then(Value::as_object).cloned().unwrap_or_default(),
        },
        last: kept.get("last").and_then(Value::as_i64).unwrap_or(0),
        seen: local_settings(),
    })
}

/// Whether `server` is an address to sync with: https, or plain http to this PC only, since the
/// token goes with every request.
fn usable(server: &str) -> Result<String, &'static str> {
    let server = server.trim().trim_end_matches('/');
    let rest = server.strip_prefix("https://").or_else(|| server.strip_prefix("http://")).ok_or("bad")?;
    let host = rest.split('/').next().unwrap_or("");
    let name = if host.starts_with('[') { host.split(']').next().map(|name| format!("{name}]")).unwrap_or_default() } else { host.rsplit_once(':').map_or(host, |(name, _)| name).to_string() };
    if name.is_empty() || rest.contains(['?', '#', ' ', '@']) {
        return Err("bad");
    }
    if server.starts_with("http://") && !matches!(name.to_ascii_lowercase().as_str(), "localhost" | "127.0.0.1" | "[::1]") {
        return Err("insecure");
    }
    Ok(server.to_string())
}

/// A token as the server makes them: letters, digits, `-` and `_`.
fn plain_token(token: &str) -> bool {
    (16..=512).contains(&token.len()) && token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

// ---------- The worker ----------

enum Ask {
    /// Go through it in a while, or sooner if it was already due.
    Soon(Duration),
    /// The window came to the front.
    Front,
    /// The window came into sight.
    Seen,
}

/// Starts keeping settings in step, if it has been set up. A private window never does.
pub fn start() {
    if barred() {
        return;
    }
    let Some(restored) = restore() else { return };
    let locked = restored.status == Status::Locked;
    shared(|shared| *shared = Some(restored));
    if !locked {
        ask(Ask::Soon(Duration::from_secs(4)));
    }
}

fn worker() -> Option<std::sync::MutexGuard<'static, Sender<Ask>>> {
    WORKER
        .get_or_init(|| {
            let (sender, asks) = mpsc::channel();
            std::thread::spawn(move || run(asks));
            Mutex::new(sender)
        })
        .lock()
        .ok()
}

fn ask(what: Ask) {
    if shared(|shared| shared.as_ref().is_some_and(|shared| !shared.token.is_empty())) {
        if let Some(worker) = worker() {
            let _ = worker.send(what);
        }
    }
}

/// How long to wait before trying again, after `failures` tries in a row that couldn't get through.
fn backoff(failures: u32) -> Duration {
    const STEPS: [u64; 6] = [30, 60, 120, 300, 600, 1800];
    Duration::from_secs(STEPS[(failures.max(1) as usize - 1).min(STEPS.len() - 1)])
}

/// Waits for something to do, and does it: never more often than asked, and nothing at all while
/// the window can't be seen, but for what was changed just before.
fn run(asks: mpsc::Receiver<Ask>) {
    let mut due: Option<Instant> = None;
    let mut retrying = false;
    let mut failures = 0u32;
    let mut last: Option<Instant> = None;
    loop {
        let wait = due.map_or(Duration::from_secs(3600), |due| due.saturating_duration_since(Instant::now()));
        let sooner = |due: Option<Instant>, after: Duration| Some(due.map_or(Instant::now() + after, |due| due.min(Instant::now() + after)));
        match asks.recv_timeout(wait) {
            Ok(Ask::Soon(after)) => {
                due = sooner(due, after);
                retrying = false;
            }
            Ok(Ask::Front) => {
                if last.is_none_or(|last| last.elapsed() > Duration::from_secs(60)) {
                    due = sooner(due, Duration::from_secs(1));
                }
            }
            Ok(Ask::Seen) => {
                if retrying && due.is_none() {
                    due = sooner(due, Duration::from_secs(2));
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if due.is_none_or(|due| due > Instant::now()) {
                    continue;
                }
                due = None;
                // A try again after failing waits until the window is back in sight.
                if retrying && !VISIBLE.load(Ordering::Relaxed) {
                    continue;
                }
                last = Some(Instant::now());
                let (status, waiting) = once();
                retrying = false;
                if matches!(status, Status::Offline | Status::Broken) && waiting {
                    failures += 1;
                    retrying = true;
                    due = sooner(due, backoff(failures));
                } else if status == Status::Ready {
                    failures = 0;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

// ---------- One time through ----------

enum Reached {
    Got(Value, u64),
    Missing,
    Fault(Status),
}

fn address(server: &str) -> String {
    format!("{server}/v1/drift/documents/{}", key())
}

fn fetch(server: &str, token: &str) -> Reached {
    let headers = [("Authorization", format!("Bearer {token}")), ("Accept", "application/json".into())];
    let Some(host) = host() else { return Reached::Fault(Status::Offline) };
    match host.request("GET", &address(server), &headers, None, LARGEST * 2) {
        Err(_) => Reached::Fault(Status::Offline),
        Ok(reply) => match reply.status {
            200 => match (serde_json::from_slice::<Value>(&reply.body), reply.revision.trim().parse::<u64>()) {
                (Ok(document @ Value::Object(_)), Ok(revision)) if revision > 0 => Reached::Got(document, revision),
                _ => Reached::Fault(Status::Broken),
            },
            404 if reply.body.windows(18).any(|part| part == b"document_not_found") => Reached::Missing,
            other => Reached::Fault(fault(other)),
        },
    }
}

enum Sent {
    Done(u64),
    Stale,
    Fault(Status),
}

fn put(server: &str, token: &str, document: &Value, revision: u64) -> Sent {
    let body = document.to_string();
    if body.len() > LARGEST {
        return Sent::Fault(Status::Full);
    }
    let headers = [("Authorization", format!("Bearer {token}")), ("Content-Type", "application/json".into()), ("If-Sync-Revision", revision.to_string())];
    let Some(host) = host() else { return Sent::Fault(Status::Offline) };
    match host.request("PUT", &address(server), &headers, Some(body.as_bytes()), 64 * 1024) {
        Err(_) => Sent::Fault(Status::Offline),
        Ok(reply) => match reply.status {
            200 | 201 | 204 => reply.revision.trim().parse::<u64>().ok().filter(|revision| *revision > 0).map_or(Sent::Fault(Status::Broken), Sent::Done),
            412 => Sent::Stale,
            other => Sent::Fault(fault(other)),
        },
    }
}

fn fault(status: u32) -> Status {
    match status {
        401 | 403 => Status::Refused,
        404 => Status::Address,
        409 | 413 => Status::Full,
        // The server, or what's in front of it, isn't up just now.
        502..=504 | 521..=524 | 530 => Status::Offline,
        _ => Status::Broken,
    }
}

/// Goes through it once: sends this device's changes, takes the other side's, and puts the two
/// together when both have some. Answers with how it went, and whether changes still wait to go.
fn once() -> (Status, bool) {
    let Some((server, token, doc)) = shared(|shared| {
        let shared = shared.as_mut().filter(|shared| !shared.token.is_empty())?;
        shared.status = Status::Working;
        Some((shared.server.clone(), shared.token.clone(), shared.doc.clone()))
    }) else {
        return (Status::Off, false);
    };
    tell();
    let started = now();
    let local = local_settings();
    let result = go(&server, &token, doc, &local, started);
    let waiting = shared(|shared| {
        let Some(shared) = shared.as_mut() else { return false };
        // Turned off, or set up again, while it was going: what came of it isn't for this.
        if shared.server != server || shared.token != token {
            return false;
        }
        shared.status = result;
        if result == Status::Ready {
            shared.last = now();
        }
        persist(shared);
        merge(&shared.doc.base, &local_settings(), &shared.doc.touched, &shared.doc.base, now()).send
    });
    tell();
    (result, waiting)
}

/// Keeps what was agreed with the server, unless sync was turned off or set up again meanwhile.
fn agree(server: &str, revision: u64, base: &Value, lost: &[String], sent: bool, touched: &Map<String, Value>) {
    shared(|shared| {
        let Some(shared) = shared.as_mut().filter(|shared| shared.server == server) else { return };
        shared.doc.revision = revision;
        shared.doc.base = base.clone();
        // A change made while this was under way has another time than what was sent, and still waits.
        shared.doc.touched.retain(|key, at| touched.get(key) != Some(at) || !(sent || lost.contains(key)));
        persist(shared);
    });
}

fn go(server: &str, token: &str, doc: Doc, local: &Map<String, Value>, started: i64) -> Status {
    let mut local = local.clone();
    let mut base = doc.base.clone();
    let mut touched = doc.touched.clone();
    let mut revision = doc.revision;
    // What the server is thought to have: what was agreed, until it says otherwise.
    let mut remote = (revision > 0).then(|| base.clone());
    let mut fetched = false;
    // With changes of its own to send, this device sends them straight away, and only asks for
    // the server's copy if another device has written since.
    let pending = revision > 0 && merge(&base, &local, &touched, &base, started).send;
    if !pending {
        match fetch(server, token) {
            Reached::Got(document, at) => (remote, revision, fetched) = (Some(document), at, true),
            Reached::Missing => (remote, base, revision, fetched) = (None, Value::Null, 0, true),
            Reached::Fault(status) => return status,
        }
    }
    for _ in 0..TRIES {
        let them = remote.clone().unwrap_or(Value::Null);
        if them.get("schema").and_then(Value::as_i64).is_some_and(|schema| schema > SCHEMA) {
            return Status::Newer;
        }
        let merged = merge(&base, &local, &touched, &them, started);
        if fetched {
            // What the server has is agreed now; this device's changes that won still differ from
            // it, and those that lost are done with.
            agree(server, revision, &them, &merged.lost, false, &touched);
            for key in &merged.lost {
                touched.remove(key);
            }
            base = them.clone();
            apply(&local, &merged.apply);
            local.extend(merged.apply.clone());
        }
        if !merged.send {
            return Status::Ready;
        }
        match put(server, token, &merged.document, revision) {
            Sent::Done(at) => {
                agree(server, at, &merged.document, &[], true, &touched);
                return Status::Ready;
            }
            // Another device wrote first: its copy is fetched, and the two put together again.
            Sent::Stale => match fetch(server, token) {
                Reached::Got(document, at) => (remote, revision, fetched) = (Some(document), at, true),
                Reached::Missing => (remote, base, revision, fetched) = (None, Value::Null, 0, true),
                Reached::Fault(status) => return status,
            },
            Sent::Fault(status) => return status,
        }
    }
    // It lost the race every time: it goes again later.
    Status::Offline
}

/// Hands the settings that came from the server to the interface, which changes them as the
/// settings page would, but not one that was changed here meanwhile: `from` is what it was.
fn apply(local: &Map<String, Value>, apply: &Map<String, Value>) {
    if apply.is_empty() {
        return;
    }
    let values: Vec<Value> = apply.iter().map(|(key, to)| json!({ "key": key, "from": local.get(key).cloned().unwrap_or(Value::Null), "to": to })).collect();
    if let Some(host) = host() {
        host.emit(json!({ "e": "sync.apply", "values": values }));
    }
}

/// Tells the interface and Drift's own pages how it stands.
fn tell() {
    if let Some(host) = host() {
        host.tell(json!({ "e": "sync", "state": state() }));
    }
}

// ---------- From the rest of Drift ----------

/// The interface has started, with these settings.
pub fn known(settings: &Value) {
    if let Ok(mut known) = KNOWN.lock() {
        *known = Some(travelling(settings));
    }
}

/// Notes in `touched` which settings were just changed: those that differ between `seen`, as they
/// were, and `fresh`, as they are. `before` is what the interface began with, for a setting that had
/// never been saved: a default written down for the first time isn't a change. One that's back to
/// what was agreed has nothing left to send. Answers whether anything was noted.
fn note(seen: &Map<String, Value>, before: &Map<String, Value>, fresh: &Map<String, Value>, doc: &mut Doc, now: i64) -> bool {
    let mut noted = false;
    for (key, _) in TRAVELS {
        let is = fresh.get(*key);
        if is.is_none() || is == seen.get(*key).or_else(|| before.get(*key)) {
            continue;
        }
        if is == part(&doc.base, "settings").and_then(|settings| settings.get(*key)) {
            noted |= doc.touched.remove(*key).is_some();
        } else {
            // Later than the value it replaces, even if the clock that value was set by runs fast.
            let at = now.max(time(part(&doc.base, "changed"), key) + 1);
            doc.touched.insert(key.to_string(), json!(at));
            noted = true;
        }
    }
    noted
}

/// The settings were saved. Those that travel and changed are noted, with when, and go soon.
pub fn saved(settings: &Value) {
    let before = KNOWN.lock().ok().and_then(|known| known.clone()).unwrap_or_default();
    let noted = shared(|shared| {
        let Some(shared) = shared.as_mut() else { return false };
        let fresh = travelling(settings);
        let noted = note(&shared.seen, &before, &fresh, &mut shared.doc, now());
        shared.seen = fresh;
        if noted {
            persist(shared);
        }
        noted
    });
    if noted {
        ask(Ask::Soon(Duration::from_secs(3)));
    }
}

/// The window came to the front: what the other devices did may be worth a look.
pub fn front() {
    ask(Ask::Front);
}

/// The window came into sight, or went out of it.
pub fn seen(visible: bool) {
    VISIBLE.store(visible, Ordering::Relaxed);
    if visible {
        ask(Ask::Seen);
    }
}

/// How it stands, for the settings page. Never the token.
pub fn state() -> Value {
    if barred() {
        return json!({ "status": "off", "private": true });
    }
    shared(|shared| match shared.as_ref() {
        None => json!({ "status": "off" }),
        Some(shared) => {
            let waiting = merge(&shared.doc.base, &shared.seen, &shared.doc.touched, &shared.doc.base, 0).send && shared.doc.revision > 0;
            json!({ "status": shared.status.name(), "server": shared.server, "last": shared.last, "waiting": waiting || (shared.doc.revision == 0 && shared.last == 0) })
        }
    })
}

/// Sets sync up with `server` and this device's `token`, or gives it a new token. An empty token
/// keeps the one there is, for the same server.
pub fn connect(server: &str, token: &str) -> Value {
    if barred() {
        return json!({ "error": "private" });
    }
    let server = match usable(server) {
        Ok(server) => server,
        Err(why) => return json!({ "error": why }),
    };
    let token = token.trim();
    let same = shared(|shared| shared.as_ref().is_some_and(|shared| shared.server == server && !shared.token.is_empty()));
    if token.is_empty() && !same {
        return json!({ "error": "token" });
    }
    if !token.is_empty() {
        if !plain_token(token) {
            return json!({ "error": "token" });
        }
        if !host().is_some_and(|host| host.keep_token(token)) {
            return json!({ "error": "store" });
        }
    }
    shared(|shared| {
        let keep = shared.as_ref().filter(|kept| kept.server == server).map(|kept| (kept.doc.clone(), kept.last));
        let (doc, last) = keep.unwrap_or_default();
        let token = if token.is_empty() { shared.as_ref().map(|kept| kept.token.clone()).unwrap_or_default() } else { token.to_string() };
        let fresh = Shared { server: server.clone(), token, doc, last, status: Status::Ready, seen: local_settings() };
        persist(&fresh);
        *shared = Some(fresh);
    });
    ask(Ask::Soon(Duration::ZERO));
    tell();
    json!({ "ok": true })
}

/// Goes through it now.
pub fn now_please() {
    ask(Ask::Soon(Duration::ZERO));
}

/// Turns it off: forgets the token and what was agreed with the server. The settings stay as they are.
pub fn off() {
    shared(|shared| *shared = None);
    if let Some(host) = host() {
        host.forget_token();
    }
    if let Some(path) = state_path() {
        let _ = std::fs::remove_file(path);
    }
    tell();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(settings: Value, changed: Value) -> Value {
        json!({ "schema": 1, "settings": settings, "changed": changed })
    }

    fn map(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn only_listed_settings_travel() {
        let local = travelling(&json!({ "theme": "dark", "downloads": "C:\\x", "lockWith": "pin", "live": { "calendars": ["https://x"] }, "brandNew": 1, "gpu": false, "aiTools": true }));
        assert_eq!(local, map(json!({ "theme": "dark" })));
    }

    #[test]
    fn a_change_on_one_side_takes_that_side() {
        let base = doc(json!({ "theme": "dark", "suggest": true }), json!({}));
        let remote = doc(json!({ "theme": "light", "suggest": true }), json!({ "theme": 5 }));
        let local = map(json!({ "theme": "dark", "suggest": false }));
        let touched = map(json!({ "suggest": 7 }));
        let merged = merge(&base, &local, &touched, &remote, 9);
        assert_eq!(merged.document["settings"], json!({ "theme": "light", "suggest": false }));
        assert_eq!(merged.document["changed"]["suggest"], json!(7));
        assert_eq!(merged.apply, map(json!({ "theme": "light" })));
        assert!(merged.send && merged.lost.is_empty());
    }

    #[test]
    fn the_later_change_wins_and_both_sides_agree() {
        let base = doc(json!({ "theme": "dark" }), json!({}));
        // Changed here at 10, there at 20: theirs is later.
        let remote = doc(json!({ "theme": "light" }), json!({ "theme": 20 }));
        let merged = merge(&base, &map(json!({ "theme": "system" })), &map(json!({ "theme": 10 })), &remote, 30);
        assert_eq!(merged.document, remote);
        assert_eq!(merged.apply, map(json!({ "theme": "light" })));
        assert_eq!(merged.lost, vec!["theme".to_string()]);
        assert!(!merged.send);
        // Changed here at 25: ours is later, and the other device takes it.
        let merged = merge(&base, &map(json!({ "theme": "system" })), &map(json!({ "theme": 25 })), &remote, 30);
        assert_eq!(merged.document["settings"]["theme"], json!("system"));
        assert_eq!(merged.document["changed"]["theme"], json!(25));
        assert!(merged.send && merged.apply.is_empty());
        let there = merge(&remote, &map(json!({ "theme": "light" })), &Map::new(), &merged.document, 31);
        assert_eq!(there.apply, map(json!({ "theme": "system" })));
        assert!(!there.send);
    }

    #[test]
    fn a_tie_goes_to_the_server() {
        let base = doc(json!({ "theme": "dark" }), json!({}));
        let remote = doc(json!({ "theme": "light" }), json!({ "theme": 10 }));
        let merged = merge(&base, &map(json!({ "theme": "system" })), &map(json!({ "theme": 10 })), &remote, 30);
        assert_eq!(merged.document["settings"]["theme"], json!("light"));
    }

    #[test]
    fn the_same_change_on_both_sides_is_no_conflict() {
        let base = doc(json!({ "theme": "dark" }), json!({}));
        let remote = doc(json!({ "theme": "light" }), json!({ "theme": 50 }));
        let merged = merge(&base, &map(json!({ "theme": "light" })), &map(json!({ "theme": 99 })), &remote, 100);
        assert!(!merged.send && merged.apply.is_empty() && merged.lost.is_empty());
    }

    #[test]
    fn what_this_version_doesnt_know_is_kept() {
        let remote = json!({ "schema": 1, "settings": { "theme": "dark", "fromLater": [1, 2] }, "changed": { "fromLater": 3 }, "extra": "kept" });
        let merged = merge(&remote, &map(json!({ "theme": "light" })), &map(json!({ "theme": 4 })), &remote, 5);
        assert_eq!(merged.document["settings"]["fromLater"], json!([1, 2]));
        assert_eq!(merged.document["changed"]["fromLater"], json!(3));
        assert_eq!(merged.document["extra"], json!("kept"));
        assert_eq!(merged.document["settings"]["theme"], json!("light"));
    }

    #[test]
    fn the_wrong_kind_from_the_server_is_not_applied_or_fought_over() {
        let base = doc(json!({ "theme": "dark", "unload": 60 }), json!({}));
        let remote = doc(json!({ "theme": 12, "unload": "soon" }), json!({}));
        let local = map(json!({ "theme": "dark", "unload": 60 }));
        let merged = merge(&base, &local, &Map::new(), &remote, 1);
        assert!(merged.apply.is_empty());
        assert!(!merged.send);
        // Agreed on since, and not touched here: still not sent back over.
        let again = merge(&remote, &local, &Map::new(), &remote, 2);
        assert!(!again.send && again.apply.is_empty());
        // Nor is a value that came from there and was never put in place.
        let missed = doc(json!({ "theme": "light" }), json!({}));
        let late = merge(&missed, &map(json!({ "theme": "dark" })), &Map::new(), &missed, 2);
        assert!(!late.send);
        assert_eq!(late.apply, map(json!({ "theme": "light" })));
        // Changed here since: that is sent.
        let changed = merge(&remote, &map(json!({ "theme": "light", "unload": 60 })), &map(json!({ "theme": 3 })), &remote, 4);
        assert_eq!(changed.document["settings"]["theme"], json!("light"));
        assert_eq!(changed.document["settings"]["unload"], json!("soon"));
    }

    #[test]
    fn nothing_on_the_server_sends_everything() {
        let merged = merge(&Value::Null, &map(json!({ "theme": "dark", "suggest": false })), &Map::new(), &Value::Null, 42);
        assert!(merged.send);
        assert_eq!(merged.document["schema"], json!(1));
        assert_eq!(merged.document["settings"], json!({ "theme": "dark", "suggest": false }));
        assert_eq!(merged.document["changed"], json!({ "theme": 42, "suggest": 42 }));
    }

    #[test]
    fn joining_takes_the_servers_and_adds_what_it_lacks() {
        let remote = doc(json!({ "theme": "light" }), json!({ "theme": 5 }));
        let merged = merge(&Value::Null, &map(json!({ "theme": "dark", "vimKeys": true })), &Map::new(), &remote, 9);
        assert_eq!(merged.apply, map(json!({ "theme": "light" })));
        assert_eq!(merged.document["settings"], json!({ "theme": "light", "vimKeys": true }));
        assert!(merged.send);
    }

    #[test]
    fn only_real_changes_are_noted() {
        let mut kept = Doc { revision: 1, base: doc(json!({ "theme": "dark", "vimKeys": true, "swipe": false }), json!({ "theme": 900 })), touched: Map::new() };
        // `swipe` is a default being written down for the first time.
        let seen = map(json!({ "theme": "dark" }));
        let before = map(json!({ "theme": "dark", "swipe": true }));
        assert!(!note(&seen, &before, &map(json!({ "theme": "dark", "swipe": true })), &mut kept, 10));
        // A change is later than what it replaces, whatever the clock says.
        assert!(note(&seen, &before, &map(json!({ "theme": "light", "swipe": true })), &mut kept, 10));
        assert_eq!(kept.touched, map(json!({ "theme": 901 })));
        // Back to what was agreed: nothing to send.
        assert!(note(&map(json!({ "theme": "light" })), &before, &map(json!({ "theme": "dark" })), &mut kept, 11));
        assert!(kept.touched.is_empty());
    }

    #[test]
    fn a_setting_missing_here_takes_the_servers() {
        let remote = doc(json!({ "vimKeys": true }), json!({}));
        let merged = merge(&remote, &Map::new(), &Map::new(), &remote, 1);
        assert_eq!(merged.apply, map(json!({ "vimKeys": true })));
        assert!(!merged.send);
    }

    #[test]
    fn addresses_and_tokens() {
        assert_eq!(usable("https://sync.example.org/").unwrap(), "https://sync.example.org");
        assert!(usable("http://127.0.0.1:8787").is_ok());
        assert_eq!(usable("http://sync.example.org"), Err("insecure"));
        assert!(usable("sync.example.org").is_err());
        assert!(usable("https://user@sync.example.org").is_err());
        assert!(plain_token("abcdefghijklmnopqrstuvwxyz_-0123456789ABCDE"));
        assert!(!plain_token("has space in it, which isn't one"));
        assert!(!plain_token("short"));
        assert!(plain_key("settings-test") && !plain_key("Settings") && !plain_key("-x"));
    }

    #[test]
    fn retries_wait_longer_each_time() {
        assert_eq!(backoff(1), Duration::from_secs(30));
        assert!(backoff(3) > backoff(2));
        assert_eq!(backoff(40), Duration::from_secs(1800));
    }
}
