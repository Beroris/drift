//! Things done to the page in front when they're asked for: hiding parts of a site and making it
//! dark or light, pictures of the page, and the files the translator needs.
//!
//! None of it touches a page until it's used. What runs in a page runs in a script world of its
//! own, which the page's scripts can't see into, and is put there through the engine's developer
//! tools protocol.

use crate::app::{Parcel, Target, app, emit, from_worker, in_time};
use crate::util::{self, wide};
use crate::view::{self, text};
use crate::{bridge, ext, log, net, png};
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use webview2_com::{CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler};
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2DevToolsProtocolEventReceiver};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::Com::*;
use windows::core::{Interface, PCWSTR};

/// The world Drift's own scripts run in.
const WORLD: &str = "drift";

/// Whoever is waiting for an answer.
type Answer = Box<dyn FnOnce(Value)>;

#[derive(Default)]
struct State {
    /// What's been changed about each site, by its name, once it has been read from disk.
    boosts: Option<Map<String, Value>>,
    /// The tabs that have something of a site's put in them.
    marked: HashMap<String, Mark>,
    /// The picture last taken: a PNG, and its size. `shots` is the number in its address.
    shot: Option<(Arc<Vec<u8>>, u32, u32)>,
    shots: u32,
    /// How many times a picture has been let go, which also calls off one still being taken.
    dropped: u32,
    /// Questions about a text's language, waiting on the helper extension.
    asked: HashMap<u64, Answer>,
    questions: u64,
}

#[derive(Default)]
struct Mark {
    /// Which view this is about: a tab that's unloaded and opened again gets a new one.
    view: usize,
    /// What's hidden in the documents it loads and whether they're turned over, and the engine's
    /// name for the script that does both.
    hidden: String,
    turned: bool,
    script: String,
    look: Look,
    /// It has set off for a new page, and hasn't got there.
    going: bool,
}

/// How a site is to look.
#[derive(Clone, Copy, Default, PartialEq)]
enum Look {
    /// As it comes.
    #[default]
    Own,
    /// Dark: its own dark side if it has one, and the engine's darkening if not.
    Dark,
    /// Light, by its own light side.
    Light,
    /// Light, though it has no light side: it's kept dark and its colours are turned over.
    Turned,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

/// Drift is ending: see [`crate::app::ending`].
pub fn ending() {
    // Let go of outside `state`, as what's waiting may look at it on its way out.
    let held = (state(std::mem::take), CASTS.with(|casts| casts.take()));
    drop(held);
}

/// Calls the engine's developer tools protocol.
fn call(webview: &ICoreWebView2, method: &str, parameters: &Value, then: impl FnOnce(Result<Value, String>) + 'static) {
    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, answer| {
        then(match result {
            Ok(()) => serde_json::from_str(&answer).map_err(|error| error.to_string()),
            Err(error) => Err(error.message()),
        });
        Ok(())
    }));
    unsafe {
        if let Err(error) = webview.CallDevToolsProtocolMethod(PCWSTR(wide(method).as_ptr()), PCWSTR(wide(&parameters.to_string()).as_ptr()), &done) {
            log!("{method} failed: {error:?}");
        }
    }
}

/// Calls the engine's developer tools protocol on the page `id`. No answer comes for a page that
/// has gone.
pub fn tool(id: &str, method: &str, parameters: &Value, then: impl FnOnce(Result<Value, String>) + 'static) {
    crate::rest::wake(id);
    match view::webview(id) {
        Some(webview) => call(&webview, method, parameters, then),
        None => then(Err("gone".to_string())),
    }
}

/// Runs `code` in Drift's own world in a page's main frame, and answers with what it comes to,
/// once that's known: `{ value }` or `{ error }`. A page that's left meanwhile is an error.
pub fn run(id: &str, code: String, answer: impl FnOnce(Value) + 'static) {
    run_in(id, WORLD, code, answer);
}

/// Does what [`run`] does, in the script world named `world`.
pub fn run_in(id: &str, world: &'static str, code: String, answer: impl FnOnce(Value) + 'static) {
    evaluate(id, world, code, true, answer);
}

/// Asks the function that `code` comes to about what the engine has at a point of the page, in whole CSS
/// pixels from its top left: what a click there would press, however the frames around it are moved,
/// turned or zoomed. If it can't be told, the answer is no.
pub fn ask_at(id: &str, world: &'static str, code: String, (across, down): (i64, i64), answer: impl FnOnce(bool) + 'static) {
    let page = id.to_string();
    evaluate(id, world, code, false, move |found| {
        let (Some(asked), context) = (found["object"].as_str().map(str::to_string), found["context"].clone()) else { return answer(false) };
        let held = page.clone();
        tool(&page, "DOM.getNodeForLocation", &json!({ "x": across, "y": down }), move |there| {
            let node = there.map(|there| there["backendNodeId"].clone()).unwrap_or_default();
            let page = held.clone();
            tool(&held, "DOM.resolveNode", &json!({ "backendNodeId": node, "executionContextId": context }), move |there| {
                let there = there.map(|there| there["object"]["objectId"].clone()).unwrap_or_default();
                if there.is_null() {
                    tool(&page, "Runtime.releaseObject", &json!({ "objectId": asked }), |_| {});
                    return answer(false);
                }
                let ask = json!({ "objectId": asked, "functionDeclaration": "function (there) { return this(there); }", "arguments": [{ "objectId": there }], "returnByValue": true });
                tool(&page, "Runtime.callFunctionOn", &ask, move |said| {
                    answer(said.is_ok_and(|said| said["result"]["value"] == json!(true)));
                });
                for held in [json!(asked), there] {
                    tool(&page, "Runtime.releaseObject", &json!({ "objectId": held }), |_| {});
                }
            });
        });
    });
}

/// Gives the function that `code` comes to all the elements of these kinds that the engine has in the page and
/// the frames that share its process, closed shadow roots included, or null if it can't be sure of having all,
/// or not within `limit` milliseconds. With them come the closed shadow roots themselves. Answers as [`run_in`]
/// does, with what the function gives. A kind is the end of an element's name, and there may be others among them.
pub fn ask_about(id: &str, world: &'static str, code: String, kinds: &'static [&'static str], limit: u64, answer: impl FnOnce(Value) + 'static) {
    let page = id.to_string();
    evaluate(id, world, code, false, move |found| {
        let Some(asked) = found["object"].as_str().map(str::to_string) else {
            return answer(if found.get("error").is_some() { found } else { json!({ "error": "failed" }) });
        };
        let held = page.clone();
        let given = in_time(limit, None, move |elements: Option<Vec<Value>>| {
            let mut given = vec![json!({ "value": elements.is_some() })];
            given.extend(elements.iter().flatten().map(|element| json!({ "objectId": element })));
            let ask = json!({ "objectId": asked, "functionDeclaration": "function (sure, ...found) { return this(sure ? found : null); }", "arguments": given, "returnByValue": true });
            tool(&held, "Runtime.callFunctionOn", &ask, move |said| {
                answer(match said {
                    Err(error) => json!({ "error": error }),
                    Ok(said) if said.get("exceptionDetails").is_some() => json!({ "error": "failed" }),
                    Ok(mut said) => json!({ "value": said["result"]["value"].take() }),
                });
            });
            for held_there in elements.into_iter().flatten().chain([json!(asked)]) {
                tool(&held, "Runtime.releaseObject", &json!({ "objectId": held_there }), |_| {});
            }
        });
        let until = Instant::now() + Duration::from_millis(limit);
        Hunt { page, kinds, context: found["context"].clone(), until, seen: Vec::new(), nodes: Vec::new(), names: Vec::new(), then: Box::new(given) }.start();
    });
}

/// The most elements [`ask_about`] gives. A page can have any number, and each is asked for by itself.
const MOST_FOUND: usize = 300;

type Found = Box<dyn FnOnce(Option<Vec<Value>>)>;

/// A search of a page for the elements of some kinds, for [`ask_about`]: `then` gets the engine's names for them
/// in the script world `context`. It gets none if anything goes wrong on the way, such as the page being left,
/// another call like this one coming in between, or others being there at the end than at the start.
struct Hunt {
    page: String,
    kinds: &'static [&'static str],
    context: Value,
    until: Instant,
    /// What there was of each kind, words that say the same included.
    seen: Vec<Vec<Value>>,
    nodes: Vec<Value>,
    names: Vec<Value>,
    then: Found,
}

impl Hunt {
    fn start(self) {
        // The engine only searches a page it has been asked for, and keeps a note of what it found until it's
        // told to stop.
        self.ask("DOM.getDocument", json!({ "depth": 0 }), |hunt, _| hunt.search(0, false));
    }

    fn ask(self, method: &str, parameters: Value, next: impl FnOnce(Self, Value) + 'static) {
        if Instant::now() > self.until {
            return self.finish(false);
        }
        let page = self.page.clone();
        tool(&page, method, &parameters, move |answer| match answer {
            Ok(answer) => next(self, answer),
            Err(_) => self.finish(false),
        });
    }

    fn finish(self, sure: bool) {
        tool(&self.page, "DOM.disable", &json!({}), |_| {});
        // Too late, nobody is waiting for them.
        if sure && Instant::now() <= self.until {
            return (self.then)(Some(self.names));
        }
        for name in &self.names {
            tool(&self.page, "Runtime.releaseObject", &json!({ "objectId": name }), |_| {});
        }
        (self.then)(None);
    }

    /// Searches for the kinds from the `nth` on: first to find them, and `again` to see that it's still the same.
    fn search(self, nth: usize, again: bool) {
        let Some(kind) = self.kinds.get(nth) else { return if again { self.seal() } else { self.name() } };
        // Written so, it's looked for at the end of elements' names, in every shadow root: one can have a prefix,
        // such as `x:iframe`. It also finds words that say the same, which whoever asked has to leave out.
        self.ask("DOM.performSearch", json!({ "query": format!("{kind}>") }), move |hunt, found| {
            match found["resultCount"].as_u64().map(|count| count as usize) {
                Some(0) => hunt.found(nth, again, Vec::new()),
                Some(count) if count <= MOST_FOUND => {
                    hunt.ask("DOM.getSearchResults", json!({ "searchId": found["searchId"], "fromIndex": 0, "toIndex": count }), move |hunt, mut found| {
                        let nodes = found["nodeIds"].as_array_mut().map(std::mem::take).unwrap_or_default();
                        if nodes.len() == count { hunt.found(nth, again, nodes) } else { hunt.finish(false) }
                    });
                }
                _ => hunt.finish(false),
            }
        });
    }

    fn found(mut self, nth: usize, again: bool, nodes: Vec<Value>) {
        // The engine's numbers for them stay the same, and aren't used again.
        if again && self.seen[nth] != nodes {
            return self.finish(false);
        }
        if !again {
            self.nodes.extend(nodes.iter().cloned());
            self.seen.push(nodes);
            if self.nodes.len() > MOST_FOUND {
                return self.finish(false);
            }
        }
        self.search(nth + 1, again);
    }

    /// Finds the closed shadow roots, which no search does: one can have nothing in it but words. It comes last, as
    /// the engine's numbers are others after it. Asked for as a list, since as a tree a page can be deeper than
    /// what reads it goes.
    fn seal(self) {
        self.ask("DOM.getFlattenedDocument", json!({ "depth": -1, "pierce": true }), |mut hunt, found| {
            let Some(nodes) = found["nodes"].as_array() else { return hunt.finish(false) };
            sealed(nodes, &mut hunt.nodes);
            if hunt.nodes.len() > MOST_FOUND {
                return hunt.finish(false);
            }
            hunt.name_by("backendNodeId", |hunt| hunt.finish(true));
        });
    }

    /// Has the engine name what was found, one after the other.
    fn name(self) {
        self.name_by("nodeId", |hunt| hunt.search(0, true));
    }

    fn name_by(mut self, number: &'static str, then: fn(Self)) {
        let Some(node) = self.nodes.pop() else { return then(self) };
        let context = self.context.clone();
        self.ask("DOM.resolveNode", json!({ number: node, "executionContextId": context }), move |mut hunt, mut found| {
            // The engine gives nothing for one in another site's frame, which is no matter: that frame is one itself.
            match found["object"]["objectId"].take() {
                Value::Null if found["object"]["subtype"] != "null" => return hunt.finish(false),
                Value::Null => {}
                name => hunt.names.push(name),
            }
            hunt.name_by(number, then);
        });
    }
}

/// Adds the engine's lasting numbers for the closed shadow roots among `nodes`, and in what each has with it.
fn sealed(nodes: &[Value], found: &mut Vec<Value>) {
    for node in nodes.iter().filter(|node| !node.is_null()) {
        if node["shadowRootType"] == "closed" {
            found.push(node["backendNodeId"].clone());
        }
        for inner in ["shadowRoots", "children"] {
            sealed(node[inner].as_array().map_or(&[], Vec::as_slice), found);
        }
        sealed(std::slice::from_ref(&node["contentDocument"]), found);
    }
}

/// Runs `code` in a world, and answers with what it comes to: its `value`, or with `whole` not asked
/// for, the engine's name for the `object` it is and the `context` it's in.
fn evaluate(id: &str, world: &'static str, code: String, whole: bool, answer: impl FnOnce(Value) + 'static) {
    let Some(webview) = view::webview(id) else { return answer(json!({ "error": "gone" })) };
    crate::rest::wake(id);
    let page = webview.clone();
    call(&webview, "Page.getFrameTree", &json!({}), move |tree| {
        let Ok(tree) = tree else { return answer(json!({ "error": "no frame" })) };
        let frame = tree["frameTree"]["frame"]["id"].clone();
        let inside = page.clone();
        // The world keeps its name and what's in it, so asking again gives the same one.
        call(&page, "Page.createIsolatedWorld", &json!({ "frameId": frame, "worldName": world }), move |made| {
            let context = match made {
                Ok(made) => made["executionContextId"].clone(),
                Err(error) => return answer(json!({ "error": error })),
            };
            let within = context.clone();
            call(&inside, "Runtime.evaluate", &json!({ "contextId": context, "expression": code, "awaitPromise": true, "returnByValue": whole }), move |result| {
                answer(match result {
                    Err(error) => json!({ "error": error }),
                    Ok(result) if result.get("exceptionDetails").is_some() => {
                        let thrown = &result["exceptionDetails"];
                        json!({ "error": thrown["exception"]["description"].as_str().or(thrown["text"].as_str()).unwrap_or("failed") })
                    }
                    Ok(result) if !whole => json!({ "object": result["result"]["objectId"], "context": within }),
                    Ok(result) => json!({ "value": result["result"]["value"] }),
                });
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------
// What's been changed about a site
// ---------------------------------------------------------------------------------------------

/// The site an address belongs to, as the interface names it: its host and port, without "www.".
fn site(address: &str) -> &str {
    let Some((scheme, rest)) = address.split_once("://") else { return "" };
    if scheme != "http" && scheme != "https" {
        return "";
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    host.strip_prefix("www.").unwrap_or(host)
}

/// What a page at `address` is to have: the list of selectors for what's hidden, as JSON, or
/// nothing, and how it's to look.
fn wanted(address: &str) -> (String, Look) {
    state(|state| {
        let boosts = state.boosts.get_or_insert_with(|| bridge::stored("boosts").as_object().cloned().unwrap_or_default());
        let Some(boost) = boosts.get(site(address)) else { return (String::new(), Look::Own) };
        let zaps = boost.get("zaps").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        let zaps: Vec<&str> = zaps.collect();
        let hidden = if zaps.is_empty() { String::new() } else { json!(zaps).to_string() };
        let look = match boost.get("light").and_then(Value::as_str) {
            Some("turned") => Look::Turned,
            Some(_) => Look::Light,
            None if boost.get("dark").and_then(Value::as_bool).unwrap_or(false) => Look::Dark,
            None => Look::Own,
        };
        (hidden, look)
    })
}

fn hide_script(hidden: &str) -> String {
    include_str!("zap.js").replace("__SELECTORS__", if hidden.is_empty() { "[]" } else { hidden })
}

fn turn_script(turned: bool) -> String {
    include_str!("turn.js").replace("__TURNED__", if turned { "true" } else { "false" })
}

/// Looks at `id`'s mark, starting a new one if the tab has another view than it had.
fn mark<T>(id: &str, webview: &ICoreWebView2, act: impl FnOnce(&mut Mark) -> T) -> T {
    let view = webview.as_raw() as usize;
    state(|state| {
        let mark = state.marked.entry(id.to_string()).or_default();
        if mark.view != view {
            *mark = Mark { view, ..Mark::default() };
        }
        act(mark)
    })
}

/// Whether there's anything to do for a tab at all: something is kept for the site it's on or
/// going to, or something was put in the tab before.
fn concerns(id: &str, address: &str) -> bool {
    let (hidden, look) = wanted(address);
    look != Look::Own || !hidden.is_empty() || state(|state| state.marked.contains_key(id))
}

/// A tab is about to go to `address`: the parts hidden there are hidden, and its colours turned
/// over if they're to be, before it first draws.
pub fn going(id: &str, webview: &ICoreWebView2, address: &str) {
    if concerns(id, address) {
        let (hidden, look) = wanted(address);
        keep(id, webview, hidden, look == Look::Turned);
        mark(id, webview, |mark| mark.going = true);
    }
}

/// A tab has arrived at `address`. The engine darkens whatever is showing, so this waits until
/// the page that was there before has gone.
pub fn arrived(id: &str, webview: &ICoreWebView2, address: &str) {
    if concerns(id, address) {
        let (hidden, look) = wanted(address);
        // The engine may have begun the page before it took in what `going` asked for it, as it
        // does with the first page of a tab. Both of these are the same done twice.
        if mark(id, webview, |mark| std::mem::take(&mut mark.going)) {
            if !hidden.is_empty() {
                run(id, hide_script(&hidden), |_| {});
            }
            if look == Look::Turned {
                run(id, turn_script(true), |_| {});
            }
        }
        dress(id, webview, look);
        if hidden.is_empty() && look == Look::Own {
            state(|state| state.marked.remove(id));
        }
    }
}

/// A tab's page has closed.
pub fn closed(id: &str) {
    cast_stop(id);
    state(|state| state.marked.remove(id));
}

/// Has the documents a tab loads from now on hide what's in `hidden`, and turn their colours over
/// if `turned`, in place of what they did.
fn keep(id: &str, webview: &ICoreWebView2, hidden: String, turned: bool) {
    let old = mark(id, webview, |mark| {
        if mark.hidden == hidden && mark.turned == turned {
            return None;
        }
        mark.hidden = hidden.clone();
        mark.turned = turned;
        Some(std::mem::take(&mut mark.script))
    });
    let Some(old) = old else { return };
    if !old.is_empty() {
        call(webview, "Page.removeScriptToEvaluateOnNewDocument", &json!({ "identifier": old }), |_| {});
    }
    if hidden.is_empty() && !turned {
        return;
    }
    let mut source = if hidden.is_empty() { String::new() } else { hide_script(&hidden) };
    if turned {
        source.push_str(&turn_script(true));
    }
    let (name, page) = (id.to_string(), webview.clone());
    call(webview, "Page.enable", &json!({}), |_| {});
    call(webview, "Page.addScriptToEvaluateOnNewDocument", &json!({ "source": source, "worldName": WORLD }), move |added| {
        let Some(script) = added.ok().and_then(|added| added["identifier"].as_str().map(str::to_string)) else { return };
        let view = page.as_raw() as usize;
        // Changed again before the engine answered: this one comes straight back out.
        let kept = state(|state| match state.marked.get_mut(&name) {
            Some(mark) if mark.view == view && mark.hidden == hidden && mark.turned == turned && mark.script.is_empty() => {
                mark.script = script.clone();
                true
            }
            _ => false,
        });
        if !kept {
            call(&page, "Page.removeScriptToEvaluateOnNewDocument", &json!({ "identifier": script }), |_| {});
        }
    });
}

/// Has a tab's pages told which side of theirs to show, and turns the engine's own darkening of
/// light pages on or off. A site with a dark side of its own shows that instead of being darkened.
fn dress(id: &str, webview: &ICoreWebView2, look: Look) {
    if mark(id, webview, |mark| std::mem::replace(&mut mark.look, look)) == look {
        return;
    }
    let (force, asks) = match look {
        Look::Own => (json!({}), None),
        Look::Dark => (json!({ "enabled": true }), Some("dark")),
        Look::Light => (json!({ "enabled": false }), Some("light")),
        // What's turned over has to be dark to begin with, whatever Windows is set to.
        Look::Turned => (json!({ "enabled": false }), Some("dark")),
    };
    let features: Vec<Value> = asks.map(|side| json!({ "name": "prefers-color-scheme", "value": side })).into_iter().collect();
    call(webview, "Emulation.setAutoDarkModeOverride", &force, |_| {});
    call(webview, "Emulation.setEmulatedMedia", &json!({ "features": features }), |_| {});
}

/// Tells a tab's page again how it's to look, after something else has changed how it's shown.
pub fn redress(id: &str) {
    let Some(webview) = view::webview(id) else { return };
    let address = unsafe { text(|value| webview.Source(value)) };
    let (_, look) = wanted(&address);
    if look != Look::Own {
        // Forgotten first, so it's said again even though it hasn't changed.
        mark(id, &webview, |mark| mark.look = Look::Own);
        dress(id, &webview, look);
    }
}

/// Takes what's changed about every site, writes it down, and brings the open pages into line.
pub fn set_boosts(boosts: &Value) {
    bridge::save("boosts", boosts);
    state(|state| state.boosts = Some(boosts.as_object().cloned().unwrap_or_default()));
    let pages: Vec<(String, ICoreWebView2)> = app(|app| app.views.iter().filter(|(id, _)| !id.starts_with('~')).map(|(id, view)| (id.clone(), view.webview.clone())).collect());
    for (id, webview) in pages {
        let address = unsafe { text(|value| webview.Source(value)) };
        if !concerns(&id, &address) {
            continue;
        }
        let (hidden, look) = wanted(&address);
        let turned = look == Look::Turned;
        let (rehide, returned) = mark(&id, &webview, |mark| (mark.hidden != hidden, mark.turned != turned));
        if rehide {
            run(&id, hide_script(&hidden), |_| {});
        }
        if returned {
            run(&id, turn_script(turned), |_| {});
        }
        keep(&id, &webview, hidden, turned);
        dress(&id, &webview, look);
    }
}

// ---------------------------------------------------------------------------------------------
// Pictures of a page
// ---------------------------------------------------------------------------------------------

/// The tallest piece asked of the engine at once, in the picture's own pixels. It draws a piece
/// into one texture, and graphics cards stop at 16384.
const PIECE: f64 = 8000.0;
/// How long a picture may take, in milliseconds, before it's given up on.
const SHOT_LIMIT: u64 = 20_000;
/// The most pixels a picture may hold and still be put on the clipboard plain as well as a PNG.
const PLAIN: u64 = 60_000_000;

/// Takes a picture of a page. Without a `clip` it's of what's showing; with one, of that part of
/// the page, seen or not, in the page's own units. `quick` packs it loosely, for one that won't be
/// kept. Answers `{ n, w, h }`, or null.
pub fn shoot(id: &str, clip: Option<[f64; 4]>, scale: f64, quick: bool, answer: impl FnOnce(Value) + 'static) {
    let Some(webview) = view::webview(id) else { return answer(Value::Null) };
    crate::rest::wake(id);
    // A page out of sight is drawn for the picture, and the picture is given up on if the engine
    // takes too long: it never answers for a page it isn't drawing.
    crate::peek::hold(id);
    let name = id.to_string();
    let answer = crate::app::in_time(SHOT_LIMIT, Value::Null, move |value| {
        crate::peek::release(&name);
        answer(value);
    });
    let pieces: Vec<Value> = match clip {
        None => vec![json!({ "format": "png", "optimizeForSpeed": quick })],
        Some([x, y, width, height]) => {
            let step = (PIECE / scale.max(0.25)).floor();
            let count = (height / step).ceil().clamp(1.0, 100.0) as u32;
            let piece = |nth: u32| {
                let top = f64::from(nth) * step;
                json!({ "format": "png", "optimizeForSpeed": true, "captureBeyondViewport": true, "clip": { "x": x, "y": y + top, "width": width, "height": (height - top).min(step), "scale": 1 } })
            };
            (0..count).map(piece).collect()
        }
    };
    let dropped = state(|state| state.dropped);
    gather(webview, pieces.into_iter(), clip.is_some(), dropped, Vec::new(), Box::new(answer));
}

/// How long a small picture for the brain view may take, in milliseconds.
const STILL_LIMIT: u64 = 3000;

/// Takes a small picture of what a page shows, seen or not, `wide` pixels across, for
/// the brain view to show while the page rests. Answers its address, or null.
pub fn still(id: &str, wide: f64, answer: impl FnOnce(Value) + 'static) {
    let Some(webview) = view::webview(id) else { return answer(Value::Null) };
    crate::rest::wake(id);
    // One out of sight is drawn for it.
    crate::peek::hold(id);
    let name = id.to_string();
    let answer = crate::app::in_time(STILL_LIMIT, Value::Null, move |value| {
        crate::peek::release(&name);
        answer(value);
    });
    let page = webview.clone();
    call(&webview, "Page.getLayoutMetrics", &json!({}), move |found| {
        let Ok(found) = found else { return answer(Value::Null) };
        let side = |name: &str| found["cssVisualViewport"][name].as_f64().unwrap_or(0.0);
        // The page measures itself in its own units, and the picture is cut in the window's.
        let near = Some(side("zoom")).filter(|near| *near > 0.0).unwrap_or(1.0);
        let (w, h) = (side("clientWidth") * near, side("clientHeight") * near);
        if w < 1.0 || h < 1.0 {
            return answer(Value::Null);
        }
        let clip = json!({ "x": side("pageX") * near, "y": side("pageY") * near, "width": w, "height": h, "scale": (wide / w).clamp(0.05, 1.0) });
        call(&page, "Page.captureScreenshot", &json!({ "format": "jpeg", "quality": 80, "optimizeForSpeed": true, "clip": clip }), move |taken| {
            answer(match taken {
                Ok(taken) => taken["data"].as_str().map_or(Value::Null, |data| json!(format!("data:image/jpeg;base64,{data}"))),
                Err(_) => Value::Null,
            });
        });
    });
}

/// A page being recorded: what hears of its frames, and how to stop hearing.
type Cast = (ICoreWebView2, ICoreWebView2DevToolsProtocolEventReceiver, i64);

thread_local! {
    /// By page, with the numbers of the frames the engine is still to be told were seen.
    static CASTS: RefCell<HashMap<String, (Cast, VecDeque<i64>)>> = RefCell::new(HashMap::new());
}

/// Hands the interface a small picture of a page in sight, `wide` pixels across, and another each time
/// the page has changed and [`cast_more`] has asked for one. Unlike [`still`] it changes nothing of how
/// the page is drawn, which would be seen.
pub fn cast(id: &str, wide: i64) {
    cast_stop(id);
    let Some(webview) = view::webview(id) else { return };
    crate::rest::wake(id);
    let Ok(frames) = (unsafe { webview.GetDevToolsProtocolEventReceiver(windows::core::w!("Page.screencastFrame")) }) else { return };
    let name = id.to_string();
    let heard = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, arguments| {
        let Some(arguments) = arguments else { return Ok(()) };
        let about: Value = serde_json::from_str(&text(|value| unsafe { arguments.ParameterObjectAsJson(value) })).unwrap_or_default();
        let known = CASTS.with(|casts| casts.borrow_mut().get_mut(&name).zip(about["sessionId"].as_i64()).map(|((_, owed), frame)| owed.push_back(frame)));
        if let Some(data) = about["data"].as_str().filter(|_| known.is_some()) {
            emit(json!({ "e": "cast", "id": name, "src": format!("data:image/jpeg;base64,{data}") }));
        }
        Ok(())
    }));
    let mut token = 0;
    if unsafe { frames.add_DevToolsProtocolEventReceived(&heard, &mut token) }.is_err() {
        return;
    }
    CASTS.with(|casts| casts.borrow_mut().insert(id.to_string(), ((webview.clone(), frames, token), VecDeque::new())));
    call(&webview, "Page.startScreencast", &json!({ "format": "jpeg", "quality": 80, "maxWidth": wide.max(1), "maxHeight": 10_000 }), |_| {});
}

/// The last picture handed over has been seen to.
pub fn cast_more(id: &str) {
    let next = CASTS.with(|casts| casts.borrow_mut().get_mut(id).and_then(|((webview, ..), owed)| Some((webview.clone(), owed.pop_front()?))));
    if let Some((webview, frame)) = next {
        call(&webview, "Page.screencastFrameAck", &json!({ "sessionId": frame }), |_| {});
    }
}

pub fn cast_stop(id: &str) {
    let cast = CASTS.with(|casts| casts.borrow_mut().remove(id));
    if let Some(((webview, frames, token), _)) = cast {
        unsafe {
            let _ = frames.remove_DevToolsProtocolEventReceived(token);
        }
        call(&webview, "Page.stopScreencast", &json!({}), |_| {});
    }
}

/// A picture, or a piece of one that's still to be joined to the rest.
enum Piece {
    Picture(Vec<u8>),
    Bands(Vec<png::Band>),
}
type Making = std::thread::JoinHandle<windows::core::Result<(Piece, u32, u32)>>;

/// Asks for the pieces of a picture one after another: asked for all at once, the engine gets them
/// wrong. Each is packed on other threads while the next is taken, and then they're joined.
fn gather(webview: ICoreWebView2, mut left: std::vec::IntoIter<Value>, repack: bool, dropped: u32, mut have: Vec<Making>, answer: Answer) {
    if state(|state| state.dropped) != dropped {
        return answer(Value::Null);
    }
    if let Some(piece) = left.next() {
        let page = webview.clone();
        return call(&page, "Page.captureScreenshot", &piece, move |taken| match taken {
            Ok(mut taken) => {
                if let Value::String(data) = taken["data"].take() {
                    have.push(std::thread::spawn(move || made_of(&data, repack)));
                }
                gather(webview, left, repack, dropped, have, answer);
            }
            Err(error) => {
                log!("capture failed: {error}");
                answer(Value::Null);
            }
        });
    }
    let answer = Parcel::new(answer);
    std::thread::spawn(move || {
        let made = join(have);
        from_worker(move || {
            let answer = answer.open();
            match made {
                Ok((picture, w, h)) => {
                    let n = state(|state| {
                        state.shots += 1;
                        state.shot = Some((Arc::new(picture), w, h));
                        state.shots
                    });
                    answer(json!({ "n": n, "w": w, "h": h }));
                }
                Err(error) => {
                    log!("picture failed: {error:?}");
                    answer(Value::Null);
                }
            }
        });
    });
}

pub fn from_base64(data: &str) -> windows::core::Result<Vec<u8>> {
    let mut bytes = vec![0u8; data.len() / 4 * 3 + 3];
    let mut size = bytes.len() as u32;
    unsafe { CryptStringToBinaryA(data.as_bytes(), CRYPT_STRING_BASE64, Some(bytes.as_mut_ptr()), &mut size, None, None)? };
    bytes.truncate(size as usize);
    Ok(bytes)
}

/// Runs `act` with Windows' picture codecs, on a worker thread.
fn with_codecs<T>(act: impl FnOnce(&IWICImagingFactory) -> windows::core::Result<T>) -> windows::core::Result<T> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).and_then(|codecs: IWICImagingFactory| act(&codecs));
        CoUninitialize();
        result
    }
}

fn memory(bytes: Option<&[u8]>) -> windows::core::Result<IStream> {
    unsafe { windows::Win32::UI::Shell::SHCreateMemStream(bytes) }.ok_or_else(|| E_OUTOFMEMORY.into())
}

/// Reads a PNG as rows of blue, green, red and alpha.
fn opened(codecs: &IWICImagingFactory, picture: &[u8]) -> windows::core::Result<(IWICFormatConverter, u32, u32)> {
    unsafe {
        let frame = codecs.CreateDecoderFromStream(&memory(Some(picture))?, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let converter = codecs.CreateFormatConverter()?;
        converter.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        converter.GetSize(&mut w, &mut h)?;
        Ok((converter, w, h))
    }
}

/// Reads what the engine sent. A piece the engine packed in a hurry is packed again, smaller.
fn made_of(data: &str, repack: bool) -> windows::core::Result<(Piece, u32, u32)> {
    let picture = from_base64(data)?;
    with_codecs(|codecs| {
        let (source, w, h) = opened(codecs, &picture)?;
        if !repack {
            drop(source);
            return Ok((Piece::Picture(picture), w, h));
        }
        let mut pixels = vec![0u8; w as usize * 4 * h as usize];
        unsafe { source.CopyPixels(std::ptr::null(), w * 4, &mut pixels)? };
        Ok((Piece::Bands(png::pack(&pixels, w)), w, h))
    })
}

/// Puts the pieces of a picture together, top to bottom, as one PNG.
fn join(pieces: Vec<Making>) -> windows::core::Result<(Vec<u8>, u32, u32)> {
    let (mut bands, mut width, mut height) = (Vec::new(), 0, 0);
    for piece in pieces {
        let (piece, w, h) = piece.join().map_err(|_| E_FAIL)??;
        match piece {
            Piece::Picture(picture) => return Ok((picture, w, h)),
            Piece::Bands(some) => bands.extend(some),
        }
        if width != 0 && w != width {
            return Err(E_FAIL.into());
        }
        width = w;
        height += h;
    }
    if width == 0 {
        return Err(E_FAIL.into());
    }
    Ok((png::whole(&bands, width, height), width, height))
}

/// The picture last taken, for the interface to show.
pub fn shot(name: &str) -> Option<Vec<u8>> {
    state(|state| state.shot.as_ref().filter(|_| name == format!("{}.png", state.shots)).map(|(picture, ..)| picture.to_vec()))
}

pub fn forget_shot() {
    state(|state| {
        state.shot = None;
        state.dropped += 1;
    });
}

/// Puts the picture on the clipboard: as a PNG, and as the plain pixels older programs ask for.
pub fn copy_shot(hwnd: HWND, answer: impl FnOnce(Value) + 'static) {
    let Some((picture, w, h)) = state(|state| state.shot.clone()) else { return answer(json!(false)) };
    let (answer, window) = (Parcel::new(answer), hwnd.0 as isize);
    std::thread::spawn(move || {
        let plain = (u64::from(w) * u64::from(h) <= PLAIN).then(|| with_codecs(|codecs| pixels(codecs, &picture)).ok()).flatten();
        from_worker(move || {
            const CF_DIB: u32 = 8;
            let png = unsafe { windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!("PNG")) };
            let mut formats: Vec<(u32, &[u8])> = vec![(png, &picture)];
            if let Some(plain) = &plain {
                formats.push((CF_DIB, plain));
            }
            answer.open()(json!(bridge::put_on_clipboard(HWND(window as _), &formats)));
        });
    });
}

/// A picture as Windows' own kind of bitmap: a header, then the rows from the bottom up.
fn pixels(codecs: &IWICImagingFactory, picture: &[u8]) -> windows::core::Result<Vec<u8>> {
    use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
    let (source, w, h) = opened(codecs, picture)?;
    let (head, row, high) = (size_of::<BITMAPINFOHEADER>(), w as usize * 4, h as usize);
    let header = BITMAPINFOHEADER { biSize: head as u32, biWidth: w as i32, biHeight: h as i32, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, biSizeImage: (row * high) as u32, ..Default::default() };
    let mut bitmap = vec![0u8; head + row * high];
    unsafe {
        std::ptr::copy_nonoverlapping((&raw const header).cast(), bitmap.as_mut_ptr(), head);
        source.CopyPixels(std::ptr::null(), row as u32, &mut bitmap[head..])?;
    }
    let rows = &mut bitmap[head..];
    for line in 0..high / 2 {
        let (above, below) = rows.split_at_mut((high - 1 - line) * row);
        above[line * row..(line + 1) * row].swap_with_slice(&mut below[..row]);
    }
    Ok(bitmap)
}

/// Writes the picture into the folder downloads go to, under a name nothing there has. Answers
/// with that name, or null.
pub fn save_shot(title: &str, answer: impl FnOnce(Value) + 'static) {
    let Some((picture, ..)) = state(|state| state.shot.clone()) else { return answer(Value::Null) };
    let chosen = app(|app| app.settings.get("downloads").and_then(Value::as_str).filter(|folder| !folder.is_empty()).map(PathBuf::from));
    let Some(folder) = chosen.filter(|folder| folder.is_dir()).or_else(util::downloads_dir) else { return answer(Value::Null) };
    let plain: String = title.chars().map(|each| if each.is_control() || "\\/:*?\"<>|".contains(each) { ' ' } else { each }).collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(['.', ' ']).to_string();
    let answer = Parcel::new(answer);
    std::thread::spawn(move || {
        let name = (1..1000).map(|nth| if nth == 1 { format!("{plain}.png") } else { format!("{plain} ({nth}).png") }).find(|name| !folder.join(name).exists());
        let saved = name.filter(|name| std::fs::write(folder.join(name), picture.as_slice()).is_ok());
        from_worker(move || answer.open()(json!(saved)));
    });
}

// ---------------------------------------------------------------------------------------------
// Translation
// ---------------------------------------------------------------------------------------------

/// Where Mozilla lists the translator and its languages, and where the files themselves are.
const LISTS: &str = "https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/";
const FILES: &str = "https://firefox-settings-attachments.cdn.mozilla.net/";
/// How old the list may be before it's asked for again.
const LIST_AGE: u64 = 7 * 24 * 60 * 60;

/// Where the languages are kept. They're large and can be had again, so they stay on this PC,
/// out of the roaming profile.
fn languages() -> PathBuf {
    let folder = util::profile_dir().parent().map(|parent| parent.join("languages")).unwrap_or_default();
    let _ = std::fs::create_dir_all(&folder);
    folder
}

/// A file's name here is the fingerprint of what's in it.
fn plain_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn fingerprint(bytes: &[u8]) -> String {
    let mut hash = [0u8; 32];
    unsafe {
        let _ = BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut hash);
    }
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What can be translated: Mozilla's list of the translator and its languages, cut down to what
/// the interface needs. Kept for a week, and for longer when there's no connection. Null when
/// it has never been had.
pub fn catalogue(answer: impl FnOnce(Value) + 'static) {
    let path = languages().join("list.json");
    let answer = Parcel::new(answer);
    std::thread::spawn(move || {
        let kept = || std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or(Value::Null);
        let fresh = std::fs::metadata(&path).and_then(|about| about.modified()).ok().and_then(|when| when.elapsed().ok()).is_some_and(|age| age.as_secs() < LIST_AGE);
        let mut list = if fresh { kept() } else { Value::Null };
        if list.is_null() {
            list = match (records("translations-models-v2"), records("translations-wasm-v2")) {
                (Some(models), Some(engine)) => {
                    let list = json!({ "models": models, "engine": engine });
                    let _ = std::fs::write(&path, list.to_string());
                    list
                }
                _ => kept(),
            };
        }
        from_worker(move || answer.open()(list));
    });
}

fn records(list: &str) -> Option<Vec<Value>> {
    let body = net::get(&format!("{LISTS}{list}/records"), 8 * 1024 * 1024).ok()?;
    let body: Value = serde_json::from_slice(&body).ok()?;
    let brief = |record: &Value| {
        json!({
            "name": record["name"], "version": record["version"], "type": record["fileType"], "from": record["sourceLanguage"], "to": record["targetLanguage"],
            "kind": record["architecture"], "only": record["filter_expression"], "hash": record["decompressedHash"], "packed": record["attachment"]["size"],
            "packedHash": record["attachment"]["hash"], "place": record["attachment"]["location"], "size": record["decompressedSize"],
        })
    };
    Some(body["data"].as_array()?.iter().map(brief).collect())
}

/// Fetches one of the translator's files, unless it's here already: `place`, `packedHash`, `hash`
/// and `size` are as the list gives them. Says how it's getting on as it goes. Answers whether
/// the file is here.
pub fn fetch(message: &Value, answer: impl FnOnce(Value) + 'static) {
    let word = |name: &str| message.get(name).and_then(Value::as_str).unwrap_or("").to_string();
    let (place, packed_hash, hash) = (word("place"), word("packedHash"), word("hash"));
    let size = message.get("size").and_then(Value::as_u64).unwrap_or(0);
    if !plain_hash(&hash) || place.contains("..") || size > 400 * 1024 * 1024 {
        return answer(json!(false));
    }
    let path = languages().join(&hash);
    let answer = Parcel::new(answer);
    std::thread::spawn(move || {
        let get = || -> Option<()> {
            let mut said = 0;
            let told = |got: usize| {
                if got - said >= 256 * 1024 {
                    said = got;
                    let hash = hash.clone();
                    from_worker(move || emit(json!({ "e": "language", "hash": hash, "got": got })));
                }
            };
            let packed = net::get_telling(&format!("{FILES}{place}"), 200 * 1024 * 1024, told).ok()?;
            if fingerprint(&packed) != packed_hash {
                log!("language file {place}: not what was listed");
                return None;
            }
            let mut plain = Vec::with_capacity(size as usize);
            let reader = ruzstd::decoding::StreamingDecoder::new(packed.as_slice()).ok()?;
            std::io::Read::read_to_end(&mut std::io::Read::take(reader, size + 1), &mut plain).ok()?;
            if fingerprint(&plain) != hash {
                return None;
            }
            let beside = path.with_extension("new");
            std::fs::write(&beside, &plain).ok()?;
            std::fs::rename(&beside, &path).ok()
        };
        let done = path.is_file() || get().is_some();
        from_worker(move || answer.open()(json!(done)));
    });
}

/// One of the translator's files, for the interface.
pub fn language_file(hash: &str) -> Option<Vec<u8>> {
    plain_hash(hash).then(|| std::fs::read(languages().join(hash)).ok()).flatten()
}

/// The names of the files that are here.
pub fn language_files() -> Value {
    let names = std::fs::read_dir(languages()).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok()).filter(|name| plain_hash(name));
    json!(names.collect::<Vec<_>>())
}

pub fn forget_languages(hashes: &Value) {
    for hash in hashes.as_array().into_iter().flatten().filter_map(Value::as_str).filter(|hash| plain_hash(hash)) {
        let _ = std::fs::remove_file(languages().join(hash));
    }
}

/// Asks the engine's own language detector, through Drift's helper extension, what language a
/// text is in. Answers with its name, such as "fr", or null.
pub fn language_of(text: &str, answer: impl FnOnce(Value) + 'static) {
    let helper = app(|app| if app.bridge_ready { app.view(&Target::Page(ext::BRIDGE.to_string())).map(|view| view.webview.clone()) } else { None });
    let Some(helper) = helper else { return answer(Value::Null) };
    let number = state(|state| {
        state.questions += 1;
        state.asked.insert(state.questions, Box::new(answer));
        state.questions
    });
    let message = json!({ "drift": "language", "n": number, "text": text }).to_string();
    unsafe {
        let _ = helper.PostWebMessageAsJson(PCWSTR(wide(&message).as_ptr()));
    }
}

/// The helper's answer to [`language_of`].
pub fn language_heard(message: &Value) {
    let number = message.get("n").and_then(Value::as_u64).unwrap_or(0);
    if let Some(answer) = state(|state| state.asked.remove(&number)) {
        answer(message.get("language").cloned().unwrap_or(Value::Null));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_shadow_roots_are_found_wherever_they_are() {
        let root = |kind: &str, number: u32, more: Value| {
            let mut root = json!({ "shadowRootType": kind, "backendNodeId": number });
            root.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
            json!({ "backendNodeId": 1000 + number, "shadowRoots": [root] })
        };
        let nodes = [
            root("closed", 1, json!({})),
            root("open", 2, json!({ "children": [root("closed", 3, json!({}))] })),
            root("user-agent", 4, json!({})),
            json!({ "contentDocument": { "children": [root("closed", 5, json!({}))] } }),
            json!({ "nodeValue": "closed" }),
        ];
        let mut found = Vec::new();
        sealed(&nodes, &mut found);
        assert_eq!(found, [json!(1), json!(3), json!(5)]);
    }
}
