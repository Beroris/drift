//! Things done to the page in front when they're asked for: hiding parts of a site and making it
//! dark or light, pictures of the page, and the files the translator needs.
//!
//! None of it touches a page until it's used. What runs in a page runs in a script world of its
//! own, which the page's scripts can't see into.
//!
//! The engine can't be told to show one page its dark side and another its light one: they all
//! follow the window. So where a site is asked to be other than it comes, its colours are turned
//! over, unless it already is what was asked for.

use crate::app::{self, app, emit, from_worker};
use crate::stage::Sheet;
use crate::{bridge, log, net, peek, util, view};
use gtk::gdk;
use gtk::gio;
use gtk::prelude::*;
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::path::PathBuf;
use webkit::prelude::*;

#[derive(Default)]
struct State {
    /// What's been changed about each site, by its name, once it has been read from disk.
    boosts: Option<Map<String, Value>>,
    /// The tabs that have something of a site's put in them, and what: see [`script`].
    marked: std::collections::HashMap<String, String>,
    /// The picture last taken: a PNG, the same undone, and its size. `shots` is the number in its address.
    shot: Option<(gtk::glib::Bytes, gdk::Texture)>,
    shots: u32,
}

/// How a site is to look.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Look {
    /// As it comes.
    #[default]
    Own,
    Dark,
    Light,
    /// Light, though the site is known to have no light side.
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
pub fn run(id: &str, code: &str, answer: impl FnOnce(Value) + 'static) {
    let Some(sheet) = app::sheet(id) else { return answer(json!({ "error": "gone" })) };
    sheet.call_async_javascript_function(&format!("return await ({code}\n);"), None, Some(view::WORLD), None, gio::Cancellable::NONE, move |result| {
        answer(match result {
            Ok(value) => json!({ "value": value.to_json(0).and_then(|text| serde_json::from_str::<Value>(&text).ok()) }),
            Err(error) => {
                log!("page.run: {error}");
                json!({ "error": error.message() })
            }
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
    include_str!("../../windows/src/zap.js").replace("__SELECTORS__", if hidden.is_empty() { "[]" } else { hidden })
}

/// Turns a page's colours over if that's what makes it look as asked. A page that hasn't drawn
/// yet is taken to follow the window, and looked at again once there's something of it to see.
fn turn_script(look: Look, dark: bool) -> String {
    let turn = |on: &str| include_str!("../../windows/src/turn.js").replace("__TURNED__", on);
    let wanted = match look {
        Look::Own => return format!("globalThis.driftLook = null;\n{}", turn("false")),
        Look::Dark => true,
        Look::Light | Look::Turned => false,
    };
    // Its ground is read with nothing turned over, since that doesn't change what a style says.
    format!(
        r#"(() => {{
  if (top !== window) return;
  const look = globalThis.driftLook = {{}};
  const ground = () => {{
    for (const each of [document.body, document.documentElement]) {{
      const part = each && getComputedStyle(each).backgroundColor.match(/[\d.]+/g)?.map(Number);
      if (part && (part[3] ?? 1) > 0.5) return 0.299 * part[0] + 0.587 * part[1] + 0.114 * part[2] < 110;
    }}
    return matchMedia('(prefers-color-scheme: dark)').matches && /dark/.test(getComputedStyle(document.documentElement).colorScheme);
  }};
  const see = () => {{
    if (globalThis.driftLook !== look) return;
    globalThis.driftOver = ground() !== {wanted};
    {live}
  }};
  if (document.body) see();
  else {{
    globalThis.driftOver = {first};
    {live}
  }}
  document.addEventListener('DOMContentLoaded', see);
  addEventListener('load', () => {{ see(); setTimeout(see, 600); }});
}})();"#,
        live = turn("!!globalThis.driftOver"),
        first = look == Look::Turned || (wanted && !dark),
    )
}

/// What a page at `address` is given from the start of every document, or nothing.
fn script(address: &str) -> String {
    let (hidden, look) = wanted(address);
    let mut source = if hidden.is_empty() { String::new() } else { hide_script(&hidden) };
    if look != Look::Own {
        source.push_str(&turn_script(look, app(|app| app.dark)));
    }
    source
}

/// A tab is about to go to `address`: the parts hidden there are hidden, and its colours turned
/// over if they're to be, before it first draws.
pub fn going(id: &str, address: &str) {
    let source = script(address);
    let had = state(|state| if source.is_empty() { state.marked.remove(id) } else { state.marked.insert(id.to_string(), source.clone()) }).unwrap_or_default();
    if had != source {
        view::put_script(id, "boost", (!source.is_empty()).then_some(source));
    }
}

/// A tab's page has closed.
pub fn closed(id: &str) {
    state(|state| state.marked.remove(id));
}

/// Takes what's changed about every site, writes it down, and brings the open pages into line.
pub fn set_boosts(boosts: &Value) {
    bridge::save("boosts", boosts);
    state(|state| state.boosts = Some(boosts.as_object().cloned().unwrap_or_default()));
    let pages: Vec<(String, Sheet, String)> = app(|app| app.views.iter().map(|(id, view)| (id.clone(), view.sheet.clone(), view.address.clone())).collect());
    for (id, sheet, address) in pages {
        let had = state(|state| state.marked.get(&id).cloned()).unwrap_or_default();
        going(&id, &address);
        if had != state(|state| state.marked.get(&id).cloned()).unwrap_or_default() {
            let (hidden, look) = wanted(&address);
            view::run(&sheet, &format!("{}\n{}", hide_script(&hidden), turn_script(look, app(|app| app.dark))), Some(view::WORLD), |_| {});
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pictures of a page
// ---------------------------------------------------------------------------------------------

/// How long the engine may take over a picture.
const SHOT_LIMIT: u64 = 20_000;

/// Takes a picture of a page. Without a `clip` it's of what's showing; with one, of that part of
/// the page, seen or not, in the page's own units. Answers `{ n, w, h }`, or null.
pub fn shoot(id: &str, clip: Option<[f64; 4]>, answer: impl FnOnce(Value) + 'static) {
    let Some(sheet) = app::sheet(id) else { return answer(Value::Null) };
    let region = if clip.is_some() { webkit::SnapshotRegion::FullDocument } else { webkit::SnapshotRegion::Visible };
    let page = sheet.clone();
    // A page out of sight is drawn for it.
    peek::hold(id);
    let name = id.to_string();
    let answer = app::in_time(SHOT_LIMIT, Value::Null, move |value| {
        peek::release(&name);
        answer(value);
    });
    sheet.snapshot(region, webkit::SnapshotOptions::NONE, gio::Cancellable::NONE, move |taken| {
        let whole = match taken {
            Ok(whole) => whole,
            Err(error) => {
                log!("picture failed: {error}");
                return answer(Value::Null);
            }
        };
        let Some(clip) = clip else { return keep(whole, answer) };
        // How many of the picture's pixels there are to one of the page's units.
        view::run(&page, "Math.max(document.documentElement.scrollWidth, document.documentElement.clientWidth)", Some(view::WORLD), move |wide| {
            let scale = f64::from(whole.width()) / wide.as_f64().filter(|wide| *wide > 0.0).unwrap_or(f64::from(whole.width()));
            keep(cut(&whole, clip.map(|side| (side * scale).round() as i32)), answer);
        });
    });
}

/// Takes a picture of a page for an AI tool: of what shows in it, or of a part of the page, seen
/// or not, in the page's own units. It comes to be `size` pixels, as a PNG or a JPEG.
pub fn picture(id: &str, part: Option<[f64; 4]>, size: (i32, i32), jpeg: bool, answer: impl FnOnce(Option<Vec<u8>>) + 'static) {
    let Some(sheet) = app::sheet(id) else { return answer(None) };
    let region = if part.is_some() { webkit::SnapshotRegion::FullDocument } else { webkit::SnapshotRegion::Visible };
    let page = sheet.clone();
    sheet.snapshot(region, webkit::SnapshotOptions::NONE, gio::Cancellable::NONE, move |taken| {
        let whole = match taken {
            Ok(whole) => whole,
            Err(error) => {
                log!("picture failed: {error}");
                return answer(None);
            }
        };
        view::run(&page, "Math.max(document.documentElement.scrollWidth, document.documentElement.clientWidth)", Some(view::AI_WORLD), move |wide| {
            let scale = f64::from(whole.width()) / wide.as_f64().filter(|wide| *wide > 0.0).unwrap_or(f64::from(whole.width()));
            app::elsewhere(move || packed(&part.map_or_else(|| whole.clone(), |part| cut(&whole, part.map(|side| (side * scale).round() as i32))), size, jpeg), answer);
        });
    });
}

/// How long a small picture for the brain view may take, in milliseconds.
const STILL_LIMIT: u64 = 3000;

/// Takes a small picture of what a page shows, seen or not, for the brain view to
/// show while the page rests. Answers its address, or null.
pub fn still(id: &str, size: (i32, i32), answer: impl FnOnce(Value) + 'static) {
    // One out of sight is drawn for it.
    peek::hold(id);
    let name = id.to_string();
    let answer = app::in_time(STILL_LIMIT, Value::Null, move |value| {
        peek::release(&name);
        answer(value);
    });
    picture(id, None, size, true, move |taken| answer(taken.map_or(Value::Null, |taken| json!(format!("data:image/jpeg;base64,{}", crate::util::base64(&taken))))));
}

/// A picture as a file, `size` pixels large. A page has nothing behind it but white.
fn packed(picture: &gdk::Texture, (w, h): (i32, i32), jpeg: bool) -> Option<Vec<u8>> {
    use gtk::gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
    let (bytes, stride) = gdk::TextureDownloader::new(picture).download_bytes();
    let (width, height) = (picture.width(), picture.height());
    let mut plain = Vec::with_capacity(width as usize * height as usize * 3);
    for row in bytes.chunks(stride).take(height as usize) {
        for dot in row[..width as usize * 4].chunks_exact(4) {
            let behind = 255 - dot[3];
            plain.extend([dot[2], dot[1], dot[0]].map(|part| part.saturating_add(behind)));
        }
    }
    let whole = Pixbuf::from_bytes(&gtk::glib::Bytes::from_owned(plain), Colorspace::Rgb, false, 8, width, height, width * 3);
    let sized = if (w, h) == (width, height) { whole } else { whole.scale_simple(w.max(1), h.max(1), InterpType::Bilinear)? };
    if jpeg { sized.save_to_bufferv("jpeg", &[("quality", "85")]) } else { sized.save_to_bufferv("png", &[]) }.ok()
}

/// A part of a picture.
fn cut(whole: &gdk::Texture, [x, y, w, h]: [i32; 4]) -> gdk::Texture {
    let (width, height) = (whole.width(), whole.height());
    let (x, y) = (x.clamp(0, width - 1), y.clamp(0, height - 1));
    let (w, h) = (w.clamp(1, width - x), h.clamp(1, height - y));
    if (x, y, w, h) == (0, 0, width, height) {
        return whole.clone();
    }
    let (bytes, stride) = gdk::TextureDownloader::new(whole).download_bytes();
    let start = y as usize * stride + x as usize * 4;
    let end = (start + h as usize * stride).min(bytes.len());
    let part = gtk::glib::Bytes::from_bytes(&bytes, start..end);
    // The last row may be cut short of its padding, which nobody reads.
    let mut rows = part.to_vec();
    rows.resize(h as usize * stride, 0);
    gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::B8g8r8a8Premultiplied, &gtk::glib::Bytes::from_owned(rows), stride).upcast()
}

fn keep(picture: gdk::Texture, answer: impl FnOnce(Value) + 'static) {
    let kept = picture.clone();
    // Packing a tall one takes a while.
    app::elsewhere(
        move || picture.save_to_png_bytes(),
        move |png| {
            let (w, h) = (kept.width(), kept.height());
            let n = state(|state| {
                state.shots += 1;
                state.shot = Some((png, kept));
                state.shots
            });
            answer(json!({ "n": n, "w": w, "h": h }));
        },
    );
}

/// The picture last taken, for the interface to show.
pub fn shot(name: &str) -> Option<Vec<u8>> {
    state(|state| state.shot.as_ref().filter(|_| name == format!("{}.png", state.shots)).map(|(picture, _)| picture.to_vec()))
}

pub fn forget_shot() {
    state(|state| state.shot = None);
}

pub fn copy_shot() -> bool {
    let picture = state(|state| state.shot.as_ref().map(|(_, picture)| picture.clone()));
    let Some((picture, display)) = picture.zip(gdk::Display::default()) else { return false };
    display.clipboard().set_texture(&picture);
    true
}

/// Writes the picture into the folder downloads go to, under a name nothing there has. Answers
/// with that name, or null.
pub fn save_shot(title: &str, answer: impl FnOnce(Value) + 'static) {
    let picture = state(|state| state.shot.as_ref().map(|(picture, _)| picture.clone()));
    let Some((picture, folder)) = picture.zip(util::downloads_chosen()) else { return answer(Value::Null) };
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    app::elsewhere(
        move || {
            let path = util::free_name(&folder, &format!("{}.png", title.trim_matches(['.', ' '])));
            std::fs::write(&path, &picture).ok()?;
            path.file_name().map(|name| name.to_string_lossy().into_owned())
        },
        move |name| answer(json!(name)),
    );
}

// ---------------------------------------------------------------------------------------------
// Translation
// ---------------------------------------------------------------------------------------------

/// Where Mozilla lists the translator and its languages, and where the files themselves are.
const LISTS: &str = "https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/";
const FILES: &str = "https://firefox-settings-attachments.cdn.mozilla.net/";
/// How old the list may be before it's asked for again.
const LIST_AGE: u64 = 7 * 24 * 60 * 60;

/// Where the languages are kept. They're large and can be had again, so they're kept with
/// the browser's own files, apart from the settings.
fn languages() -> PathBuf {
    let folder = util::profile_dir().with_file_name("languages");
    let _ = std::fs::create_dir_all(&folder);
    folder
}

/// A file's name here is the fingerprint of what's in it.
fn plain_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn fingerprint(bytes: &[u8]) -> String {
    use sha2::Digest;
    util::hex(&sha2::Sha256::digest(bytes))
}

/// What can be translated: Mozilla's list of the translator and its languages, cut down to what
/// the interface needs. Kept for a week, and for longer when there's no connection. Null when
/// it has never been had.
pub fn catalogue(answer: impl FnOnce(Value) + 'static) {
    let path = languages().join("list.json");
    app::elsewhere(move || {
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
        list
    }, answer);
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
    app::elsewhere(move || {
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
        json!(path.is_file() || get().is_some())
    }, answer);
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

/// What language a text is in, such as "fr", or null when that can't be told.
pub fn language_of(text: &str) -> Value {
    let Some(found) = whatlang::detect(text).filter(|found| found.is_reliable() || found.confidence() > 0.5) else { return Value::Null };
    json!(short(found.lang().code()))
}

/// The two-letter name of a language, from the three-letter one the detector has.
fn short(code: &str) -> &str {
    const NAMES: &[(&str, &str)] = &[
        ("epo", "eo"), ("eng", "en"), ("rus", "ru"), ("cmn", "zh"), ("spa", "es"), ("por", "pt"), ("ita", "it"), ("ben", "bn"), ("fra", "fr"), ("deu", "de"), ("ukr", "uk"), ("kat", "ka"), ("ara", "ar"),
        ("hin", "hi"), ("jpn", "ja"), ("heb", "he"), ("yid", "yi"), ("pol", "pl"), ("amh", "am"), ("jav", "jv"), ("kor", "ko"), ("nob", "nb"), ("dan", "da"), ("swe", "sv"), ("fin", "fi"), ("tur", "tr"),
        ("nld", "nl"), ("hun", "hu"), ("ces", "cs"), ("ell", "el"), ("bul", "bg"), ("bel", "be"), ("mar", "mr"), ("kan", "kn"), ("ron", "ro"), ("slv", "sl"), ("hrv", "hr"), ("srp", "sr"), ("mkd", "mk"),
        ("lit", "lt"), ("lav", "lv"), ("est", "et"), ("tam", "ta"), ("vie", "vi"), ("urd", "ur"), ("tha", "th"), ("guj", "gu"), ("uzb", "uz"), ("pan", "pa"), ("aze", "az"), ("ind", "id"), ("tel", "te"),
        ("pes", "fa"), ("mal", "ml"), ("ori", "or"), ("mya", "my"), ("nep", "ne"), ("sin", "si"), ("khm", "km"), ("tuk", "tk"), ("aka", "ak"), ("zul", "zu"), ("sna", "sn"), ("afr", "af"), ("lat", "la"),
        ("slk", "sk"), ("cat", "ca"), ("tgl", "tl"), ("hye", "hy"), ("cym", "cy"),
    ];
    NAMES.iter().find(|(long, _)| *long == code).map_or(code, |(_, short)| short)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_have_their_short_names() {
        assert_eq!(language_of("Le chat est monté sur la table pour regarder par la fenêtre pendant que nous mangions."), json!("fr"));
        assert_eq!(language_of("Der Hund läuft jeden Morgen durch den Garten und bellt die Nachbarn an."), json!("de"));
        assert_eq!(language_of("これは日本語の文章です。今日はとても天気がいいですね。"), json!("ja"));
        assert!(whatlang::Lang::all().iter().all(|lang| short(lang.code()).len() == 2));
    }

    #[test]
    fn a_site_is_named_as_the_interface_names_it() {
        assert_eq!(site("https://www.example.com:8080/a"), "example.com:8080");
        assert_eq!(site("drift://app/pages/settings.html"), "");
    }
}
