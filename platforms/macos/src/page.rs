//! Things done to the page in front when they're asked for: hiding parts of a site and making it
//! dark or light, pictures of the page, and the files the translator needs.
//!
//! None of it touches a page until it's used. What runs in a page runs in a script world of its
//! own, which the page's scripts can't see into.

use crate::app::{Parcel, app, emit, from_worker};
use crate::util::{self, ns};
use crate::web::{self, WebView, World};
use crate::{bridge, downloads, log, net};
use block2::RcBlock;
use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{AnyThread, MainThreadMarker, msg_send};
use objc2_app_kit::{NSBezierPath, NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSCompositingOperation, NSDeviceRGBColorSpace, NSGraphicsContext, NSImage, NSImageCompressionFactor, NSPasteboard, NSPasteboardTypePNG};
use objc2_foundation::{NSData, NSDictionary, NSError, NSNumber, NSPoint, NSRect, NSSize, NSString};
use objc2_web_kit::{WKPDFConfiguration, WKSnapshotConfiguration};
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

#[link(name = "NaturalLanguage", kind = "framework")]
unsafe extern "C" {}

/// Whoever is waiting for an answer.
type Answer = Box<dyn FnOnce(Value)>;

#[derive(Default)]
struct State {
    /// What's been changed about each site, by its name, once it has been read from disk.
    boosts: Option<Map<String, Value>>,
    /// How each tab's page is dressed now.
    marked: HashMap<String, Mark>,
    /// Sites that were asked to be dark and turned out to have no dark side of their own.
    plain: HashSet<String>,
    /// The picture last taken: a PNG, and its size. `shots` is the number in its address.
    shot: Option<Rc<Vec<u8>>>,
    shots: u32,
}

#[derive(Clone, Default, PartialEq)]
struct Mark {
    /// What's hidden, and whether its colours are turned over.
    hidden: String,
    turned: bool,
    look: Look,
}

/// How a site is to look.
#[derive(Clone, Copy, Default, PartialEq)]
enum Look {
    /// As it comes.
    #[default]
    Own,
    /// Dark: its own dark side if it has one. WebKit darkens nothing itself, so a site without
    /// one has its colours turned over.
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

/// Runs `code` in Drift's own world in a page's main frame, and answers with what it comes to,
/// once that's known: `{ value }` or `{ error }`. A page that's left meanwhile is an error.
pub fn run(id: &str, code: String, answer: impl FnOnce(Value) + 'static) {
    let Some(page) = web::web(id) else { return answer(json!({ "error": "gone" })) };
    web::ask_frame(&page, None, World::Drift, &code, move |result| {
        answer(match result {
            Ok(value) => json!({ "value": value }),
            Err(error) => json!({ "error": error }),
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

/// What a page at `address` is to have.
fn wanted(address: &str) -> Mark {
    state(|state| {
        let boosts = state.boosts.get_or_insert_with(|| bridge::stored("boosts").as_object().cloned().unwrap_or_default());
        let Some(boost) = boosts.get(site(address)) else { return Mark::default() };
        let zaps: Vec<&str> = boost.get("zaps").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        let hidden = if zaps.is_empty() { String::new() } else { json!(zaps).to_string() };
        let look = match boost.get("light").and_then(Value::as_str) {
            Some("turned") => Look::Turned,
            Some(_) => Look::Light,
            None if boost.get("dark").and_then(Value::as_bool).unwrap_or(false) => Look::Dark,
            None => Look::Own,
        };
        let turned = look == Look::Turned || (look == Look::Dark && state.plain.contains(site(address)));
        Mark { hidden, turned, look }
    })
}

fn hide_script(hidden: &str) -> String {
    include_str!("../../windows/src/zap.js").replace("__SELECTORS__", if hidden.is_empty() { "[]" } else { hidden })
}

fn turn_script(turned: bool) -> String {
    include_str!("../../windows/src/turn.js").replace("__TURNED__", if turned { "true" } else { "false" })
}

/// The script a tab's documents start with, for one that's on its way to `address`: nothing for a
/// site that's been left as it is.
pub fn script_for(address: &str) -> String {
    let mark = wanted(address);
    let mut source = if mark.hidden.is_empty() { String::new() } else { hide_script(&mark.hidden) };
    if mark.turned {
        source.push_str(&turn_script(true));
    }
    source
}

/// Which side of theirs a tab's pages are told to show, when a site has been given one: true for
/// dark.
pub fn side(id: &str) -> Option<bool> {
    state(|state| match state.marked.get(id).map(|mark| mark.look) {
        Some(Look::Dark | Look::Turned) => Some(true),
        Some(Look::Light) => Some(false),
        _ => None,
    })
}

/// A tab has arrived at `address`: it's told which side to show, and what WebKit began before it
/// had the script is given it now, which does nothing done twice.
pub fn arrived(id: &str, page: &WebView, address: &str) {
    let mark = wanted(address);
    let was = state(|state| state.marked.remove(id));
    if mark == Mark::default() && was.is_none() {
        return;
    }
    if mark != Mark::default() {
        state(|state| state.marked.insert(id.to_string(), mark.clone()));
    }
    web::apply_theme(id, page);
    if !mark.hidden.is_empty() {
        web::run_in_drift(page, &hide_script(&mark.hidden));
    }
    if mark.turned {
        web::run_in_drift(page, &turn_script(true));
    } else if mark.look == Look::Dark {
        look_at(id, page, address);
    }
}

/// Whether a page that was told to be dark is light all the same.
const LIGHT: &str = r#"(async () => {
  if (document.readyState === 'loading') await new Promise((done) => addEventListener('DOMContentLoaded', done, { once: true }));
  await new Promise((done) => setTimeout(done, 60));
  const ground = (element) => {
    const parts = element && getComputedStyle(element).backgroundColor.match(/[\d.]+/g)?.map(Number);
    return parts && (parts.length < 4 || parts[3] > 0.1) ? parts : null;
  };
  const dark = getComputedStyle(document.documentElement).colorScheme.includes('dark') || /dark/.test(document.querySelector('meta[name=color-scheme]')?.content ?? '');
  const [r, g, b] = ground(document.body) ?? ground(document.documentElement) ?? (dark ? [0, 0, 0] : [255, 255, 255]);
  return r * 0.3 + g * 0.59 + b * 0.11 > 128;
})()"#;

/// Looks at whether a site that's to be dark is, and turns its colours over if not. From then on
/// its pages start that way.
fn look_at(id: &str, page: &WebView, address: &str) {
    let (id, page, address) = (id.to_string(), page.retain(), address.to_string());
    web::ask(&page.clone(), LIGHT, move |light| {
        let still = wanted(&address).look == Look::Dark && util::url_text(unsafe { page.URL() }.as_deref()) == address;
        if light != json!(true) || !still {
            return;
        }
        state(|state| {
            state.plain.insert(site(&address).to_string());
            if let Some(mark) = state.marked.get_mut(&id) {
                mark.turned = true;
            }
        });
        web::run_in_drift(&page, &turn_script(true));
    });
}

/// A tab's page has closed.
pub fn closed(id: &str) {
    state(|state| state.marked.remove(id));
}

/// Takes what's changed about every site, writes it down, and brings the open pages into line.
pub fn set_boosts(boosts: &Value) {
    bridge::save("boosts", boosts);
    state(|state| state.boosts = Some(boosts.as_object().cloned().unwrap_or_default()));
    let pages: Vec<(String, Retained<WebView>)> = app(|app| app.views.iter().filter(|(id, _)| !id.starts_with('~')).map(|(id, view)| (id.clone(), view.web.clone())).collect());
    for (id, page) in pages {
        let address = util::url_text(unsafe { page.URL() }.as_deref());
        let mark = wanted(&address);
        let was = state(|state| state.marked.get(&id).cloned()).unwrap_or_default();
        if mark == was {
            continue;
        }
        state(|state| if mark == Mark::default() { state.marked.remove(&id) } else { state.marked.insert(id.clone(), mark.clone()) });
        if mark.hidden != was.hidden {
            web::run_in_drift(&page, &hide_script(&mark.hidden));
        }
        if mark.turned != was.turned {
            web::run_in_drift(&page, &turn_script(mark.turned));
        }
        if mark.look != was.look {
            web::apply_theme(&id, &page);
            if mark.look == Look::Dark && !mark.turned {
                look_at(&id, &page, &address);
            }
        }
        web::rescript(&id, &address);
    }
}

// ---------------------------------------------------------------------------------------------
// Pictures of a page
// ---------------------------------------------------------------------------------------------

/// The most pixels a picture is tall.
const TALLEST: f64 = 40_000.0;

/// Takes a picture of a page. Without a `clip` it's of what's showing; with one, of that part of
/// the page, seen or not, in the page's own units. Answers `{ n, w, h }`, or null.
pub fn shoot(id: &str, clip: Option<[f64; 4]>, answer: impl FnOnce(Value) + 'static) {
    let Some(page) = web::web(id) else { return answer(Value::Null) };
    let scale = crate::window::backing_scale();
    let zoom = app(|app| app.views.get(id).map_or(1.0, |view| view.zoom));
    // A page out of sight is drawn for the picture, and the picture is given up on if WebKit takes
    // too long.
    crate::peek::hold(id);
    let name = id.to_string();
    let answer = crate::app::in_time(SHOT_LIMIT, Value::Null, move |value| {
        crate::peek::release(&name);
        answer(value);
    });
    take(&page, clip.map(|clip| (clip, zoom)), move |taken| match taken {
        // A page without end is drawn smaller, so the picture stays one that can be opened.
        Some((image, size)) => finish(&image, size, scale.min(TALLEST / size.height), Box::new(answer)),
        None => answer(Value::Null),
    });
}

/// How long a picture may take, in milliseconds, before it's given up on.
const SHOT_LIMIT: u64 = 20_000;

/// Has WebKit draw what's showing of a page, or a part of it given in the page's own units with
/// its zoom, seen or not. Hands over the picture and its size on the screen.
fn take(page: &WebView, clip: Option<([f64; 4], f64)>, taken: impl FnOnce(Option<(Retained<NSImage>, NSSize)>) + 'static) {
    let bounds = page.bounds();
    let Some(([x, y, w, h], zoom)) = clip else { return visible(page, bounds, Box::new(taken)) };
    let shot = page.retain();
    web::ask(page, "[visualViewport.pageLeft, visualViewport.pageTop, visualViewport.scale]", move |view| {
        let at = |nth: usize| view.get(nth).and_then(Value::as_f64).unwrap_or(0.0);
        let near = zoom * Some(at(2)).filter(|scale| *scale > 0.0).unwrap_or(1.0);
        let place = NSRect::new(NSPoint::new((x - at(0)) * near, (y - at(1)) * near), NSSize::new((w * near).max(1.0), (h * near).max(1.0)));
        let seen = place.origin.x >= -0.5 && place.origin.y >= -0.5 && place.origin.x + place.size.width <= bounds.size.width + 0.5 && place.origin.y + place.size.height <= bounds.size.height + 0.5;
        if seen {
            visible(&shot, place, Box::new(taken));
        } else {
            beyond(&shot, NSRect::new(NSPoint::new(x * zoom, y * zoom), NSSize::new((w * zoom).max(1.0), (h * zoom).max(1.0))), Box::new(taken));
        }
    });
}

/// What takes a picture, if there is one, and its size on the screen.
type Taken = Box<dyn FnOnce(Option<(Retained<NSImage>, NSSize)>)>;

/// A picture of part of what's showing, in the view's units.
fn visible(page: &WebView, rect: NSRect, answer: Taken) {
    let Some(mtm) = MainThreadMarker::new() else { return answer(None) };
    let config = unsafe { WKSnapshotConfiguration::new(mtm) };
    // Waiting for the screen would be for ever where nothing is being shown on it.
    let seen = !util::quiet() && app(|app| app.window.as_ref().is_some_and(|window| window.occlusionState().contains(objc2_app_kit::NSWindowOcclusionState::Visible)));
    unsafe {
        config.setRect(rect);
        config.setAfterScreenUpdates(seen && page.alphaValue() > 0.0);
    }
    let answer = RefCell::new(Some(answer));
    let taken = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
        let Some(answer) = answer.borrow_mut().take() else { return };
        let image = unsafe { Retained::retain(image) };
        if image.is_none() {
            log!("picture failed: {}", unsafe { error.as_ref() }.map(util::error_text).unwrap_or_default());
        }
        answer(image.map(|image| (image, rect.size)));
    });
    let web = page.retain();
    crate::rest::awake(page, move || unsafe { web.takeSnapshotWithConfiguration_completionHandler(Some(&config), &taken) });
}

/// A picture of part of a page that isn't all showing. A snapshot has only what the window
/// shows, and leaves the rest blank, so this one is drawn from the page as a PDF.
fn beyond(page: &WebView, rect: NSRect, answer: Taken) {
    let Some(mtm) = MainThreadMarker::new() else { return answer(None) };
    let config = unsafe { WKPDFConfiguration::new(mtm) };
    unsafe { config.setRect(rect) };
    let answer = RefCell::new(Some(answer));
    let made = RcBlock::new(move |pdf: *mut NSData, error: *mut NSError| {
        let Some(answer) = answer.borrow_mut().take() else { return };
        let image = unsafe { pdf.as_ref() }.and_then(|pdf| NSImage::initWithData(NSImage::alloc(), pdf));
        if image.is_none() {
            log!("picture failed: {}", unsafe { error.as_ref() }.map(util::error_text).unwrap_or_default());
        }
        answer(image.map(|image| (image, rect.size)));
    });
    let web = page.retain();
    crate::rest::awake(page, move || unsafe { web.createPDFWithConfiguration_completionHandler(Some(&config), &made) });
}

/// A picture of a page, or of the part of it at `clip` in the page's own units, `wide` by `tall`
/// pixels, as a PNG or JPEG file.
pub fn picture(id: &str, clip: Option<[f64; 4]>, (wide, tall): (f64, f64), jpeg: bool, then: impl FnOnce(Option<Vec<u8>>) + 'static) {
    let Some(page) = web::web(id) else { return then(None) };
    let zoom = app(|app| app.views.get(id).map_or(1.0, |view| view.zoom));
    take(&page, clip.map(|clip| (clip, zoom)), move |taken| {
        let Some(bitmap) = taken.and_then(|(image, _)| drawn(&image, wide, tall)) else { return then(None) };
        written(bitmap, jpeg, then);
    });
}

/// How long a small picture for the brain view may take, in milliseconds.
const STILL_LIMIT: u64 = 3000;

/// Takes a small picture of what a page shows, seen or not, for the brain view to
/// show while the page rests. Answers its address, or null.
pub fn still(id: &str, size: (f64, f64), answer: impl FnOnce(Value) + 'static) {
    // One out of sight is drawn for it.
    crate::peek::hold(id);
    let name = id.to_string();
    let answer = crate::app::in_time(STILL_LIMIT, Value::Null, move |value| {
        crate::peek::release(&name);
        answer(value);
    });
    picture(id, None, size, true, move |taken| answer(taken.map_or(Value::Null, |taken| json!(format!("data:image/jpeg;base64,{}", util::base64(&taken))))));
}

/// Draws a picture at its size in pixels and keeps it as a PNG, for the interface.
fn finish(image: &NSImage, size: NSSize, scale: f64, answer: Answer) {
    let (w, h) = ((size.width * scale).round().max(1.0), (size.height * scale).round().max(1.0));
    let Some(bitmap) = drawn(image, w, h) else { return answer(Value::Null) };
    written(bitmap, false, move |picture| {
        let Some(picture) = picture else { return answer(Value::Null) };
        let n = state(|state| {
            state.shots += 1;
            state.shot = Some(Rc::new(picture));
            state.shots
        });
        answer(json!({ "n": n, "w": w as u32, "h": h as u32 }));
    });
}

/// Nothing else has hold of the bitmap while it's written out as a file on another thread.
struct Bitmap(Retained<NSBitmapImageRep>);
unsafe impl Send for Bitmap {}

/// Draws a picture into a bitmap `w` by `h` pixels.
fn drawn(image: &NSImage, w: f64, h: f64) -> Option<Bitmap> {
    let made = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(NSBitmapImageRep::alloc(), std::ptr::null_mut(), w.max(1.0) as isize, h.max(1.0) as isize, 8, 4, true, false, NSDeviceRGBColorSpace, 0, 0)
    }?;
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&made)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    context.setImageInterpolation(objc2_app_kit::NSImageInterpolation::High);
    let place = NSRect::new(NSPoint::ZERO, NSSize::new(w, h));
    // Paper white, where a page has no colour of its own.
    NSColor::whiteColor().setFill();
    NSBezierPath::fillRect(place);
    image.drawInRect_fromRect_operation_fraction(place, NSRect::ZERO, NSCompositingOperation::SourceOver, 1.0);
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();
    Some(Bitmap(made))
}

/// Writes a bitmap out as a file's worth of PNG or JPEG, the slow part away from the window.
fn written(bitmap: Bitmap, jpeg: bool, then: impl FnOnce(Option<Vec<u8>>) + 'static) {
    let then = Parcel::new(then);
    std::thread::spawn(move || {
        let bitmap = bitmap;
        let picture = file(&bitmap.0, jpeg);
        drop(bitmap);
        from_worker(move || then.open()(picture));
    });
}

fn file(bitmap: &NSBitmapImageRep, jpeg: bool) -> Option<Vec<u8>> {
    let how: Retained<NSDictionary<NSString, AnyObject>> = if jpeg { NSDictionary::from_retained_objects(&[unsafe { NSImageCompressionFactor }], &[Retained::into_super(Retained::into_super(Retained::into_super(NSNumber::new_f64(0.8))))]) } else { NSDictionary::new() };
    let kind = if jpeg { NSBitmapImageFileType::JPEG } else { NSBitmapImageFileType::PNG };
    unsafe { bitmap.representationUsingType_properties(kind, &how) }.map(|data| data.to_vec())
}

/// The picture last taken, for the interface to show.
pub fn shot(name: &str) -> Option<Vec<u8>> {
    state(|state| state.shot.as_ref().filter(|_| name == format!("{}.png", state.shots)).map(|picture| picture.to_vec()))
}

pub fn forget_shot() {
    state(|state| state.shot = None);
}

/// Puts the picture on the clipboard.
pub fn copy_shot(answer: impl FnOnce(Value) + 'static) {
    let Some(picture) = state(|state| state.shot.clone()) else { return answer(json!(false)) };
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    answer(json!(board.setData_forType(Some(&NSData::with_bytes(&picture)), unsafe { NSPasteboardTypePNG })));
}

/// Writes the picture into the folder downloads go to, under a name nothing there has. Answers
/// with that name, or null.
pub fn save_shot(title: &str, answer: impl FnOnce(Value) + 'static) {
    let (Some(picture), Some(folder)) = (state(|state| state.shot.clone()), downloads::folder()) else { return answer(Value::Null) };
    let plain = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let path = util::free_path(&folder, &format!("{}.png", util::safe_file_name(&plain)));
    let saved = std::fs::write(&path, picture.as_slice()).is_ok();
    answer(if saved { json!(path.file_name().map(|name| name.to_string_lossy().into_owned())) } else { Value::Null });
}

// ---------------------------------------------------------------------------------------------
// Translation
// ---------------------------------------------------------------------------------------------

/// Where Mozilla lists the translator and its languages, and where the files themselves are.
const LISTS: &str = "https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/";
const FILES: &str = "https://firefox-settings-attachments.cdn.mozilla.net/";
/// How old the list may be before it's asked for again.
const LIST_AGE: u64 = 7 * 24 * 60 * 60;

/// Where the languages are kept. They're large and can be had again, so they're with the Mac's
/// other caches, out of its backups.
fn languages() -> PathBuf {
    let folder = match std::env::var_os("HOME") {
        Some(home) if !util::own_profile() => PathBuf::from(home).join("Library/Caches/io.github.beroris.drift/languages"),
        _ => util::data_dir().join("languages"),
    };
    let _ = std::fs::create_dir_all(&folder);
    folder
}

/// A file's name here is the fingerprint of what's in it.
fn plain_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn fingerprint(bytes: &[u8]) -> String {
    crate::crx::sha256(&[bytes]).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What can be translated: Mozilla's list of the translator and its languages, cut down to what
/// the interface needs. Kept for a week, and for longer when there's no connection. Null when
/// it has never been had.
pub fn catalogue(answer: impl FnOnce(Value) + 'static) {
    let path = languages().join("list.json");
    let kept = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or(Value::Null);
    let fresh = std::fs::metadata(&path).and_then(|about| about.modified()).ok().and_then(|when| when.elapsed().ok()).is_some_and(|age| age.as_secs() < LIST_AGE);
    if fresh && !kept.is_null() {
        return answer(kept);
    }
    const MOST: usize = 8 * 1024 * 1024;
    net::get(&format!("{LISTS}translations-models-v2/records"), MOST, move |models| {
        net::get(&format!("{LISTS}translations-wasm-v2/records"), MOST, move |engine| {
            answer(match (models.as_deref().and_then(records), engine.as_deref().and_then(records)) {
                (Some(models), Some(engine)) => {
                    let list = json!({ "models": models, "engine": engine });
                    let _ = std::fs::write(&path, list.to_string());
                    list
                }
                _ => kept,
            });
        });
    });
}

fn records(body: &[u8]) -> Option<Vec<Value>> {
    let body: Value = serde_json::from_slice(body).ok()?;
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
    if path.is_file() {
        return answer(json!(true));
    }
    let telling = hash.clone();
    let told = move |got: usize| emit(json!({ "e": "language", "hash": telling, "got": got }));
    net::get_telling(&format!("{FILES}{place}"), 200 * 1024 * 1024, told, move |packed| {
        let Some(packed) = packed else { return answer(json!(false)) };
        let answer = Parcel::new(answer);
        std::thread::spawn(move || {
            let unpack = || -> Option<()> {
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
            let done = unpack().is_some();
            from_worker(move || answer.open()(json!(done)));
        });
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

/// What language a text is in, by macOS's own recogniser, which looks at it on this Mac. Answers
/// with its name, such as "fr", or null when it isn't sure.
pub fn language_of(text: &str) -> Value {
    let Some(class) = AnyClass::get(c"NLLanguageRecognizer") else { return Value::Null };
    unsafe {
        let recogniser: Retained<AnyObject> = msg_send![class, new];
        let _: () = msg_send![&*recogniser, processString: &*ns(text)];
        let guesses: Retained<NSDictionary<NSString, NSNumber>> = msg_send![&*recogniser, languageHypothesesWithMaximum: 1usize];
        let (names, sure) = guesses.to_vecs();
        match (names.first(), sure.first()) {
            (Some(name), Some(sure)) if sure.doubleValue() > 0.5 => json!(name.to_string()),
            _ => Value::Null,
        }
    }
}
