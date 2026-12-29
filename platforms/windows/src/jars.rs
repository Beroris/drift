//! Separate sign-ins: a browser profile of its own for each workspace that asks for one.
//!
//! Every page belongs to a jar. Nearly all are in the one the interface itself is in, which has no
//! name here (an empty string) and is made exactly as it always was, so a workspace without
//! sign-ins of its own costs nothing. The others are profiles beside it in the same engine: their
//! own cookies, storage and cache, in the same browser process.
//!
//! Extensions belong to a profile too. What's installed in the shared one is loaded, from the same
//! folders, into each of the others as it opens, and before its first page goes anywhere, so an
//! ad blocker is there from the start. With its last page closed, a jar's helper page goes too and
//! the engine lets the profile go.

use crate::app::{self, Target, app, later};
use crate::util::{self, wide};
use crate::view::{self, flag, text};
use crate::{ext, log};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, PCWSTR};

/// What every jar's name starts with, so its folder can be told from the engine's own.
const PREFIX: &str = "space-";
/// What the engine puts before that in the folder's own name.
const FOLDER: &str = "WV2Profile_";

#[derive(Default)]
struct State {
    /// The jar each page is in, for those that aren't in the shared one.
    of: HashMap<String, String>,
    /// The jars that have had their settings and extensions seen to since they were opened.
    ready: HashSet<String>,
    /// What's held back until a jar has been seen to: its first pages going somewhere.
    waiting: HashMap<String, Vec<Task>>,
    /// The jars whose helper page is up, and what's held back until another's is.
    helped: HashSet<String>,
    asking: HashMap<String, Vec<Task>>,
    /// While the shared jar's extensions are loaded again: what waits for that.
    held: Option<Vec<Task>>,
    /// Where the pages that wait for their extensions are to go.
    going: HashMap<String, Going>,
}

type Task = Box<dyn FnOnce()>;
/// Where a page that hasn't gone anywhere yet is to go.
pub type Going = Rc<RefCell<String>>;

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

/// Drift is ending: see [`crate::app::ending`].
pub fn ending() {
    // Let go of outside `state`, as what's waiting may look at it on its way out.
    let held = state(std::mem::take);
    drop(held);
}

/// A name the engine takes, and that can't lead out of the profiles' folder.
fn valid(jar: &str) -> bool {
    jar.strip_prefix(PREFIX).is_some_and(|rest| !rest.is_empty() && rest.len() <= 40 && rest.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()))
}

/// Says which jar a page that's about to be made belongs in.
pub fn put(id: &str, jar: &str) {
    state(|state| if valid(jar) { state.of.insert(id.to_string(), jar.to_string()) } else { state.of.remove(id) });
}

/// The jar a page is in: empty for the shared one.
pub fn of(id: &str) -> String {
    state(|state| state.of.get(id).cloned()).unwrap_or_default()
}

/// A jar's name as the interface has it.
pub fn plain(jar: &str) -> &str {
    jar.strip_prefix(PREFIX).unwrap_or(jar)
}

/// The name of a jar's helper page.
pub fn bridge(jar: &str) -> String {
    if jar.is_empty() { ext::BRIDGE.to_string() } else { format!("{}:{jar}", ext::BRIDGE) }
}

/// What to make a page with so that it's in its jar. None for the shared one, or if the engine
/// is too old to have any other.
pub fn options(environment: &ICoreWebView2Environment3, jar: &str) -> Option<(ICoreWebView2Environment10, ICoreWebView2ControllerOptions)> {
    if jar.is_empty() {
        return None;
    }
    unsafe {
        let environment = environment.cast::<ICoreWebView2Environment10>().ok()?;
        let options = environment.CreateCoreWebView2ControllerOptions().ok()?;
        options.SetProfileName(PCWSTR(wide(jar).as_ptr())).ok()?;
        Some((environment, options))
    }
}

/// A page has been closed. When it was the last of its jar, the jar's helper page goes as well.
pub fn left(id: &str) {
    let jar = state(|state| {
        state.going.remove(id);
        state.of.remove(id)
    })
    .unwrap_or_default();
    if jar.is_empty() {
        return;
    }
    later(move || {
        let helper = bridge(&jar);
        if state(|state| state.of.iter().any(|(id, other)| *other == jar && *id != helper)) {
            return;
        }
        state(|state| {
            state.ready.remove(&jar);
            state.helped.remove(&jar);
        });
        if state(|state| state.of.contains_key(&helper)) {
            view::close(&helper);
        }
    });
}

fn profile_of(webview: &ICoreWebView2) -> Option<ICoreWebView2Profile> {
    unsafe { webview.cast::<ICoreWebView2_13>().ok()?.Profile().ok() }
}

/// The profile a page is in, as whichever of its interfaces is asked for.
pub fn profile<T: Interface>(of: &Target) -> Option<T> {
    let webview = app(|app| app.view(of).map(|view| view.webview.clone()))?;
    profile_of(&webview)?.cast().ok()
}

/// The profile of every jar that's open, by name, without the shared one.
pub fn open() -> Vec<(String, ICoreWebView2Profile)> {
    let names = state(|state| state.of.clone());
    let mut found: HashMap<String, ICoreWebView2> = HashMap::new();
    app(|app| {
        for (id, jar) in names {
            if let Some(view) = app.views.get(&id) {
                found.entry(jar).or_insert_with(|| view.webview.clone());
            }
        }
    });
    found.into_iter().filter_map(|(jar, webview)| Some((jar, profile_of(&webview)?))).collect()
}

/// Keeps every page from going anywhere until [`release`].
pub fn hold() {
    state(|state| {
        state.held.get_or_insert_default();
    });
}

/// The shared jar's extensions are as they should be. False if nothing was held any more.
pub fn release() -> bool {
    let Some(held) = state(|state| state.held.take()) else { return false };
    for then in held {
        then();
    }
    true
}

/// Sends a page to an address once its jar has its extensions. One that's sent somewhere else while it
/// waits only goes there.
pub fn visit(id: &str, jar: &str, webview: &ICoreWebView2, address: String) {
    match state(|state| state.going.get(id).cloned()) {
        Some(going) => *going.borrow_mut() = address,
        None => depart(id, jar, webview, bound(id, address)),
    }
}

/// Says where a page will go when it [`depart`]s, unless [`visit`] says otherwise before then.
pub fn bound(id: &str, address: String) -> Going {
    let going = Rc::new(RefCell::new(address));
    state(|state| state.going.insert(id.to_string(), going.clone()));
    going
}

pub fn depart(id: &str, jar: &str, webview: &ICoreWebView2, going: Going) {
    if state(|state| state.held.is_some()) {
        let (id, jar, page) = (id.to_string(), jar.to_string(), webview.clone());
        let then = move || {
            // One closed meanwhile goes nowhere, and doesn't see to a jar either.
            if still(&id, &going) {
                depart(&id, &jar, &page, going);
            }
        };
        return state(|state| state.held.get_or_insert_default().push(Box::new(then)));
    }
    let (id, page) = (id.to_string(), webview.clone());
    enter(jar, webview, move || {
        if still(&id, &going) {
            state(|state| state.going.remove(&id));
        }
        let address = going.take();
        unsafe {
            let _ = page.Navigate(PCWSTR(wide(&address).as_ptr()));
        }
    });
}

/// Whether a page is still the one that was to go there: it may be closed, and its name another's.
fn still(id: &str, going: &Going) -> bool {
    state(|state| state.going.get(id).is_some_and(|now| Rc::ptr_eq(now, going)))
}

/// Sees to a jar the first time one of its pages is made: its settings, and its extensions. `then`
/// runs once the page may go somewhere, which is at once for the shared jar and for one that has
/// been seen to.
fn enter(jar: &str, webview: &ICoreWebView2, then: impl FnOnce() + 'static) {
    if jar.is_empty() || state(|state| state.ready.contains(jar)) {
        return then();
    }
    let Some(profile) = profile_of(webview) else { return then() };
    let first = state(|state| {
        let waiting = state.waiting.entry(jar.to_string()).or_default();
        waiting.push(Box::new(then));
        waiting.len() == 1
    });
    if !first {
        return;
    }
    view::apply_profile_to(&profile);
    let jar = jar.to_string();
    let started = std::time::Instant::now();
    // Its pages aren't kept waiting for long, whatever becomes of the extensions.
    let (late, over) = (jar.clone(), Rc::new(Cell::new(false)));
    let passed = over.clone();
    let limit = app::after(ext::HOLD_LIMIT, move || {
        passed.set(true);
        log!("jar {late}: not ready after {} ms, its pages go on without", ext::HOLD_LIMIT);
        ready(&late);
    });
    stock(&jar.clone(), &profile, ext::outdated(&jar), move || {
        log!("jar {jar}: ready after {} ms", started.elapsed().as_millis());
        // Once it has run, its number may be another timer's.
        if !over.get() {
            app::call_off(limit);
        }
        ready(&jar);
    });
}

/// Lets a jar's pages go.
fn ready(jar: &str) {
    let waiting = state(|state| {
        // With its last page closed meanwhile, it's seen to again the next time it opens.
        if state.of.values().any(|other| other == jar) {
            state.ready.insert(jar.to_string());
        }
        state.waiting.remove(jar)
    });
    for then in waiting.into_iter().flatten() {
        then();
    }
}

/// Runs `then` once a jar's helper page is up. Extensions ask that page which page is in front,
/// and it's their pop-ups that need to know, so a jar only has one from the first time a pop-up
/// is opened in it.
pub fn helped(jar: &str, then: impl FnOnce() + 'static) {
    if jar.is_empty() || state(|state| state.helped.contains(jar)) {
        return then();
    }
    let first = state(|state| {
        let asking = state.asking.entry(jar.to_string()).or_default();
        asking.push(Box::new(then));
        asking.len() == 1
    });
    if !first {
        return;
    }
    let name = bridge(jar);
    put(&name, jar);
    view::create(Target::Page(name), Some(format!("chrome-extension://{}/bridge.html", ext::HELPER)), None);
    // One that never comes up holds the pop-up back no longer than this.
    let jar = jar.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(2));
        crate::app::from_worker(move || go(&jar));
    });
}

fn go(jar: &str) {
    for then in state(|state| state.asking.remove(jar)).into_iter().flatten() {
        then();
    }
}

/// A jar's helper page says it's up.
pub fn bridge_up(view: &str) {
    let jar = of(view);
    if !jar.is_empty() {
        state(|state| state.helped.insert(jar.clone()));
        ext::tell_front();
        go(&jar);
    }
}

/// The helper pages that are up, besides the shared jar's.
pub fn bridges() -> Vec<ICoreWebView2> {
    let names: Vec<String> = state(|state| state.helped.iter().map(|jar| bridge(jar)).collect());
    app(|app| names.iter().filter_map(|name| app.views.get(name)).map(|view| view.webview.clone()).collect())
}

/// Runs `then` once it has been let go of by everything that holds it.
pub struct Last(Cell<Option<Task>>);

impl Last {
    pub fn new(then: impl FnOnce() + 'static) -> Rc<Last> {
        Rc::new(Last(Cell::new(Some(Box::new(then)))))
    }
}

impl Drop for Last {
    fn drop(&mut self) {
        if let Some(then) = self.0.take() {
            then();
        }
    }
}

/// Gives a jar the extensions the shared one has: adds what's missing, turns on and off what
/// differs, takes out what's gone. `again` are those whose files have been replaced.
fn stock(jar: &str, profile: &ICoreWebView2Profile, again: Vec<String>, then: impl FnOnce() + 'static) {
    let last = Last::new(then);
    let Ok(profile) = profile.cast::<ICoreWebView2Profile7>() else { return };
    let jar = jar.to_string();
    ext::each(move |shared| {
        let wanted: Vec<(String, bool)> = shared.iter().map(|each| unsafe { (text(|value| each.Id(value)), flag(|value| each.IsEnabled(value))) }).collect();
        let into = profile.clone();
        ext::each_in(&profile, move |has| {
            let mut missing = Vec::new();
            for (id, on) in &wanted {
                let found = has.iter().find(|each| unsafe { text(|value| each.Id(value)) } == *id);
                match found {
                    Some(each) if !again.contains(id) => unsafe {
                        if flag(|value| each.IsEnabled(value)) != *on {
                            turn(each, *on, last.clone());
                        }
                    },
                    _ => missing.push((id.clone(), *on)),
                }
            }
            for each in &has {
                let id = unsafe { text(|value| each.Id(value)) };
                // The shared one always has Drift's helper: a list without any is a list that
                // couldn't be had.
                if !wanted.is_empty() && !wanted.iter().any(|(wanted, _)| *wanted == id) {
                    let last = last.clone();
                    unsafe {
                        let _ = each.Remove(&BrowserExtensionRemoveCompletedHandler::create(Box::new(move |_| {
                            let _ = &last;
                            Ok(())
                        })));
                    }
                }
            }
            for (id, on) in missing {
                let folder = if id == ext::HELPER { ext::folder().join("helper") } else { ext::folder().join(&id) };
                if !folder.is_dir() {
                    continue;
                }
                let (last, jar, now) = (last.clone(), jar.clone(), ext::stamp(&id));
                let added = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |result, extension| {
                    match extension.filter(|_| result.is_ok()) {
                        Some(extension) => {
                            ext::loaded_as(&jar, &id, now.clone());
                            if !on {
                                turn(&extension, false, last.clone());
                            }
                        }
                        None => log!("extensions: couldn't add {id} to a workspace: {result:?}"),
                    }
                    Ok(())
                }));
                unsafe {
                    let _ = into.AddBrowserExtension(PCWSTR(wide(&folder.to_string_lossy()).as_ptr()), &added);
                }
            }
        });
    });
}

fn turn(extension: &ICoreWebView2BrowserExtension, on: bool, last: Rc<Last>) {
    unsafe {
        let _ = extension.Enable(
            on,
            &BrowserExtensionEnableCompletedHandler::create(Box::new(move |_| {
                let _ = &last;
                Ok(())
            })),
        );
    }
}

/// The shared jar's extensions have changed: the ones open now follow. The rest do as they open.
pub fn restock(again: Vec<String>) {
    for (jar, profile) in open() {
        stock(&jar, &profile, again.clone(), || {});
    }
}

/// Every jar there is, open or not, from the folders the engine keeps them in.
fn known() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(util::profile_dir().join("EBWebView")) else { return Vec::new() };
    entries.flatten().filter(|entry| entry.path().is_dir()).filter_map(|entry| entry.file_name().to_string_lossy().strip_prefix(FOLDER).map(str::to_string)).filter(|name| valid(name)).collect()
}

/// Has `act` done with a jar's profile, opening the jar for it if it's shut. `act` is given what
/// to call when it's finished, and that closes the jar again.
fn with(jar: String, act: impl FnOnce(Option<ICoreWebView2Profile>, Box<dyn FnOnce()>) + 'static) {
    let found = open().into_iter().find(|(name, _)| *name == jar);
    if let Some((_, profile)) = found {
        return act(Some(profile), Box::new(|| {}));
    }
    let name = format!("~jar:{jar}");
    put(&name, &jar);
    let shut = name.clone();
    view::create(
        Target::Page(name),
        None,
        Some(Box::new(move |webview| {
            let profile = webview.and_then(profile_of);
            later(move || act(profile, Box::new(move || later(move || view::close(&shut)))));
        })),
    );
}

/// What each jar's profile is given to do, and what to say when it has.
type Each = Rc<dyn Fn(&ICoreWebView2Profile, Box<dyn FnOnce(bool)>)>;

/// Does something with every jar but the shared one, one after another, then says whether it all
/// went well.
pub fn everywhere(act: Each, done: Box<dyn FnOnce(bool)>) {
    fn next(mut rest: Vec<String>, act: Each, well: bool, done: Box<dyn FnOnce(bool)>) {
        let Some(jar) = rest.pop() else { return done(well) };
        with(jar, move |profile, shut| {
            let Some(profile) = profile else {
                shut();
                return next(rest, act, false, done);
            };
            let doing = act.clone();
            doing(
                &profile,
                Box::new(move |worked| {
                    shut();
                    next(rest, act, well && worked, done);
                }),
            );
        });
    }
    next(known(), act, true, done);
}

/// Deletes a jar and everything in it, for a workspace that's been deleted.
pub fn remove(jar: String, answer: impl FnOnce(Value) + 'static) {
    if !valid(&jar) || !known().contains(&jar) {
        return answer(json!(true));
    }
    // Its pages first: deleting a profile would take their views away from under them.
    let pages: Vec<String> = state(|state| state.of.iter().filter(|(_, other)| **other == jar).map(|(id, _)| id.clone()).collect());
    for id in pages {
        view::close(&id);
    }
    view::retire_all(Some(&jar));
    // Their leaving is seen to first, so it isn't taken for this view's.
    later(move || {
        with(jar.clone(), move |profile, shut| {
            let deleted = profile.and_then(|profile| profile.cast::<ICoreWebView2Profile8>().ok()).is_some_and(|profile| unsafe { profile.Delete().is_ok() });
            log!("jar {jar}: deleted {deleted}");
            shut();
            answer(json!(deleted));
        })
    });
}
