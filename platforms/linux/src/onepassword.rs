//! Filling sign-ins from 1Password.
//!
//! WebKit can't run 1Password's extension, so Drift asks the 1Password app itself, the way
//! 1Password's own SDK does: through a small library the app installs, which passes messages to it.
//! The app asks the person before it lets Drift in, and asks again once it has been locked or left
//! alone. Drift ships none of 1Password's code, and keeps no password: one is asked for when it's
//! about to be filled, goes to the page, and is dropped.
//!
//! What may go where is decided here, from the address the engine says the page has. The interface
//! learns titles and user names, to offer a choice, and never a password. A website learns nothing
//! until it's filled.

use crate::app::{self, Target, app, elsewhere, emit};
use crate::stage::Sheet;
use crate::{log, util, view};
use gtk::{gio, glib};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use webkit::prelude::*;

/// Where the app keeps its library, as 1Password's SDK has it.
const PLACES: &[&str] = &["/usr/bin/1password/libop_sdk_ipc_client.so", "/opt/1Password/libop_sdk_ipc_client.so", "/snap/bin/1password/libop_sdk_ipc_client.so"];
/// The version of the SDK whose messages these are.
const SPOKEN: &str = "0050001";
/// How long the list of what there is, which has no passwords in it, is good for.
const FRESH: Duration = Duration::from_secs(300);
/// How long after filling a user name the password on the next page is taken to go with it.
const NEXT_STEP: Duration = Duration::from_secs(300);
/// The most sign-ins offered for one site.
const MOST: usize = 30;

// ---------------------------------------------------------------------------------------------
// Which sign-in goes with which page
// ---------------------------------------------------------------------------------------------

/// Where a page is, or where a sign-in is for.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    secure: bool,
    host: String,
    /// The port, if the address names one.
    port: Option<u16>,
}

impl Place {
    fn of(address: &str) -> Option<Self> {
        let address = address.trim();
        // People write down "example.com" as often as the whole address.
        let whole = if address.contains("://") { address.to_string() } else { format!("https://{address}") };
        let parts = glib::Uri::parse(&whole, glib::UriFlags::PARSE_RELAXED).ok()?;
        let secure = match parts.scheme().as_str() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let host = glib::hostname_to_ascii(parts.host()?.trim_end_matches('.'))?.to_ascii_lowercase();
        let port = u16::try_from(parts.port()).ok().filter(|port| *port != if secure { 443 } else { 80 });
        (!host.is_empty()).then_some(Self { secure, host, port })
    }

    /// As a page's script knows it: `https://example.com:8080`.
    fn origin(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        format!("{}://{host}{}", if self.secure { "https" } else { "http" }, self.port.map(|port| format!(":{port}")).unwrap_or_default())
    }

    /// The part of the host that somebody registered: `example.co.uk`, and `me.github.io`, since
    /// anyone can have a name beside it. It's read from the public suffix list the system keeps.
    /// A machine on the home network, or a bare address, has none.
    fn registered(&self) -> Option<String> {
        let host = CString::new(self.host.as_str()).ok()?;
        let mut error = std::ptr::null_mut();
        // The crate's own function may only be called on the window's thread. The library's has no
        // such rule.
        unsafe {
            let base = soup::ffi::soup_tld_get_base_domain(host.as_ptr(), &mut error);
            if !error.is_null() {
                glib::ffi::g_error_free(error);
                return None;
            }
            // It points into `host`, so it's copied before that goes.
            (!base.is_null()).then(|| CStr::from_ptr(base).to_string_lossy().into_owned())
        }
    }
}

/// Where on the web 1Password may fill a sign-in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reach {
    Site,
    Host,
}

/// How a sign-in stands to a page.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
enum Fit {
    No,
    /// It's for this site, but was saved for its secure version, and this isn't that.
    Insecure,
    Site,
    Host,
}

fn fits(saved: &str, reach: Reach, page: &Place) -> Fit {
    let Some(place) = Place::of(saved) else { return Fit::No };
    let same = place.host == page.host;
    let fit = if same && (place.port.is_none() || place.port == page.port) {
        Fit::Host
    } else if !same && reach == Reach::Site && place.registered().is_some_and(|site| page.registered() == Some(site)) {
        Fit::Site
    } else {
        return Fit::No;
    };
    // A password for a secure site is never put where anyone on the way could read it.
    if place.secure && !page.secure { Fit::Insecure } else { fit }
}

/// A sign-in as the list has it: no user name, and no password.
#[derive(Clone, Debug)]
struct Entry {
    vault: String,
    item: String,
    title: String,
    sites: Vec<(String, Reach)>,
}

impl Entry {
    fn read(vault: &str, item: &Value) -> Option<Self> {
        let text = |value: &Value, name: &str| value.get(name).and_then(Value::as_str).unwrap_or("").to_string();
        if !matches!(text(item, "category").as_str(), "Login" | "Password") || text(item, "state") == "archived" {
            return None;
        }
        let sites = item.get("websites").and_then(Value::as_array).into_iter().flatten();
        let sites: Vec<(String, Reach)> = sites
            .filter_map(|site| {
                let reach = match text(site, "autofillBehavior").as_str() {
                    "AnywhereOnWebsite" => Reach::Site,
                    "ExactDomain" => Reach::Host,
                    _ => return None,
                };
                Some((text(site, "url"), reach))
            })
            .collect();
        (!sites.is_empty()).then(|| Self { vault: vault.to_string(), item: text(item, "id"), title: text(item, "title"), sites })
    }

    fn fit(&self, page: &Place) -> Fit {
        self.sites.iter().map(|(site, reach)| fits(site, *reach, page)).fold(Fit::No, |best, fit| if fit > best { fit } else { best })
    }
}

/// What goes in the page.
#[derive(Default)]
struct Secret {
    user: String,
    password: String,
    code: String,
}

impl Secret {
    fn read(item: &Value) -> Self {
        let fields: Vec<&Value> = item.get("fields").and_then(Value::as_array).into_iter().flatten().collect();
        let word = |field: &Value, name: &str| field.get(name).and_then(Value::as_str).unwrap_or("").to_string();
        let named = |id: &str| fields.iter().find(|field| word(field, "id") == id).map(|field| word(field, "value")).filter(|value| !value.is_empty());
        let code = fields.iter().filter(|field| word(field, "fieldType") == "Totp").find_map(|field| field.pointer("/details/content/code").and_then(Value::as_str));
        Self { user: named("username").unwrap_or_default(), password: named("password").unwrap_or_default(), code: code.unwrap_or_default().to_string() }
    }
}

// ---------------------------------------------------------------------------------------------
// Talking to the app
// ---------------------------------------------------------------------------------------------

/// Why nothing came of asking.
#[derive(Clone, Debug, PartialEq)]
enum Trouble {
    /// The app isn't installed.
    Missing,
    /// It isn't running, or its setting that lets other apps in is off.
    Closed,
    /// It has been locked, or left alone for too long: Drift has to ask to be let in again.
    Expired,
    /// Something it said, in its own words.
    Said(String),
}

impl Trouble {
    fn tell(&self) -> Value {
        match self {
            Self::Missing => json!({ "state": "missing" }),
            Self::Closed => json!({ "state": "closed" }),
            Self::Expired => json!({ "state": "refused", "said": "" }),
            Self::Said(words) => json!({ "state": "refused", "said": words.chars().take(200).collect::<String>() }),
        }
    }
}

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}
const RTLD_NOW: c_int = 2;

type Send_ = unsafe extern "C" fn(*const u8, usize, *mut *mut u8, *mut usize, *mut usize) -> i32;
type Free = unsafe extern "C" fn(*mut u8, usize, usize);

/// The app's library, once it's loaded.
#[derive(Clone, Copy)]
struct Line {
    send: Send_,
    free: Free,
}

/// Whether only the system could have put a file where it is: it and every folder above it belong
/// to the administrator, and nobody else can write there.
fn trusted(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    path.ancestors().all(|part| std::fs::metadata(part).is_ok_and(|about| about.uid() == 0 && about.mode() & 0o022 == 0))
}

/// The library, if the app is installed. A test may bring a stand-in, and only when it keeps its
/// files apart from the real ones.
fn library() -> Option<PathBuf> {
    if util::apart()
        && let Some(path) = std::env::var_os("DRIFT_1PASSWORD")
    {
        return Some(PathBuf::from(path));
    }
    PLACES.iter().filter_map(|place| Path::new(place).canonicalize().ok()).find(|path| {
        let fine = trusted(path);
        if !fine {
            log!("1password: {} could be changed by others, so it isn't used", path.display());
        }
        fine
    })
}

impl Line {
    fn open() -> Result<Self, Trouble> {
        let path = library().ok_or(Trouble::Missing)?;
        let name = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| Trouble::Missing)?;
        // It stays loaded for as long as Drift runs, so what's found in it stays good.
        unsafe {
            let library = dlopen(name.as_ptr(), RTLD_NOW);
            if library.is_null() {
                log!("1password: {} wouldn't load", path.display());
                return Err(Trouble::Missing);
            }
            let (send, free) = (dlsym(library, c"op_sdk_ipc_send_message".as_ptr()), dlsym(library, c"op_sdk_ipc_free_response".as_ptr()));
            if send.is_null() || free.is_null() {
                log!("1password: {} isn't what it should be", path.display());
                return Err(Trouble::Missing);
            }
            Ok(Self { send: std::mem::transmute::<*mut c_void, Send_>(send), free: std::mem::transmute::<*mut c_void, Free>(free) })
        }
    }

    /// Says one thing and waits for the answer, which may be as long as it takes a person to
    /// approve it.
    fn say(self, kind: &str, account: &str, payload: &Value) -> Result<Value, Trouble> {
        let message = json!({ "kind": kind, "account_name": account, "payload": glib::base64_encode(payload.to_string().as_bytes()).as_str() }).to_string();
        let (mut out, mut length, mut room) = (std::ptr::null_mut(), 0, 0);
        let answer = unsafe {
            let code = (self.send)(message.as_ptr(), message.len(), &mut out, &mut length, &mut room);
            let answer = if out.is_null() { Vec::new() } else { std::slice::from_raw_parts(out, length).to_vec() };
            if !out.is_null() {
                (self.free)(out, length, room);
            }
            match code {
                0 => answer,
                -2 | -5 => return Err(Trouble::Closed),
                code => return Err(Trouble::Said(format!("Its library failed with {code}."))),
            }
        };
        understood(&answer)
    }
}

/// What an answer comes to: `{ success, payload }`, the payload being JSON in a list of bytes.
fn understood(answer: &[u8]) -> Result<Value, Trouble> {
    let strange = || Trouble::Said("It gave an answer Drift doesn’t understand.".into());
    let answer: Value = serde_json::from_slice(answer).map_err(|_| strange())?;
    let bytes: Vec<u8> = answer.get("payload").and_then(Value::as_array).into_iter().flatten().filter_map(|byte| byte.as_u64().and_then(|byte| u8::try_from(byte).ok())).collect();
    if answer.get("success").and_then(Value::as_bool) == Some(true) {
        return if bytes.is_empty() { Ok(Value::Null) } else { serde_json::from_slice(&bytes).map_err(|_| strange()) };
    }
    let said = String::from_utf8_lossy(&bytes).into_owned();
    let error: Value = serde_json::from_str(&said).unwrap_or(Value::Null);
    let word = |name: &str| error.get(name).and_then(Value::as_str);
    Err(match word("name") {
        Some("DesktopSessionExpired") => Trouble::Expired,
        _ => Trouble::Said(word("message").or(error.as_str()).map_or(said, str::to_string)),
    })
}

/// Drift's side of the line. One thing is asked at a time.
struct Vaults {
    line: Option<Line>,
    /// The account Drift was let in to, and the number it was given there.
    client: Option<(String, Value)>,
    list: Option<(Instant, Vec<Entry>)>,
}

static VAULTS: Mutex<Vaults> = Mutex::new(Vaults { line: None, client: None, list: None });

impl Vaults {
    fn line(&mut self) -> Result<Line, Trouble> {
        if self.line.is_none() {
            self.line = Some(Line::open()?);
        }
        self.line.ok_or(Trouble::Missing)
    }

    fn client(&mut self, account: &str) -> Result<Value, Trouble> {
        if let Some((whose, number)) = &self.client
            && whose == account
        {
            return Ok(number.clone());
        }
        let line = self.line()?;
        self.forget();
        let about = json!({
            "programmingLanguage": "Rust",
            "sdkVersion": SPOKEN,
            "integrationName": "Drift",
            "integrationVersion": env!("CARGO_PKG_VERSION"),
            "requestLibraryName": "reqwest",
            "requestLibraryVersion": "0.11.24",
            "os": "linux",
            "osVersion": "0.0.0",
            "architecture": std::env::consts::ARCH,
        });
        let number = line.say("init_client", account, &about)?;
        self.client = Some((account.to_string(), number.clone()));
        Ok(number)
    }

    /// Asks for one thing. A session that has run out is begun again, once.
    fn ask(&mut self, account: &str, name: &str, with: Value) -> Result<Value, Trouble> {
        for again in [false, true] {
            let number = self.client(account)?;
            let line = self.line()?;
            match line.say("invoke", account, &json!({ "invocation": { "clientId": number, "parameters": { "name": name, "parameters": with } } })) {
                Err(Trouble::Expired) if !again => self.client = None,
                Err(trouble) => {
                    // Whatever went wrong, the next try starts from the beginning.
                    self.client = None;
                    return Err(trouble);
                }
                fine => return fine,
            }
        }
        Err(Trouble::Expired)
    }

    fn vaults(&mut self, account: &str) -> Result<Vec<String>, Trouble> {
        let all = self.ask(account, "VaultsList", json!({ "params": null }))?;
        Ok(all.as_array().into_iter().flatten().filter_map(|vault| vault.get("id").and_then(Value::as_str)).map(str::to_string).collect())
    }

    /// Every sign-in that has a website. What was heard before `since` is asked for again.
    fn list(&mut self, account: &str, since: Duration) -> Result<Vec<Entry>, Trouble> {
        self.client(account)?;
        if let Some((heard, list)) = &self.list
            && heard.elapsed() < since
        {
            return Ok(list.clone());
        }
        let mut list = Vec::new();
        let (mut heard, mut trouble) = (false, None);
        for vault in self.vaults(account)? {
            match self.ask(account, "ItemsList", json!({ "vault_id": vault, "filters": [] })) {
                Ok(items) => {
                    heard = true;
                    list.extend(items.as_array().into_iter().flatten().filter_map(|item| Entry::read(&vault, item)));
                }
                // A vault that can't be read doesn't take the others with it.
                Err(Trouble::Said(words)) => trouble = Some(Trouble::Said(words)),
                Err(trouble) => return Err(trouble),
            }
        }
        if let Some(trouble) = trouble.filter(|_| !heard) {
            return Err(trouble);
        }
        self.list = Some((Instant::now(), list.clone()));
        Ok(list)
    }

    /// The sign-ins for a page, the closest first, or none, and whether there would have been some
    /// had the page been secure.
    fn matching(&mut self, account: &str, page: &Place) -> Result<(Vec<Entry>, bool), Trouble> {
        let mut insecure = false;
        // One that isn't in the list may have been added a moment ago.
        for since in [FRESH, Duration::from_secs(3)] {
            let mut found: Vec<(Fit, Entry)> = self.list(account, since)?.into_iter().map(|entry| (entry.fit(page), entry)).filter(|(fit, _)| *fit != Fit::No).collect();
            insecure = found.iter().any(|(fit, _)| *fit == Fit::Insecure);
            found.retain(|(fit, _)| *fit > Fit::Insecure);
            if !found.is_empty() {
                found.sort_by(|(a, one), (b, other)| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal).then_with(|| one.title.to_lowercase().cmp(&other.title.to_lowercase())));
                found.truncate(MOST);
                return Ok((found.into_iter().map(|(_, entry)| entry).collect(), false));
            }
        }
        Ok((Vec::new(), insecure))
    }

    fn secret(&mut self, account: &str, entry: &Entry) -> Result<Secret, Trouble> {
        let item = self.ask(account, "ItemsGet", json!({ "vault_id": entry.vault, "item_id": entry.item }))?;
        Ok(Secret::read(&item))
    }

    /// The user names that go with some sign-ins, which the list doesn't have.
    fn names(&mut self, account: &str, entries: &[Entry]) -> Result<Vec<String>, Trouble> {
        let mut names: HashMap<String, String> = HashMap::new();
        let mut vaults: Vec<&str> = entries.iter().map(|entry| entry.vault.as_str()).collect();
        vaults.sort_unstable();
        vaults.dedup();
        for vault in vaults {
            let ids: Vec<&str> = entries.iter().filter(|entry| entry.vault == vault).map(|entry| entry.item.as_str()).collect();
            let all = self.ask(account, "ItemsGetAll", json!({ "vault_id": vault, "item_ids": ids }))?;
            for item in all.get("individualResponses").and_then(Value::as_array).into_iter().flatten().filter_map(|each| each.get("content")) {
                if let Some(id) = item.get("id").and_then(Value::as_str) {
                    names.insert(id.to_string(), Secret::read(item).user);
                }
            }
        }
        Ok(entries.iter().map(|entry| names.remove(&entry.item).unwrap_or_default()).collect())
    }

    fn forget(&mut self) {
        (self.client, self.list) = (None, None);
    }
}

/// Does `work` with the line to 1Password, off the window's thread. While something is being asked
/// already, such as whether Drift may come in, there's no answer but that.
fn with_vaults<T: Send + 'static>(work: impl FnOnce(&mut Vaults) -> T + Send + 'static, answer: impl FnOnce(Option<T>) + 'static) {
    elsewhere(
        move || match VAULTS.try_lock() {
            Ok(mut vaults) => Some(work(&mut vaults)),
            Err(std::sync::TryLockError::Poisoned(broken)) => {
                let mut vaults = broken.into_inner();
                vaults.forget();
                Some(work(&mut vaults))
            }
            Err(std::sync::TryLockError::WouldBlock) => None,
        },
        answer,
    );
}

// ---------------------------------------------------------------------------------------------
// What the interface asks for
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct State {
    /// Whether pages have the script that says where a sign-in box is.
    on: bool,
    /// What was last filled in each tab, for a sign-in that takes a page for each step.
    last: HashMap<String, (Instant, String)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

/// The account Drift was set up with, or nothing.
fn account() -> String {
    app(|app| app.settings.get("onePassword").and_then(Value::as_str).unwrap_or("").trim().to_string())
}

/// Whether filling is set up.
pub fn on() -> bool {
    !account().is_empty()
}

const FIND: &str = include_str!("pass.js");

fn watch_script() -> String {
    format!("(() => {{\n{FIND}\n{}\n}})();", include_str!("pass_watch.js"))
}

/// Readies a page that was just made.
pub fn made(id: &str) {
    let wanted = on();
    state(|state| state.on = wanted);
    // An AI tool's tab is never filled in.
    if wanted && !crate::agents::owns(id) {
        view::put_script(id, "pass", Some(watch_script()));
    }
}

/// An AI tool's tab has become the owner's.
pub fn given(id: &str) {
    made(id);
    if let Some(sheet) = app::sheet(id).filter(|_| on() && !view::is_own(&Target::Page(id.to_string()))) {
        view::run(&sheet, &watch_script(), Some(view::WORLD), |_| {});
    }
}

/// Follows the settings, in every page there is.
pub fn apply() {
    let wanted = on();
    if state(|state| std::mem::replace(&mut state.on, wanted)) == wanted {
        return;
    }
    let pages: Vec<(String, Sheet)> = app(|app| app.views.iter().map(|(id, view)| (id.clone(), view.sheet.clone())).collect());
    for (id, sheet) in pages.into_iter().filter(|(id, _)| !crate::agents::owns(id)) {
        view::put_script(&id, "pass", wanted.then(watch_script));
        if wanted && !view::is_own(&Target::Page(id)) {
            view::run(&sheet, &watch_script(), Some(view::WORLD), |_| {});
        }
    }
    if !wanted {
        state(|state| state.last.clear());
        // Drift was let in for as long as the setting was on.
        with_vaults(Vaults::forget, |_| {});
    }
}

pub fn closed(id: &str) {
    state(|state| state.last.remove(id));
}

/// Hears from the script in a page where the sign-in box is, in the page's own units.
pub fn heard(id: &str, message: &str) {
    // What an AI tool does in a page brings nothing up over it.
    if !on() || message.len() > 400 || crate::agents::owns(id) || crate::agents::busy(id) {
        return;
    }
    let Some(sheet) = app::sheet(id) else { return };
    let Ok(message) = serde_json::from_str::<Value>(message) else { return };
    let side = |name: &str| message.get(name).and_then(Value::as_f64).filter(|side| side.is_finite()).map(|side| side * sheet.zoom_level());
    let place = side("x").zip(side("y")).zip(side("w").zip(side("h")));
    emit(match place {
        Some(((x, y), (w, h))) => json!({ "e": "pass", "id": id, "x": x, "y": y, "w": w, "h": h }),
        None => json!({ "e": "pass", "id": id, "gone": true }),
    });
}

/// Asks 1Password to let Drift in to an account, and says what came of it.
pub fn connect(account: &str, answer: impl FnOnce(Value) + 'static) {
    let account = account.trim().to_string();
    if account.is_empty() {
        return answer(json!({ "state": "unset" }));
    }
    let work = move |vaults: &mut Vaults| {
        vaults.forget();
        vaults.vaults(&account)
    };
    with_vaults(work, |came| {
        answer(match came {
            None => json!({ "state": "busy" }),
            Some(Ok(vaults)) => json!({ "state": "in", "vaults": vaults.len() }),
            Some(Err(trouble)) => trouble.tell(),
        });
    });
}

/// What came of asking for a sign-in.
enum Found {
    None { insecure: bool },
    One(Entry, Secret),
    Several(Vec<(Entry, String)>),
}

/// Runs a script in Drift's own world in a page. The `values` are handed to it beside its code, so
/// nothing in them can be taken for code.
fn act(sheet: &Sheet, script: &str, values: &[(&str, &str)], answer: impl FnOnce(Value) + 'static) {
    let given = glib::VariantDict::new(None);
    for (name, value) in values {
        given.insert(name, *value);
    }
    sheet.call_async_javascript_function(&format!("{FIND}\n{script}"), Some(&given.end()), Some(view::WORLD), None, gio::Cancellable::NONE, move |result| {
        answer(match result {
            Ok(value) => value.to_json(0).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null),
            Err(error) => {
                log!("1password: {error}");
                Value::Null
            }
        });
    });
}

/// Fills the sign-in form in a page: with the sign-in `chosen`, or else the only one there is. If
/// there are several, it answers with them instead.
pub fn fill(id: &str, chosen: Option<String>, answer: impl FnOnce(Value) + 'static) {
    let account = account();
    if account.is_empty() {
        return answer(json!({ "state": "unset" }));
    }
    let nothing = json!({ "state": "nobox" });
    // A tool could send on what's filled in, though it can't read it.
    if crate::agents::uses(id) {
        return answer(json!({ "state": "tool" }));
    }
    let Some(sheet) = app::sheet(id) else { return answer(nothing) };
    let address = view::address(&sheet);
    let Some(page) = address.contains("://").then(|| Place::of(&address)).flatten() else { return answer(nothing) };
    let id = id.to_string();
    // There has to be something to fill before anyone is asked to approve it.
    act(&sheet, "const found = form(); return { user: !!found.user, password: !!found.password, code: !!found.code };", &[], move |boxes| {
        let has = |name: &str| boxes.get(name).and_then(Value::as_bool).unwrap_or(false);
        if !has("user") && !has("password") && !has("code") {
            return answer(nothing);
        }
        // With no box for a user name, this is the next step of a sign-in that had one.
        let chosen = chosen.or_else(|| if has("user") { None } else { state(|state| state.last.get(&id).filter(|(when, _)| when.elapsed() < NEXT_STEP).map(|(_, item)| item.clone())) });
        let at = page.clone();
        let work = move |vaults: &mut Vaults| -> Result<Found, Trouble> {
            let (mut entries, insecure) = vaults.matching(&account, &at)?;
            // What was chosen has to be for this page too, wherever the choice came from.
            if let Some(place) = chosen.and_then(|chosen| entries.iter().position(|entry| entry.item == chosen)) {
                entries = vec![entries.swap_remove(place)];
            }
            Ok(match entries.len() {
                0 => Found::None { insecure },
                1 => {
                    let entry = entries.remove(0);
                    let secret = vaults.secret(&account, &entry)?;
                    Found::One(entry, secret)
                }
                _ => {
                    let names = vaults.names(&account, &entries)?;
                    Found::Several(entries.into_iter().zip(names).collect())
                }
            })
        };
        with_vaults(work, move |came| {
            let (entry, secret) = match came {
                None => return answer(json!({ "state": "busy" })),
                Some(Err(trouble)) => {
                    log!("1password: {trouble:?}");
                    return answer(trouble.tell());
                }
                Some(Ok(Found::None { insecure })) => return answer(json!({ "state": if insecure { "insecure" } else { "none" }, "host": page.host })),
                Some(Ok(Found::Several(all))) => {
                    let all: Vec<Value> = all.iter().map(|(entry, name)| json!({ "item": entry.item, "title": entry.title, "name": name })).collect();
                    return answer(json!({ "state": "choose", "items": all }));
                }
                Some(Ok(Found::One(entry, secret))) => (entry, secret),
            };
            // The page may have gone while 1Password was asking. The script looks again as it
            // fills, since only that can't be overtaken.
            if crate::agents::uses(&id) {
                return answer(json!({ "state": "tool" }));
            }
            let Some(sheet) = app::sheet(&id).filter(|sheet| Place::of(&view::address(sheet)).as_ref() == Some(&page)) else {
                return answer(json!({ "state": "moved" }));
            };
            // Whoever has gone to another tab meanwhile stays there.
            if app(|app| app.panes.iter().any(|pane| pane.id == id)) {
                app::focus(Target::Page(id.clone()));
            }
            let origin = page.origin();
            act(&sheet, include_str!("pass_fill.js"), &[("origin", &origin), ("user", &secret.user), ("password", &secret.password), ("code", &secret.code)], move |did| {
                let did_it = |name: &str| did.get(name).and_then(Value::as_bool).unwrap_or(false);
                if did.is_null() || did_it("moved") {
                    return answer(json!({ "state": "moved" }));
                }
                let filled: Vec<&str> = ["user", "password", "code"].into_iter().filter(|name| did_it(name)).collect();
                if !filled.is_empty() {
                    state(|state| state.last.insert(id, (Instant::now(), entry.item)));
                }
                answer(json!({ "state": if filled.is_empty() { "empty" } else { "filled" }, "filled": filled, "title": entry.title }));
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(saved: &str, reach: Reach, page: &str) -> Fit {
        fits(saved, reach, &Place::of(page).unwrap())
    }

    #[test]
    fn a_sign_in_goes_only_where_it_belongs() {
        let site = |saved, page| fit(saved, Reach::Site, page);
        assert_eq!(site("https://example.com/login", "https://example.com/"), Fit::Host);
        assert_eq!(site("example.com", "https://www.example.com/a?b#c"), Fit::Site);
        assert_eq!(site("https://accounts.example.co.uk", "https://shop.example.co.uk"), Fit::Site);
        assert_eq!(site("https://EXAMPLE.com.", "https://example.com"), Fit::Host);
        for (saved, page) in [
            ("https://example.com", "https://example.com.evil.net/"),
            ("https://example.com", "https://notexample.com/"),
            ("https://example.com", "https://evil.net/example.com"),
            ("https://example.com", "https://example.com@evil.net/"),
            ("https://one.co.uk", "https://two.co.uk/"),
            ("https://one.github.io", "https://two.github.io/"),
            ("https://one.myshopify.com", "https://two.myshopify.com/"),
            ("http://192.0.2.10", "http://192.0.2.11/"),
            ("http://nas", "http://router/"),
            ("", "https://example.com/"),
            ("https://", "https://example.com/"),
            ("app://example.com", "https://example.com/"),
        ] {
            assert_eq!(site(saved, page), Fit::No, "{saved} on {page}");
        }
    }

    #[test]
    fn an_exact_one_stays_on_its_host() {
        assert_eq!(fit("https://a.example.com", Reach::Host, "https://a.example.com/x"), Fit::Host);
        assert_eq!(fit("https://a.example.com", Reach::Host, "https://b.example.com/x"), Fit::No);
        assert_eq!(fit("https://example.com", Reach::Host, "https://a.example.com/x"), Fit::No);
    }

    #[test]
    fn a_secure_one_is_kept_off_a_plain_page() {
        assert_eq!(fit("https://example.com", Reach::Site, "http://example.com/"), Fit::Insecure);
        assert_eq!(fit("example.com", Reach::Site, "http://www.example.com/"), Fit::Insecure);
        assert_eq!(fit("http://example.com", Reach::Site, "http://example.com/"), Fit::Host);
        assert_eq!(fit("http://example.com", Reach::Site, "https://example.com/"), Fit::Host);
    }

    #[test]
    fn ports_count_when_they_are_given() {
        assert_eq!(fit("http://localhost:8123", Reach::Site, "http://localhost:8123/"), Fit::Host);
        assert_eq!(fit("http://localhost:8123", Reach::Site, "http://localhost:9000/"), Fit::No);
        assert_eq!(fit("http://localhost", Reach::Site, "http://localhost:9000/"), Fit::Host);
        assert_eq!(fit("https://example.com:443", Reach::Site, "https://example.com/"), Fit::Host);
    }

    #[test]
    fn origins_are_spelled_as_a_page_spells_them() {
        for (address, origin) in [("https://Example.com:443/a", "https://example.com"), ("http://[::1]:8080/", "http://[::1]:8080"), ("https://b\u{fc}cher.de/", "https://xn--bcher-kva.de")] {
            assert_eq!(Place::of(address).unwrap().origin(), origin);
        }
        assert!(Place::of("file:///srv/page.html").is_none() && Place::of("drift://app/pages/settings.html").is_none() && Place::of("about:blank").is_none());
    }

    #[test]
    fn the_list_leaves_out_what_is_not_for_a_page() {
        let item = |category: &str, state: &str, how: &str| Entry::read("v", &json!({ "id": "i", "title": "T", "category": category, "state": state, "websites": [{ "url": "https://example.com", "label": "website", "autofillBehavior": how }] }));
        assert!(item("Login", "active", "AnywhereOnWebsite").is_some());
        assert!(item("Login", "archived", "AnywhereOnWebsite").is_none());
        assert!(item("Login", "active", "Never").is_none());
        assert!(item("SecureNote", "active", "AnywhereOnWebsite").is_none());
    }

    #[test]
    fn a_secret_is_read_from_its_fields() {
        let secret = Secret::read(&json!({ "fields": [
            { "id": "username", "fieldType": "Text", "value": "someone" },
            { "id": "password", "fieldType": "Concealed", "value": "p\"w" },
            { "id": "TOTP_1", "fieldType": "Totp", "value": "otpauth://totp/x", "details": { "type": "Otp", "content": { "code": "123456" } } },
        ] }));
        assert_eq!((secret.user.as_str(), secret.password.as_str(), secret.code.as_str()), ("someone", "p\"w", "123456"));
    }

    #[test]
    fn answers_are_understood() {
        let answer = |success: bool, said: &str| understood(json!({ "success": success, "payload": said.as_bytes() }).to_string().as_bytes());
        assert_eq!(answer(true, "[1]"), Ok(json!([1])));
        assert_eq!(answer(false, r#"{"name":"DesktopSessionExpired","message":"x"}"#), Err(Trouble::Expired));
        assert_eq!(answer(false, r#"{"name":"Other","message":"No."}"#), Err(Trouble::Said("No.".into())));
        assert_eq!(answer(false, "plain words"), Err(Trouble::Said("plain words".into())));
        assert!(understood(b"nonsense").is_err());
    }

    #[test]
    fn a_library_others_could_change_is_not_trusted() {
        assert!(trusted(&Path::new("/usr/bin/env").canonicalize().unwrap()));
        assert!(!trusted(&std::env::current_exe().unwrap()));
        assert!(!trusted(Path::new("/tmp")));
    }
}
