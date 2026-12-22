//! Hiding cookie banners: uBlock Origin Lite has a list for them, off unless it's asked for, and
//! Drift's own setting turns it on and off.
//!
//! On Windows a script of Drift's inside the extension's background does it. WebKit gives no way
//! in there, so here the extension is asked by a page of its own that nobody sees, in the words
//! its dashboard uses. It's asked only when the setting has changed since the last time, which is
//! noted in Drift's record of the extension, so a list ticked or unticked in the dashboard stays
//! that way. WebKit takes some seconds to take the list in, on a process of its own.

use crate::app::{after, app};
use crate::util;
use crate::web::{self, World};
use crate::{ext, log};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSURLRequest;
use objc2_web_kit::WKWebView;
use serde_json::{Value, json};
use std::cell::RefCell;

/// uBlock Origin Lite.
pub const BLOCKER: &str = "ddkjiahejlhfcafbddmgiahcphecmpfh";
/// An empty page put among the extension's own, to ask from.
pub const PAGE: &str = "drift-page.html";
const KEPT: &str = "hideCookies";
/// How often the page is looked at while it opens, and how many times.
const LOOK_MS: u64 = 250;
const LOOKS: u32 = 60;
/// The longest the extension gets to answer.
const LIMIT_MS: u64 = 120_000;

const FOLLOW: &str = "
    const LIST = 'annoyances-cookies';
    const { runtime } = globalThis.browser ?? globalThis.chrome;
    const lists = await runtime.sendMessage({ what: 'getEnabledRulesets' });
    if (!Array.isArray(lists)) return false;
    // Never turned on by Drift, so not Drift's to turn off.
    if (lists.includes(LIST) === wanted || (!wanted && !known)) return true;
    await runtime.sendMessage({ what: 'applyRulesets', enabledRulesets: wanted ? [...lists, LIST] : lists.filter((each) => each !== LIST) });
    return (await runtime.sendMessage({ what: 'getEnabledRulesets' })).includes(LIST) === wanted;
";

/// The page while it's asking, and what for.
struct Asking {
    web: Retained<WKWebView>,
    wanted: bool,
}

thread_local! {
    static ASKING: RefCell<Option<Asking>> = const { RefCell::new(None) };
}

fn wanted() -> bool {
    app(|app| app.settings.get("hideCookies").and_then(Value::as_bool)).unwrap_or(true)
}

/// The settings may have changed, or the extension has just started: has it do as the setting
/// says, unless it was last told the same.
pub fn follow() {
    if crate::private::is() || ASKING.with_borrow(Option::is_some) || app(|app| app.settings.is_null()) {
        return;
    }
    let wanted = wanted();
    let done = ext::noted(BLOCKER, KEPT).and_then(|done| done.as_bool());
    if done == Some(wanted) {
        return;
    }
    let address = format!("webkit-extension://{BLOCKER}/{PAGE}");
    let (Some(mtm), Some(config), Some(url)) = (MainThreadMarker::new(), ext::config_for(&address), util::url(&address)) else { return };
    let size = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 100.0, height: 100.0 } };
    let web = unsafe { WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), size, &config) };
    unsafe { web.loadRequest(&NSURLRequest::requestWithURL(&url)) };
    ASKING.set(Some(Asking { web: web.clone(), wanted }));
    let page = web.clone();
    after(LIMIT_MS, move || finish(&page, false));
    ask(web, wanted, done.is_some(), LOOKS);
}

/// Asks once the page is there.
fn ask(web: Retained<WKWebView>, wanted: bool, known: bool, looks: u32) {
    if unsafe { web.isLoading() } {
        if looks == 0 {
            return finish(&web, false);
        }
        return after(LOOK_MS, move || ask(web, wanted, known, looks - 1));
    }
    let page = web.clone();
    web::ask_frame(&web, None, World::Page, &format!("(async (wanted, known) => {{{FOLLOW}}})({wanted}, {known})"), move |answer| {
        if let Err(why) = &answer {
            log!("cookie banners: {why}");
        }
        finish(&page, answer == Ok(json!(true)));
    });
}

fn finish(web: &WKWebView, ok: bool) {
    let Some(asked) = ASKING.take() else { return };
    if !std::ptr::eq(&*asked.web, web) {
        return ASKING.set(Some(asked));
    }
    log!("cookie banners: {} {}", if asked.wanted { "hidden" } else { "left alone" }, if ok { "from now on" } else { "couldn't be set; tried again next time" });
    if ok {
        ext::note(BLOCKER, KEPT, json!(asked.wanted));
    }
    // Changed again while it was asking.
    if wanted() != asked.wanted {
        follow();
    }
}
