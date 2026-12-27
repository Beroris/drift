//! What a tab is playing, and having it paused, skipped, wound on or shown in a window of its own.
//!
//! The engine says only whether a page can be heard. The rest is the page's to tell, so when
//! something has changed the interface asks, and a script (`media.js`, the Windows host's) runs
//! once in the page, answers, and is gone. Nothing waits in a page, and a page that never plays
//! is never asked.
//!
//! The one thing that can't be read after the fact is which skips a page offers. A small script
//! (`offers.js`) notes those, put in a page once it's heard, and from the start on sites that
//! have played before.
//!
//! WebKit has no way to go through a page's memory for players the page never put in itself, as
//! the Windows host does, so a site that plays that way only shows that it can be heard.

use crate::app::app;
use crate::log;
use crate::web::{self, World};
use objc2::rc::Retained;
use objc2_web_kit::WKFrameInfo;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

thread_local! {
    /// Sites that have played something, by host name.
    static KNOWN: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// The event the scripts speak through, made afresh each run so a page can't know it beforehand.
fn word() -> &'static String {
    static WORD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    WORD.get_or_init(|| format!("drift-{}", web::random_word()))
}

/// The script that notes a page's skips.
pub fn offers() -> String {
    include_str!("../../windows/src/offers.js").replace("__WORD__", word())
}

fn script() -> &'static String {
    static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SCRIPT.get_or_init(|| include_str!("../../windows/src/media.js").replace("__OFFERS__", &offers()).replace("__WORD__", word()).trim_end().trim_end_matches(';').to_string())
}

fn host(address: &str) -> Option<String> {
    let rest = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.split(':').next()?;
    Some(host.strip_prefix("www.").unwrap_or(host).to_ascii_lowercase())
}

/// The sites the interface remembers having played something.
pub fn known(message: &Value) {
    let hosts = message.get("hosts").and_then(Value::as_array).map(|hosts| hosts.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    KNOWN.with(|known| *known.borrow_mut() = hosts);
}

/// Whether a page at an address is to have the script that notes skips from the start.
pub fn plays(address: &str) -> bool {
    host(address).is_some_and(|host| KNOWN.with(|known| known.borrow().contains(&host)))
}

/// Runs the script in a page, or in a frame of it. Being asked what it plays, or to stop, isn't a
/// click to a page. The rest is, which is what lets a video leave the page or start with its sound
/// on.
fn run(id: &str, frame: Option<&WKFrameInfo>, what: &str, value: &Value, then: impl FnOnce(Value) + 'static) {
    let Some(page) = web::web(id) else { return then(Value::Null) };
    let name = what.to_string();
    let touch = !matches!(what, "read" | "pause");
    web::ask_as(&page, frame, World::Page, touch, &format!("{}({}, {value})", script(), json!(what)), move |answer| {
        if let Err(error) = &answer {
            log!("media: {name}: {error}");
        }
        then(answer.unwrap_or(Value::Null));
    });
}

type Place = Option<Retained<WKFrameInfo>>;

/// Asks the page what it's playing and, if that's nothing, the frames inside it that have had
/// something to play. Gives the answer that is playing, or else one that's paused part of the
/// way through.
fn survey(id: &str, note: bool, then: impl FnOnce(Place, Value) + 'static) {
    let name = id.to_string();
    run(id, None, "read", &json!(note), move |page| {
        if page["state"] == "playing" {
            return then(None, page);
        }
        let frames: Vec<Retained<WKFrameInfo>> = app(|app| app.views.get(&name).map(|view| view.frames.clone()).unwrap_or_default()).into_iter().filter(|frame| !unsafe { frame.isMainFrame() }).collect();
        if frames.is_empty() {
            return then(None, page);
        }
        struct Round {
            left: usize,
            best: (Place, Value),
            then: Option<Box<dyn FnOnce(Place, Value)>>,
        }
        let round = Rc::new(RefCell::new(Round { left: frames.len(), best: (None, page), then: Some(Box::new(then)) }));
        for frame in frames {
            let (mine, from) = (round.clone(), frame.clone());
            run(&name, Some(&frame), "read", &json!(note), move |answer| {
                let finished = {
                    let mut round = mine.borrow_mut();
                    if answer["state"] == "playing" && round.best.1["state"] != "playing" || answer["found"] == true && round.best.1["found"] != true {
                        round.best = (Some(from), answer);
                    }
                    round.left -= 1;
                    if round.left == 0 { round.then.take().map(|then| (then, round.best.clone())) } else { None }
                };
                if let Some((then, (place, answer))) = finished {
                    then(place, answer);
                }
            });
        }
    });
}

/// Answers with what a tab is playing. `heard` says it's playing now.
pub fn read(id: &str, message: &Value, answer: impl FnOnce(Value) + 'static) {
    let heard = message.get("heard").and_then(Value::as_bool).unwrap_or(false);
    survey(id, heard, move |_, found| answer(found));
}

/// Does something about what a tab is playing, and answers with how it stands after.
pub fn act(id: &str, message: &Value, answer: impl FnOnce(Value) + 'static) {
    let what = message.get("do").and_then(Value::as_str).unwrap_or("").to_string();
    if !["play", "pause", "next", "prev", "pop", "unpop"].contains(&what.as_str()) {
        return answer(Value::Null);
    }
    let value = json!(message.get("value").and_then(Value::as_f64).unwrap_or(0.0));
    let id = id.to_string();
    survey(&id.clone(), false, move |place, _| {
        let (page, frame, asked) = (id.clone(), place.clone(), what.clone());
        run(&id, place.as_deref(), &asked, &value, move |said| {
            // Going in and out of a window of its own takes WebKit a moment, and the interface
            // reads the page again soon after: it waits until the video is where it was sent.
            match what.as_str() {
                "pop" | "unpop" if said["done"] == true => settle(page, frame, what == "pop", 20, move || answer(said)),
                _ => answer(said),
            }
        });
    });
}

/// Calls `then` once a frame has a video in a window of its own, or none, as `popped` says, or
/// after `tries` tenths of a second.
fn settle(id: String, frame: Place, popped: bool, tries: u32, then: impl FnOnce() + 'static) {
    let Some(page) = web::web(&id) else { return then() };
    let inside = frame.clone();
    web::ask_frame(&page, inside.as_deref(), World::Drift, "!!document.pictureInPictureElement", move |answer| {
        if tries == 0 || answer.is_err() || answer.as_ref().is_ok_and(|now| now.as_bool() == Some(popped)) {
            return then();
        }
        crate::app::after(100, move || settle(id, frame, popped, tries - 1, then));
    });
}
