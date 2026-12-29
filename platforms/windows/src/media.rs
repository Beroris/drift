//! What a tab is playing, and having it paused, skipped, wound on or shown in a window of its own.
//!
//! The engine says only whether a page can be heard. The rest is the page's to tell, so when
//! something has changed the interface asks, and a script (`media.js`) runs once in the page,
//! answers, and is gone. Nothing waits in a page, and a page that never plays is never asked.
//!
//! The one thing that can't be read after the fact is which skips a page offers. A small script
//! (`offers.js`) notes those, put in a page once it's heard, and from the start on sites that
//! have played before: see [`watch`].

use crate::app::app;
use crate::log;
use crate::util::wide;
use crate::view::{self, flag, text};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, PCWSTR};

type Answer = Box<dyn FnOnce(Value)>;

#[derive(Default)]
struct State {
    /// Sites that have played something, by host name.
    known: HashSet<String>,
    /// The name the engine gave the script in each tab that has it from the start. Empty while
    /// the engine hasn't answered yet.
    given: HashMap<String, String>,
    /// Tabs whose script was given too late for the page that's on its way to have it.
    late: HashSet<String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn state<T>(act: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| act(&mut state.borrow_mut()))
}

/// The event the scripts speak through, made afresh each run so a page can't know it beforehand.
fn word() -> &'static String {
    use std::hash::{BuildHasher, Hasher};
    static WORD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    WORD.get_or_init(|| format!("drift-{}", (0..2).map(|_| format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())).collect::<String>()))
}

fn offers() -> String {
    include_str!("offers.js").replace("__WORD__", word())
}

fn script() -> &'static String {
    static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SCRIPT.get_or_init(|| include_str!("media.js").replace("__OFFERS__", &offers()).replace("__WORD__", word()).trim_end().trim_end_matches(';').to_string())
}

fn host(address: &str) -> Option<String> {
    let rest = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.split(':').next()?;
    Some(host.strip_prefix("www.").unwrap_or(host).to_ascii_lowercase())
}

/// The sites the interface remembers having played something.
pub fn known(message: &Value) {
    let hosts = message.get("hosts").and_then(Value::as_array).map(|hosts| hosts.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    state(|state| state.known = hosts);
}

/// Follows where a tab goes.
pub fn watch(id: &str, webview: &ICoreWebView2) {
    let mut token = 0i64;
    let name = id.to_string();
    let leaving = NavigationStartingEventHandler::create(Box::new(move |webview, arguments| {
        // One that its tab has let go of is only being emptied.
        if let (Some(webview), Some(arguments)) = (webview.filter(|webview| !crate::view::closing(webview)), arguments) {
            starting(&name, &webview, &text(|value| unsafe { arguments.Uri(value) }));
        }
        Ok(())
    }));
    let name = id.to_string();
    let arriving = ContentLoadingEventHandler::create(Box::new(move |webview, _| {
        if let Some(webview) = webview.filter(|webview| !crate::view::closing(webview) && state(|state| state.late.remove(&name))) {
            // The page is there and has run next to nothing yet.
            quietly(&webview, &offers(), |_| {});
        }
        Ok(())
    }));
    unsafe {
        let _ = webview.add_NavigationStarting(&leaving, &mut token);
        let _ = webview.add_ContentLoading(&arriving, &mut token);
    }
}

/// A tab is on its way somewhere. If that's a site known to play, the page is given the script
/// that notes its skips before any of its own run; anywhere else the script is taken out again.
pub fn starting(id: &str, webview: &ICoreWebView2, address: &str) {
    let wanted = host(address).is_some_and(|host| state(|state| state.known.contains(&host)));
    let had = state(|state| state.given.get(id).cloned());
    match (wanted, had) {
        (true, None) => {
            state(|state| {
                state.given.insert(id.to_string(), String::new());
                state.late.insert(id.to_string());
            });
            let name = id.to_string();
            let added = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, script| {
                state(|state| {
                    if let Some(given) = state.given.get_mut(&name) {
                        *given = script;
                    }
                });
                Ok(())
            }));
            unsafe {
                let _ = webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(wide(&offers()).as_ptr()), &added);
            }
        }
        (false, Some(script)) if !script.is_empty() => {
            state(|state| state.given.remove(id));
            unsafe {
                let _ = webview.RemoveScriptToExecuteOnDocumentCreated(PCWSTR(wide(&script).as_ptr()));
            }
        }
        _ => {}
    }
    if !wanted {
        state(|state| state.late.remove(id));
    }
}

/// Forgets a tab whose page is being closed.
pub fn forget(id: &str) {
    state(|state| {
        state.given.remove(id);
        state.late.remove(id);
    });
}

/// Asks something of the engine's own tools, in the page or in a frame it has a session with.
pub fn call(webview: &ICoreWebView2, session: Option<&str>, method: &str, about: Value, then: impl FnOnce(Value) + 'static) {
    let name = method.to_string();
    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, answer| {
        if let Err(error) = &result {
            log!("media: {name}: {error:?} {answer}");
        }
        then(serde_json::from_str(&answer).ok().filter(|_| result.is_ok()).unwrap_or(Value::Null));
        Ok(())
    }));
    let (method, about) = (wide(method), wide(&about.to_string()));
    unsafe {
        let _ = match session {
            None => webview.CallDevToolsProtocolMethod(PCWSTR(method.as_ptr()), PCWSTR(about.as_ptr()), &done),
            Some(session) => webview.cast::<ICoreWebView2_11>().and_then(|webview| webview.CallDevToolsProtocolMethodForSession(PCWSTR(wide(session).as_ptr()), PCWSTR(method.as_ptr()), PCWSTR(about.as_ptr()), &done)),
        };
    }
}

/// Runs a script in a page's main frame without the page taking it for a click. `ExecuteScript`
/// does count as one, and a page that's been clicked in may play sound, open windows and ask
/// before it's left, so anything nobody pressed for goes through here.
pub fn quietly(webview: &ICoreWebView2, script: &str, then: impl FnOnce(Option<Value>) + 'static) {
    call(webview, None, "Runtime.evaluate", json!({ "expression": script, "returnByValue": true, "userGesture": false }), |answer| then(answer.get("result").map(|result| result["value"].clone())));
}

/// Runs the script in a document. `touch` has the page take it for a click, which is what lets
/// a video leave the page or start with its sound on.
fn run(webview: &ICoreWebView2, session: Option<&str>, what: &str, value: &Value, touch: bool, then: impl FnOnce(Value) + 'static) {
    let expression = format!("{}({}, {value})", script(), json!(what));
    call(webview, session, "Runtime.evaluate", json!({ "expression": expression, "returnByValue": true, "awaitPromise": true, "userGesture": touch }), |answer| then(answer["result"]["value"].clone()));
}

/// Where in a tab the sound comes from.
#[derive(Clone)]
enum Place {
    Page,
    Frame(ICoreWebView2Frame2),
}

/// Asks the page what it's playing and, if that's nothing, every frame inside it. Gives the
/// answer that is playing, or else one that's paused part of the way through.
fn survey(id: &str, note: bool, then: impl FnOnce(Place, Value) + 'static) {
    let Some(webview) = view::webview(id) else { return then(Place::Page, Value::Null) };
    let name = id.to_string();
    run(&webview, None, "read", &json!(note), false, move |page| {
        if page["state"] == "playing" {
            return then(Place::Page, page);
        }
        let frames: Vec<ICoreWebView2Frame2> = app(|app| app.views.get(&name).map(|view| view.frames.clone()).unwrap_or_default());
        let frames: Vec<_> = frames.into_iter().filter(|frame| !flag(|value| unsafe { frame.IsDestroyed(value) })).collect();
        if frames.is_empty() {
            return then(Place::Page, page);
        }
        struct Round {
            left: usize,
            best: (Place, Value),
            then: Option<Box<dyn FnOnce(Place, Value)>>,
        }
        let round = Rc::new(RefCell::new(Round { left: frames.len(), best: (Place::Page, page), then: Some(Box::new(then)) }));
        let text = wide(&format!("{}('read', {note})", script()));
        for frame in frames {
            let mine = round.clone();
            let from = frame.clone();
            let heard = move |answer: Value| {
                let finished = {
                    let mut round = mine.borrow_mut();
                    if answer["state"] == "playing" && round.best.1["state"] != "playing" || answer["found"] == true && round.best.1["found"] != true {
                        round.best = (Place::Frame(from), answer);
                    }
                    round.left -= 1;
                    if round.left == 0 { round.then.take().map(|then| (then, round.best.clone())) } else { None }
                };
                if let Some((then, (place, answer))) = finished {
                    then(place, answer);
                }
            };
            let heard = Rc::new(RefCell::new(Some(heard)));
            let late = heard.clone();
            let asked = unsafe {
                frame.ExecuteScript(
                    PCWSTR(text.as_ptr()),
                    &ExecuteScriptCompletedHandler::create(Box::new(move |_, answer| {
                        let heard = late.borrow_mut().take();
                        if let Some(heard) = heard {
                            heard(serde_json::from_str(&answer).unwrap_or(Value::Null));
                        }
                        Ok(())
                    })),
                )
            };
            // One the engine won't run it in has nothing to say.
            if asked.is_err()
                && let Some(heard) = heard.borrow_mut().take()
            {
                heard(Value::Null);
            }
        }
    });
}

/// Finds players a page has made but never put in itself, which is how many music sites do it.
/// It has the page's memory gone through, so it's only for a page that can be heard and has
/// nothing to show for it.
fn search(webview: &ICoreWebView2, then: Answer) {
    let view = webview.clone();
    call(webview, None, "Runtime.evaluate", json!({ "expression": "HTMLMediaElement.prototype", "objectGroup": "drift" }), move |answer| {
        let Some(prototype) = answer["result"]["objectId"].as_str().map(str::to_string) else { return then(Value::Null) };
        let next = view.clone();
        call(&view, None, "Runtime.queryObjects", json!({ "prototypeObjectId": prototype, "objectGroup": "drift" }), move |answer| {
            let Some(players) = answer["objects"]["objectId"].as_str().map(str::to_string) else { return then(Value::Null) };
            let last = next.clone();
            let function = format!("function() {{ return ({})('read', true, [...this]); }}", script());
            call(&next, None, "Runtime.callFunctionOn", json!({ "objectId": players, "functionDeclaration": function, "returnByValue": true }), move |answer| {
                call(&last, None, "Runtime.releaseObjectGroup", json!({ "objectGroup": "drift" }), |_| {});
                then(answer["result"]["value"].clone());
            });
        });
    });
}

/// Answers with what a tab is playing. `heard` says it's playing now, and `deep` that nothing has
/// been found in it so far, so it's worth looking harder.
pub fn read(id: &str, message: &Value, answer: impl FnOnce(Value) + 'static) {
    let is = |name: &str| message.get(name).and_then(Value::as_bool).unwrap_or(false);
    let deep = is("heard") && is("deep");
    crate::rest::wake(id);
    let webview = view::webview(id);
    survey(id, is("heard"), move |_, found| match webview {
        Some(webview) if deep && found["state"] != "playing" => search(&webview, Box::new(move |more| answer(if more["found"] == true { more } else { found }))),
        _ => answer(found),
    });
}

/// Does something about what a tab is playing, and answers with how it stands after.
pub fn act(id: &str, message: &Value, answer: impl FnOnce(Value) + 'static) {
    let Some(webview) = view::webview(id) else { return answer(Value::Null) };
    let what = message.get("do").and_then(Value::as_str).unwrap_or("").to_string();
    if !["play", "pause", "next", "prev", "pop", "unpop"].contains(&what.as_str()) {
        return answer(Value::Null);
    }
    crate::rest::wake(id);
    let value = json!(message.get("value").and_then(Value::as_f64).unwrap_or(0.0));
    survey(id, false, move |place, found| match place {
        // Pausing needs no click, and the page mustn't take it for leave to play.
        Place::Page => run(&webview, None, &what, &value, what != "pause", answer),
        // Leaving the page takes a click, and only the engine's tools can give a frame one.
        Place::Frame(_) if what == "pop" => pop_from_frame(&webview, found["href"].as_str().unwrap_or(""), Box::new(answer)),
        Place::Frame(frame) => {
            let text = wide(&format!("{}({}, {value})", script(), json!(what)));
            unsafe {
                let _ = frame.ExecuteScript(
                    PCWSTR(text.as_ptr()),
                    &ExecuteScriptCompletedHandler::create(Box::new(move |_, said| {
                        answer(serde_json::from_str(&said).unwrap_or(Value::Null));
                        Ok(())
                    })),
                );
            }
        }
    });
}

/// Shows a video in a window of its own from a frame of another site's, found by its address.
fn pop_from_frame(webview: &ICoreWebView2, address: &str, then: Answer) {
    let (view, address) = (webview.clone(), address.to_string());
    call(webview, None, "Target.getTargets", json!({}), move |answer| {
        let target = answer["targetInfos"].as_array().into_iter().flatten().find(|target| target["type"] == "iframe" && target["url"] == address.as_str()).and_then(|target| target["targetId"].as_str()).map(str::to_string);
        let Some(target) = target else { return then(json!({ "done": false, "why": "frame" })) };
        let next = view.clone();
        call(&view, None, "Target.attachToTarget", json!({ "targetId": target, "flatten": true }), move |answer| {
            let Some(session) = answer["sessionId"].as_str().map(str::to_string) else { return then(json!({ "done": false, "why": "frame" })) };
            let last = next.clone();
            let ending = session.clone();
            run(&next, Some(&session), "pop", &Value::Null, true, move |answer| {
                call(&last, None, "Target.detachFromTarget", json!({ "sessionId": ending }), |_| {});
                then(answer);
            });
        });
    });
}
