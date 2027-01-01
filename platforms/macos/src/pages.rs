//! What WebKit tells Drift about its web views, and asks of it: one object for every web view,
//! which looks up which view it's about each time.

use crate::app::{app, emit, later};
use crate::layout::Target;
use crate::util::{self, ns};
use crate::web::{self, SCHEME, SITE, WebView};
use crate::fetch::{self, Caught};
use crate::{agents, bridge, downloads, links, log, mini, page, secure};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::NSUserInterfaceItemIdentification;
use objc2_app_kit::{NSAlert, NSAlertStyle, NSMenu, NSModalResponse, NSOpenPanel, NSSecureTextField, NSTextField, NSView};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSHTTPURLResponse, NSObject, NSPoint, NSRect, NSSize, NSString, NSURL, NSURLAuthenticationChallenge, NSURLCredential, NSURLRequest, NSURLResponse, NSURLSessionAuthChallengeDisposition};
use objc2_web_kit::*;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::ffi::c_void;

thread_local! {
    static DELEGATE: RefCell<Option<Retained<Pages>>> = const { RefCell::new(None) };
    static SCHEMES: RefCell<Option<Retained<Scheme>>> = const { RefCell::new(None) };
    static MENU: RefCell<Option<Retained<MenuTarget>>> = const { RefCell::new(None) };
    /// Hosts whose certificate the person chose to trust anyway, for this run.
    static TRUSTED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub fn delegate(mtm: MainThreadMarker) -> Retained<Pages> {
    DELEGATE.with(|kept| kept.borrow_mut().get_or_insert_with(|| unsafe { msg_send![Pages::alloc(mtm), init] }).clone())
}

pub fn scheme_handler(mtm: MainThreadMarker) -> Retained<Scheme> {
    SCHEMES.with(|kept| kept.borrow_mut().get_or_insert_with(|| unsafe { msg_send![Scheme::alloc(mtm), init] }).clone())
}

pub fn menu_target(mtm: MainThreadMarker) -> Retained<MenuTarget> {
    MENU.with(|kept| kept.borrow_mut().get_or_insert_with(|| unsafe { msg_send![MenuTarget::alloc(mtm), init] }).clone())
}

/// What Drift calls the web view WebKit is talking about: the interface, a page, or nothing
/// Drift knows.
fn who(web: &WKWebView) -> Option<Target> {
    let pointer = web as *const WKWebView;
    app(|app| if app.is_ui(pointer) { Some(Target::Ui) } else { app.id_of(pointer).map(Target::Page) })
}

fn page_id(web: &WKWebView) -> Option<String> {
    match who(web)? {
        Target::Page(id) => Some(id),
        Target::Ui => None,
    }
}

fn address_of(web: &WKWebView) -> String {
    util::url_text(unsafe { web.URL() }.as_deref())
}

/// The address of the page that's in a web view. While another is on its way, WebKit gives that one's for
/// `URL`, though the old page is still on show: one that sends itself to a site that never answers would
/// pass for that site. What it says has arrived is `_committedURL`, which Safari goes by as well.
pub fn arrived_at(id: &str, web: &WKWebView) -> String {
    let landed = app(|app| app.views.get(id).map(|view| view.landed.clone())).unwrap_or_default();
    committed(web).unwrap_or_else(|| there(&landed, address_of(web), unsafe { web.isLoading() }))
}

/// What WebKit says has arrived, if it's one that says so.
fn committed(web: &WKWebView) -> Option<String> {
    web::responds(web, objc2::sel!(_committedURL)).then(|| {
        let there: Option<Retained<NSURL>> = unsafe { msg_send![web, _committedURL] };
        util::url_text(there.as_deref())
    })
}

/// Tells an interface that had to start over how a page stands that was here before it.
pub fn still_here(id: &str) {
    let Some(web) = app(|app| app.views.get(id).map(|view| view.web.clone())) else { return };
    let at = Some(arrived_at(id, &web)).filter(|at| !at.is_empty()).unwrap_or_else(|| "about:blank".to_string());
    let title = unsafe { web.title() }.map(|title| title.to_string()).unwrap_or_default();
    emit(json!({ "e": "view", "id": id, "there": true, "url": at, "title": title, "loading": unsafe { web.isLoading() } }));
    report_history(&web, id);
}

/// The same, for a WebKit without it: what it says the address is counts once nothing is on its way.
fn there(landed: &str, said: String, loading: bool) -> String {
    if loading { landed.to_string() } else { said }
}

fn is_drift(address: &str) -> bool {
    address.starts_with(&format!("{SCHEME}:"))
}

define_class!(
    /// Hears from every web view: how its loads go, what its page asks for, and what its
    /// scripts say.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftPages"]
    pub struct Pages;

    unsafe impl NSObjectProtocol for Pages {}

    unsafe impl WKNavigationDelegate for Pages {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_action(&self, web: &WKWebView, action: &WKNavigationAction, decide: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            let policy = decide_navigation(web, action);
            decide.call((policy,));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(&self, web: &WKWebView, response: &WKNavigationResponse, decide: &block2::DynBlock<dyn Fn(WKNavigationResponsePolicy)>) {
            // What WebKit can't show is downloaded, as are files the website says to save. An
            // error the site doesn't say to save, such as a sign-in turned down, is its page,
            // empty if WebKit can't show it, and not a file: Safari does the same.
            let http = unsafe { response.response() }.downcast::<NSHTTPURLResponse>().ok();
            let attachment = http.as_ref().and_then(|http| http.valueForHTTPHeaderField(&ns("Content-Disposition"))).is_some_and(|value| value.to_string().to_ascii_lowercase().starts_with("attachment"));
            let error = http.as_ref().is_some_and(|http| http.statusCode() >= 400);
            let main = unsafe { response.isForMainFrame() };
            let id = page_id(web).unwrap_or_default();
            let policy = if (unsafe { !response.canShowMIMEType() } && !error) || (attachment && main) {
                if kept_back(&id, main, &util::url_text(unsafe { response.response() }.URL().as_deref())) { WKNavigationResponsePolicy::Cancel } else { WKNavigationResponsePolicy::Download }
            } else {
                WKNavigationResponsePolicy::Allow
            };
            decide.call((policy,));
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn started(&self, web: &WKWebView, _navigation: Option<&WKNavigation>) {
            let Some(id) = page_id(web) else { return };
            let pending = address_of(web);
            emit(json!({ "e": "view", "id": id, "loading": true, "pending": pending }));
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn committed(&self, web: &WKWebView, _navigation: Option<&WKNavigation>) {
            let Some(id) = page_id(web) else { return };
            // Another may be on its way already, and then that's the address WebKit gives for `URL`.
            let address = committed(web).unwrap_or_else(|| address_of(web));
            // The frames that played sound were the old page's.
            app(|app| {
                if let Some(view) = app.views.get_mut(&id) {
                    view.frames.clear();
                    view.ours = false;
                    view.landed.clone_from(&address);
                }
            });
            secure::answered(&id);
            links::forget(&id);
            agents::committed(&id, &address);
            let ours = app(|app| app.views.get(&id).map(|view| view.web.clone()));
            if let Some(ours) = ours.filter(|_| !id.starts_with('~')) {
                page::arrived(&id, &ours, &address);
            }
            emit(json!({ "e": "view", "id": id, "url": address }));
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, web: &WKWebView, _navigation: Option<&WKNavigation>) {
            match who(web) {
                Some(Target::Page(id)) => {
                    let error = app(|app| app.views.get(&id).and_then(|view| view.error.clone()));
                    agents::loaded(&id, error.is_none());
                    let (address, title) = (arrived_at(&id, web), unsafe { web.title() }.map(|title| title.to_string()).unwrap_or_default());
                    emit(json!({ "e": "view", "id": id, "loading": false, "done": true, "ok": error.is_none(), "error": error.map_or(0, |(_, code)| code), "url": address, "title": title }));
                    report_history(web, &id);
                }
                Some(Target::Ui) => log!("interface loaded"),
                None => {}
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed_early(&self, web: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            failed(web, error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed_late(&self, web: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            failed(web, error);
        }

        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        fn challenged(&self, web: &WKWebView, challenge: &NSURLAuthenticationChallenge, answer: &block2::DynBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>) {
            authenticate(web, challenge, answer.copy());
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn crashed(&self, web: &WKWebView) {
            process_ended(web);
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_download(&self, web: &WKWebView, _action: &WKNavigationAction, download: &WKDownload) {
            downloads::started(web, download);
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_download(&self, web: &WKWebView, _response: &WKNavigationResponse, download: &WKDownload) {
            downloads::started(web, download);
        }
    }

    unsafe impl WKUIDelegate for Pages {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create(&self, web: &WKWebView, config: &WKWebViewConfiguration, action: &WKNavigationAction, features: &WKWindowFeatures) -> Option<Retained<WKWebView>> {
            new_window(web, config, action, features)
        }

        #[unsafe(method(webViewDidClose:))]
        fn closed(&self, web: &WKWebView) {
            let Some(id) = page_id(web) else { return };
            if let Some(popup) = id.strip_prefix('~') {
                let _ = popup;
                emit(json!({ "e": "popup", "id": id, "closed": true }));
            } else {
                emit(json!({ "e": "closed", "id": id }));
            }
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(&self, web: &WKWebView, message: &NSString, frame: &WKFrameInfo, done: &block2::DynBlock<dyn Fn()>) {
            let done = done.copy();
            dialog(web, frame, &message.to_string(), Ask::Alert, Box::new(move |_| done.call(())));
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(&self, web: &WKWebView, message: &NSString, frame: &WKFrameInfo, done: &block2::DynBlock<dyn Fn(Bool)>) {
            let done = done.copy();
            dialog(web, frame, &message.to_string(), Ask::Confirm, Box::new(move |answer| done.call((Bool::new(answer.is_some()),))));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(&self, web: &WKWebView, prompt: &NSString, default: Option<&NSString>, frame: &WKFrameInfo, done: &block2::DynBlock<dyn Fn(*mut NSString)>) {
            let done = done.copy();
            let default = default.map(|text| text.to_string()).unwrap_or_default();
            dialog(web, frame, &prompt.to_string(), Ask::Prompt(default), Box::new(move |answer| {
                match answer {
                    Some(text) => {
                        let text = ns(&text);
                        done.call((Retained::as_ptr(&text) as *mut NSString,));
                    }
                    None => done.call((std::ptr::null_mut(),)),
                }
            }));
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn capture(&self, web: &WKWebView, origin: &WKSecurityOrigin, _frame: &WKFrameInfo, kind: WKMediaCaptureType, decide: &block2::DynBlock<dyn Fn(WKPermissionDecision)>) {
            let decide = decide.copy();
            let kind = match kind {
                WKMediaCaptureType::Camera => Permission::Camera,
                WKMediaCaptureType::Microphone => Permission::Microphone,
                _ => Permission::Both,
            };
            ask_permission(web, &origin_text(origin), kind, Box::new(move |allowed| decide.call((if allowed { WKPermissionDecision::Grant } else { WKPermissionDecision::Deny },))));
        }

        #[unsafe(method(webView:requestDeviceOrientationAndMotionPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        fn motion(&self, _web: &WKWebView, _origin: &WKSecurityOrigin, _frame: &WKFrameInfo, decide: &block2::DynBlock<dyn Fn(WKPermissionDecision)>) {
            // A Mac has no motion sensors to speak of.
            decide.call((WKPermissionDecision::Deny,));
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn open_panel(&self, web: &WKWebView, parameters: &WKOpenPanelParameters, _frame: &WKFrameInfo, done: &block2::DynBlock<dyn Fn(*mut NSArray<NSURL>)>) {
            let done = done.copy();
            choose_files(web, unsafe { parameters.allowsMultipleSelection() }, unsafe { parameters.allowsDirectories() }, done);
        }
    }

    unsafe impl WKScriptMessageHandler for Pages {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn heard(&self, _content: &WKUserContentController, message: &WKScriptMessage) {
            heard(message);
        }
    }

    unsafe impl WKDownloadDelegate for Pages {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn destination(&self, download: &WKDownload, response: &NSURLResponse, suggested: &NSString, done: &block2::DynBlock<dyn Fn(*mut NSURL)>) {
            let path = downloads::destination(download, response, &suggested.to_string());
            match path {
                Some(path) => {
                    let url = NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
                    done.call((Retained::as_ptr(&url) as *mut NSURL,));
                }
                None => done.call((std::ptr::null_mut(),)),
            }
        }

        #[unsafe(method(downloadDidFinish:))]
        fn download_done(&self, download: &WKDownload) {
            downloads::ended(download, None, None);
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_failed(&self, download: &WKDownload, error: &NSError, rest: Option<&NSData>) {
            downloads::ended(download, Some(error.code()), rest);
        }
    }

    impl Pages {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe(&self, key: Option<&NSString>, object: Option<&AnyObject>, _change: Option<&NSDictionary>, _context: *mut c_void) {
            let (Some(key), Some(web)) = (key, object.and_then(|object| object.downcast_ref::<WKWebView>())) else { return };
            changed(web, &key.to_string());
        }

        /// macOS 27: a website asks where the Mac is.
        #[unsafe(method(webView:requestGeolocationPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        fn location(&self, web: &WKWebView, origin: &WKSecurityOrigin, _frame: &WKFrameInfo, decide: &block2::DynBlock<dyn Fn(WKPermissionDecision)>) {
            let decide = decide.copy();
            ask_permission(web, &origin_text(origin), Permission::Location, Box::new(move |allowed| decide.call((if allowed { WKPermissionDecision::Grant } else { WKPermissionDecision::Deny },))));
        }

        /// The same, as WebKit asks it before macOS 27. Not tried on those versions here.
        #[unsafe(method(_webView:requestGeolocationPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        fn location_before(&self, web: &WKWebView, origin: &WKSecurityOrigin, _frame: &WKFrameInfo, decide: &block2::DynBlock<dyn Fn(Bool)>) {
            let decide = decide.copy();
            ask_permission(web, &origin_text(origin), Permission::Location, Box::new(move |allowed| decide.call((Bool::new(allowed),))));
        }

        /// A page went to another part of itself, or back through ones it made up: no load to
        /// wait for.
        #[unsafe(method(_webView:navigation:didSameDocumentNavigation:))]
        fn stayed(&self, web: &WKWebView, _navigation: Option<&WKNavigation>, kind: isize) {
            // An anchor, or a step in the history; not the page writing its own history.
            if let Some(id) = page_id(web).filter(|_| kind == 0 || kind == 3) {
                agents::loaded(&id, true);
            }
        }

        /// A download started from WebKit's own right-click menu ("Download Linked File").
        #[unsafe(method(_webView:contextMenuDidCreateDownload:))]
        fn menu_download(&self, web: &WKWebView, download: &WKDownload) {
            downloads::started(web, download);
        }
    }
);

define_class!(
    /// Answers for `drift://`: the interface's files, and Drift's own pages.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftScheme"]
    pub struct Scheme;

    unsafe impl NSObjectProtocol for Scheme {}

    unsafe impl WKURLSchemeHandler for Scheme {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start(&self, web: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            serve(web, task);
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop(&self, _web: &WKWebView, _task: &ProtocolObject<dyn WKURLSchemeTask>) {
            // Every answer is given at once, so there's nothing left to stop.
        }
    }
);

define_class!(
    /// Does what Drift's items in a right-click menu say.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftMenuTarget"]
    pub struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        #[unsafe(method(pick:))]
        fn pick(&self, item: &objc2_app_kit::NSMenuItem) {
            let act = item.representedObject().and_then(|object| object.downcast::<NSString>().ok()).map(|text| text.to_string());
            if let Some(act) = act.and_then(|text| serde_json::from_str::<Value>(&text).ok()) {
                crate::menu::picked(act);
            }
        }
    }
);

// ---------- Navigation ----------

/// Whether a file that a tab has started is to be kept from the owner's folder: an AI tool's tab downloads
/// nothing by itself, nor does one a tool has used. `main` is whether it's the page itself that would
/// have been the file.
fn kept_back(id: &str, main: bool, address: &str) -> bool {
    if agents::owns(id) || fetch::expects(id) {
        // One in a frame can be an advertisement's, and says nothing about what a tool clicked.
        if main || !fetch::expects(id) {
            fetch::missed(id);
        }
        return true;
    }
    let kept = agents::had(id);
    if kept {
        agents::withheld(id, address);
    }
    kept
}

/// Whether a load may go ahead, and tells an AI tool that waits for it if it mayn't.
fn decide_navigation(web: &WKWebView, action: &WKNavigationAction) -> WKNavigationActionPolicy {
    let target = unsafe { action.targetFrame() };
    let main = target.as_ref().is_some_and(|frame| unsafe { frame.isMainFrame() });
    let id = page_id(web);
    let address = util::url_text(unsafe { action.request() }.URL().as_deref());
    // An AI tool may have clicked for a file: that's what this may be.
    if let Some(id) = &id {
        match fetch::caught(id, web, action, &address, target.is_none()) {
            Caught::No => {}
            Caught::Yes => return WKNavigationActionPolicy::Cancel,
            Caught::Made => return WKNavigationActionPolicy::Download,
        }
    }
    let moved = std::cell::Cell::new(false);
    let policy = judge(web, action, &moved);
    if policy != WKNavigationActionPolicy::Allow && main && !moved.get()
        && let Some(id) = id
    {
        later(move || agents::loaded(&id, false));
    }
    policy
}

/// A website can't send a page to one of Drift's own; a link clicked with Command held opens a
/// tab; links to other apps go to them. `moved` is set if the load goes on elsewhere.
fn judge(web: &WKWebView, action: &WKNavigationAction, moved: &std::cell::Cell<bool>) -> WKNavigationActionPolicy {
    let request = unsafe { action.request() };
    let address = util::url_text(request.URL().as_deref());
    let target = who(web);
    let main = unsafe { action.targetFrame() }.is_some_and(|frame| unsafe { frame.isMainFrame() });
    let kind = unsafe { action.navigationType() };
    let source = unsafe { action.sourceFrame() };
    // Where a page goes after a click with one of Drift's keys held is Drift's to open. It comes
    // first, since WebKit takes Option held on a link for wanting to download it.
    let page = match &target {
        Some(Target::Page(id)) if !id.starts_with('~') => Some(id.clone()),
        _ => None,
    };
    if let Some(id) = page.as_ref().filter(|_| main)
        && agents::starting(id, &address)
    {
        return WKNavigationActionPolicy::Cancel;
    }
    // An AI tool's own tab is a tab and nothing more: no glances, no downloads, no other apps.
    let ai = page.as_ref().is_some_and(|id| agents::owns(id));
    let fresh = kind == WKNavigationType::LinkActivated || kind == WKNavigationType::Other;
    if let Some(id) = page.as_ref().filter(|_| main && fresh && !ai)
        && !app(|app| app.views.get(id).is_some_and(|view| view.ours || view.mini))
        && links::caught(id, &address)
    {
        return WKNavigationActionPolicy::Cancel;
    }
    if unsafe { action.shouldPerformDownload() } {
        let whole = source.as_ref().is_some_and(|frame| unsafe { frame.isMainFrame() });
        let kept = page.as_ref().is_some_and(|id| kept_back(id, whole, &address));
        return if kept { WKNavigationActionPolicy::Cancel } else { WKNavigationActionPolicy::Download };
    }
    let Some(Target::Page(id)) = target else {
        // The interface stays on its own page: anything else it's asked to load is a tab.
        if target == Some(Target::Ui) && !address.starts_with(SITE) {
            if main && !address.is_empty() && address != "about:blank" {
                emit(json!({ "e": "open", "urls": [address] }));
            }
            return WKNavigationActionPolicy::Cancel;
        }
        // The bar of a mini window stays what it is too.
        if mini::framed_by(web).is_some() && !address.starts_with(SITE) {
            return WKNavigationActionPolicy::Cancel;
        }
        return WKNavigationActionPolicy::Allow;
    };
    // Trusting a certificate, and going to another app, are the owner's to do, and not a tool's in
    // a tab it was given.
    let acting = agents::acting(&id);
    // The link on Drift's page for a certificate that wasn't trusted.
    if ai || acting {
        if address.starts_with("drift://proceed/") {
            return WKNavigationActionPolicy::Cancel;
        }
    } else if let Some(token) = address.strip_prefix("drift://proceed/") {
        let failed = app(|app| app.views.get_mut(&id).and_then(|view| if view.trust.as_deref() == Some(token) { view.trust.take().and(view.error.clone()) } else { None }));
        if let Some((original, _)) = failed {
            if let Some(host) = util::url(&original).and_then(|url| url.host()) {
                TRUSTED.with(|trusted| trusted.borrow_mut().push(host.to_string()));
                emit(json!({ "e": "doubted", "names": doubtful() }));
            }
            let id = id.clone();
            later(move || web::navigate(&id, &original));
        }
        return WKNavigationActionPolicy::Cancel;
    }
    if is_drift(&address) {
        let ours = app(|app| app.views.get(&id).is_some_and(|view| view.ours));
        // What WebKit says of the frame it came from can be the page before this one, so it goes by
        // the page that's known to have come.
        let within = source.as_ref().is_some_and(|frame| unsafe { frame.isMainFrame() }) && app(|app| app.views.get(&id).is_some_and(|view| view.landed.starts_with(SITE)));
        let allowed = ours || within || kind == WKNavigationType::BackForward || kind == WKNavigationType::Reload;
        if !allowed || !address.starts_with(SITE) {
            log!("page {id}: load of {address} refused");
            return WKNavigationActionPolicy::Cancel;
        }
        return WKNavigationActionPolicy::Allow;
    }
    let scheme = address.split(':').next().unwrap_or("").to_ascii_lowercase();
    // The source of a page, which only Drift shows.
    if scheme == "view-source" {
        let ours = app(|app| app.views.get(&id).is_some_and(|view| view.ours));
        return if ours { WKNavigationActionPolicy::Allow } else { WKNavigationActionPolicy::Cancel };
    }
    if !["http", "https", "about", "data", "blob", "file", "javascript", "chrome-extension", "webkit-extension", ""].contains(&scheme.as_str()) {
        // mailto:, facetime: and the like belong to other apps. Only a click can send there, and only
        // once the owner has said so. A click that a script made up is a link's to WebKit as well.
        if main && kind == WKNavigationType::LinkActivated && !ai && !acting && by_hand(action) {
            let site = source.as_ref().map(|frame| unsafe { frame.securityOrigin().host() }.to_string()).unwrap_or_default();
            later(move || open_outside(&id, &site, &address));
        }
        return WKNavigationActionPolicy::Cancel;
    }
    // Command-click: a tab behind; with Shift, a tab in front. Middle click too.
    let flags = unsafe { action.modifierFlags() };
    let command = flags.contains(objc2_app_kit::NSEventModifierFlags::Command);
    let middle = unsafe { action.buttonNumber() } == 2;
    if kind == WKNavigationType::LinkActivated && (command || middle) && !ai && (scheme == "http" || scheme == "https") {
        let behind = !flags.contains(objc2_app_kit::NSEventModifierFlags::Shift);
        let opener = id.clone();
        later(move || drop(open_tab(&opener, &address, true, behind, None)));
        return WKNavigationActionPolicy::Cancel;
    }
    // A link in a pinned tab or an essential that leaves its site opens over it.
    if main && kind == WKNavigationType::LinkActivated && page.is_some() && links::leaves(&id, &address) {
        return WKNavigationActionPolicy::Cancel;
    }
    if main && !id.starts_with('~') {
        if secure::starting(&id, &address, kind == WKNavigationType::LinkActivated || kind == WKNavigationType::FormSubmitted) {
            moved.set(true);
            return WKNavigationActionPolicy::Cancel;
        }
        web::rescript(&id, &address);
    }
    if main {
        app(|app| {
            if let Some(view) = app.views.get_mut(&id) {
                // Drift's own page for the error is a load like any other to WebKit.
                if !std::mem::take(&mut view.standing) {
                    view.error = None;
                }
            }
        });
    }
    WKNavigationActionPolicy::Allow
}

/// Whether somebody's click or key is behind where a page is going.
fn by_hand(action: &WKNavigationAction) -> bool {
    if web::responds(action, objc2::sel!(_isUserInitiated)) { unsafe { msg_send![action, _isUserInitiated] } } else { true }
}

/// Asks whether a page may hand an address to the app that's for it, and does so if it may. Nothing is
/// asked for a page that's out of sight, or when no app takes such an address.
fn open_outside(id: &str, site: &str, address: &str) {
    let scheme = address.split(':').next().unwrap_or("").to_string();
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    let Some(url) = util::url(address) else { return };
    let Some(program) = workspace.URLForApplicationToOpenURL(&url) else { return log!("no app opens {scheme}: links") };
    if util::quiet() {
        return log!("would ask to open a {scheme}: link outside");
    }
    let shown = app(|app| app.views.get(id).is_some_and(|view| view.shown));
    let window = web::window_of(id).or_else(|| app(|app| app.window.clone()));
    let (Some(window), Some(mtm), true) = (window, MainThreadMarker::new(), shown) else { return };
    if window.attachedSheet().is_some() {
        return;
    }
    let name = program.lastPathComponent().map(|name| name.to_string().trim_end_matches(".app").to_string()).unwrap_or_else(|| "another app".to_string());
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns(&format!("Open {name}?")));
    let who = if site.is_empty() { "This page".to_string() } else { site.to_string() };
    alert.setInformativeText(&ns(&format!("{who} wants to open a link in {name}.")));
    // Not one that Return presses: a page could have somebody typing when it asks.
    alert.addButtonWithTitle(&ns("Open")).setKeyEquivalent(&ns(""));
    alert.addButtonWithTitle(&ns("Cancel"));
    let handler = RcBlock::new(move |response: NSModalResponse| {
        if response == objc2_app_kit::NSAlertFirstButtonReturn {
            workspace.openURL(&url);
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&handler));
}

/// Makes a tab for a page a website or a click opened, and tells the interface. With
/// `config`, WebKit's configuration for it, which keeps the page that opened it as its opener.
pub fn open_tab(opener: &str, address: &str, user: bool, behind: bool, config: Option<&WKWebViewConfiguration>) -> Option<Retained<WebView>> {
    let id = app(|app| app.fresh_id());
    agents::opened(&id, opener);
    if config.is_some() {
        agents::linked(&id, opener);
    }
    // What an AI tool's tab opens is another of its tabs, behind the owner's.
    let ai = agents::adopt(&id, opener);
    let behind = behind || ai.is_some();
    // It belongs to the workspace of the page it came from, sign-ins and all.
    let jar = app(|app| app.jars.get(opener).cloned()).unwrap_or_default();
    crate::jars::put(&id, &jar);
    emit(json!({ "e": "opened", "id": id, "opener": opener, "url": address, "user": user, "behind": behind, "ai": ai, "had": agents::had(&id) }));
    // A page WebKit is waiting for loads by itself, once it has its view.
    let web = web::create_page(&id, if config.is_some() { None } else { Some(address) }, config);
    later(crate::window::arrange);
    web
}

/// A tab for a link chosen from a page's right-click menu, in front or behind.
pub fn open_tab_for(opener: &str, address: &str, behind: bool) {
    open_tab(opener, address, true, behind, None);
}

/// A page asked for a new window, by a link or by script: it gets a tab. The page that asked
/// stays its opener, which sign-in pop-ups rely on.
fn new_window(web: &WKWebView, config: &WKWebViewConfiguration, action: &WKNavigationAction, features: &WKWindowFeatures) -> Option<Retained<WKWebView>> {
    let address = util::url_text(unsafe { action.request() }.URL().as_deref());
    let opener = match who(web)? {
        // The interface opens the bars of the mini windows, and nothing else.
        Target::Ui => return mini::dress(&address, config, MainThreadMarker::new()?),
        Target::Page(id) => id,
    };
    // The Vim keys script asking for something: no window is made for it.
    if web::keys_asked(&opener, &address) {
        return None;
    }
    if agents::glimpse(&opener) || agents::leaving(&opener) || !matches!(fetch::caught(&opener, web, action, &address, true), Caught::No) {
        return None;
    }
    if agents::owns(&opener) {
        // One without an address is blank, for the page to fill in itself.
        let goes = address.is_empty() || drift_mcp::address::web(&address);
        let made = if goes { open_tab(&opener, &address, false, true, Some(config)) } else { None };
        return made.map(Retained::into_super);
    }
    let user = by_hand(action);
    // An extension's pop-up opening a page has done its work: it becomes a plain tab.
    if opener.starts_with('~') {
        if !address.is_empty() {
            emit(json!({ "e": "open", "urls": [address], "popup": true }));
        }
        return None;
    }
    let flags = unsafe { action.modifierFlags() };
    let held = |key| flags.contains(key);
    let (command, shift) = (held(objc2_app_kit::NSEventModifierFlags::Command), held(objc2_app_kit::NSEventModifierFlags::Shift));
    let in_mini = app(|app| app.views.get(&opener).is_some_and(|view| view.mini));
    if !in_mini && links::caught(&opener, &address) {
        return None;
    }
    let by_link = unsafe { action.navigationType() } == WKNavigationType::LinkActivated;
    let shape = mini::wanted(features, user, shift && !command && by_link);
    if shape.is_none() && user && !command && !shift && !in_mini && links::leaves(&opener, &address) {
        return None;
    }
    if let Some(shape) = shape {
        let mtm = MainThreadMarker::new()?;
        let id = app(|app| app.fresh_id());
        agents::opened(&id, &opener);
        agents::linked(&id, &opener);
        let jar = app(|app| app.jars.get(&opener).cloned()).unwrap_or_default();
        crate::jars::put(&id, &jar);
        mini::open(&id, &opener, &shape, mtm);
        emit(json!({ "e": "mini", "id": id, "opener": opener, "url": address, "opened": true, "had": agents::had(&id) }));
        let made = web::create_page(&id, None, Some(config))?;
        mini::fill(&id);
        return Some(Retained::into_super(made));
    }
    let behind = command && !shift;
    let made = open_tab(&opener, &address, user, behind, Some(config))?;
    Some(Retained::into_super(made))
}

/// A load that failed: Drift's own page says why, in place of the page, unless it was only
/// stopped.
fn failed(web: &WKWebView, error: &NSError) {
    let Some(id) = page_id(web) else { return };
    let code = error.code();
    let domain = error.domain().to_string();
    let info = error.userInfo();
    // As an address, or as text, which macOS 27 leaves out.
    let failing = info
        .objectForKey(&ns("NSErrorFailingURLKey"))
        .and_then(|value| value.downcast::<NSURL>().ok())
        .map(|url| util::url_text(Some(&url)))
        .or_else(|| info.objectForKey(&ns("NSErrorFailingURLStringKey")).and_then(|value| value.downcast::<NSString>().ok()).map(|text| text.to_string()));
    let address = failing.unwrap_or_else(|| address_of(web));
    // Stopped, or WebKit handing the load to a download, or a frame load interrupted by a policy
    // change: none of them is a failure to show.
    if domain != "WebKitErrorDomain" && secure::failed(&id, code) {
        return;
    }
    let quiet = (domain == "NSURLErrorDomain" && code == -999) || (domain == "WebKitErrorDomain" && (code == 102 || code == 204));
    if quiet || is_drift(&address) {
        // One that gave way to another isn't the end of it.
        if unsafe { !web.isLoading() } {
            agents::loaded(&id, false);
        }
        emit(json!({ "e": "view", "id": id, "loading": false, "done": true, "ok": !quiet || code == -999, "stayed": quiet, "url": arrived_at(&id, web) }));
        return;
    }
    log!("page {id}: {address} failed: {domain} {code}");
    let certificate = domain == "NSURLErrorDomain" && (-1206..=-1200).contains(&code);
    let token = certificate.then(web::random_word);
    app(|app| {
        if let Some(view) = app.views.get_mut(&id) {
            view.error = Some((address.clone(), code as i64));
            view.trust = token.clone();
            view.standing = true;
        }
    });
    let description = util::error_text(error);
    let page = error_page(&address, &description, token.as_deref());
    if let Some(url) = util::url(&address) {
        unsafe { web.loadSimulatedRequest_responseHTMLString(&NSURLRequest::requestWithURL(&url), &ns(&page)) };
    }
    emit(json!({ "e": "view", "id": id, "loading": false, "done": true, "ok": false, "error": code, "url": address }));
}

/// The page shown in place of one that didn't load.
fn error_page(address: &str, description: &str, proceed: Option<&str>) -> String {
    let host = util::url(address).and_then(|url| url.host()).map(|host| host.to_string()).unwrap_or_else(|| address.to_string());
    let (title, detail) = match proceed {
        Some(_) => ("This connection isn't private".to_string(), format!("{} The certificate {} sent can't be trusted, so someone could be listening in or pretending to be the site.", util::escape_html(description), util::escape_html(&host))),
        None => (format!("Can't open {}", util::escape_html(&host)), util::escape_html(description)),
    };
    let button = match proceed {
        Some(token) => format!("<p class=\"small\"><a href=\"drift://proceed/{token}\">Visit {} anyway</a></p>", util::escape_html(&host)),
        None => "<p><a class=\"button\" href=\"\" onclick=\"location.reload(); return false\">Try again</a></p>".to_string(),
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"light dark\"><title>{title}</title><style>\
         :root {{ color-scheme: light dark; --bg: #f3f3f3; --fg: #1b1b1b; --dim: #6b6b6b; --line: #dcdcdc; }}\
         @media (prefers-color-scheme: dark) {{ :root {{ --bg: #1b1b1b; --fg: #ececec; --dim: #9a9a9a; --line: #333333; }} }}\
         html, body {{ margin: 0; height: 100%; background: var(--bg); color: var(--fg); font: 14px/1.5 -apple-system, system-ui, sans-serif; }}\
         main {{ max-width: 520px; margin: 0 auto; padding: 18vh 32px 0; }} h1 {{ font-size: 20px; font-weight: 600; margin: 0 0 10px; }}\
         p {{ color: var(--dim); margin: 0 0 18px; overflow-wrap: anywhere; }} a {{ color: var(--fg); }} .small {{ font-size: 13px; }}\
         .button {{ display: inline-block; padding: 6px 14px; border: 1px solid var(--line); border-radius: 8px; text-decoration: none; transition: background 0.12s ease-out; }}\
         .button:hover {{ background: color-mix(in srgb, var(--fg) 6%, transparent); }}</style></head>\
         <body><main><h1>{title}</h1><p>{detail}</p><p class=\"small\">{}</p>{button}</main></body></html>",
        util::escape_html(address)
    )
}

/// Whether the owner has let a certificate past for the host in `address`, whichever it was.
pub fn let_past(address: &str) -> bool {
    let host = drift_mcp::address::host(address);
    TRUSTED.with(|trusted| trusted.borrow().iter().any(|each| each.trim_end_matches('.').eq_ignore_ascii_case(host.trim_end_matches('.'))))
}

/// The names of the sites somebody let such a certificate past for, for the interface, which shows none
/// of them as secure.
pub fn doubtful() -> Vec<String> {
    TRUSTED.with(|trusted| trusted.borrow().clone())
}

/// Asks for a name and password, or decides about a certificate.
fn authenticate(web: &WKWebView, challenge: &NSURLAuthenticationChallenge, answer: RcBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>) {
    // WebKit hands over a stand-in that passes messages on, which objc2's checks don't know:
    // the two messages it's sent go straight to the runtime.
    let space: Retained<objc2_foundation::NSURLProtectionSpace> = unsafe { raw_object(challenge, objc2::sel!(protectionSpace)) };
    let failures: isize = unsafe { raw_integer(challenge, objc2::sel!(previousFailureCount)) };
    let method = space.authenticationMethod().to_string();
    let host = space.host().to_string();
    if method == "NSURLAuthenticationMethodServerTrust" {
        let trusted = TRUSTED.with(|trusted| trusted.borrow().contains(&host));
        #[cfg(feature = "trial")]
        let trusted = trusted || crate::trial::vouched(unsafe { msg_send![&*space, serverTrust] }, &host);
        if trusted {
            let trust: *mut c_void = unsafe { msg_send![&*space, serverTrust] };
            if !trust.is_null() {
                let credential: Retained<NSURLCredential> = unsafe { msg_send![NSURLCredential::class(), credentialForTrust: trust] };
                answer.call((NSURLSessionAuthChallengeDisposition::UseCredential, Retained::as_ptr(&credential) as *mut _));
                return;
            }
        }
        answer.call((NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, std::ptr::null_mut()));
        return;
    }
    let asks = ["NSURLAuthenticationMethodHTTPBasic", "NSURLAuthenticationMethodHTTPDigest", "NSURLAuthenticationMethodDefault", "NSURLAuthenticationMethodNTLM"].contains(&method.as_str());
    let shown = page_id(web).is_some_and(|id| app(|app| app.views.get(&id).is_some_and(|view| view.shown)));
    let window = window_for(web);
    let (Some(window), Some(mtm), true, true) = (window, MainThreadMarker::new(), asks, failures < 3) else {
        answer.call((NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, std::ptr::null_mut()));
        return;
    };
    if !shown || page_id(web).is_some_and(|id| agents::owns(&id)) {
        answer.call((NSURLSessionAuthChallengeDisposition::CancelAuthenticationChallenge, std::ptr::null_mut()));
        return;
    }
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns(&format!("Sign in to {host}")));
    let realm = space.realm().map(|realm| realm.to_string()).filter(|realm| !realm.is_empty());
    let secure = space.receivesCredentialSecurely();
    let mut said = match realm {
        Some(realm) => format!("The site says: \u{201c}{realm}\u{201d}."),
        None => String::new(),
    };
    if !secure {
        said.push_str(" Your password will be sent unencrypted.");
    }
    alert.setInformativeText(&ns(said.trim()));
    alert.addButtonWithTitle(&ns("Sign In"));
    alert.addButtonWithTitle(&ns("Cancel"));
    let holder = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(260.0, 54.0)));
    let user = NSTextField::initWithFrame(NSTextField::alloc(mtm), NSRect::new(NSPoint::new(0.0, 30.0), NSSize::new(260.0, 24.0)));
    user.setPlaceholderString(Some(&ns("Name")));
    let password = NSSecureTextField::initWithFrame(NSSecureTextField::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(260.0, 24.0)));
    password.setPlaceholderString(Some(&ns("Password")));
    holder.addSubview(&user);
    holder.addSubview(&password);
    alert.setAccessoryView(Some(&holder));
    alert.window().setInitialFirstResponder(Some(&user));
    let (user_field, password_field) = (user.clone(), password.clone());
    let done = RcBlock::new(move |response: NSModalResponse| {
        if response == objc2_app_kit::NSAlertFirstButtonReturn {
            let credential = NSURLCredential::credentialWithUser_password_persistence(&user_field.stringValue(), &password_field.stringValue(), objc2_foundation::NSURLCredentialPersistence::ForSession);
            answer.call((NSURLSessionAuthChallengeDisposition::UseCredential, Retained::as_ptr(&credential) as *mut _));
        } else {
            answer.call((NSURLSessionAuthChallengeDisposition::CancelAuthenticationChallenge, std::ptr::null_mut()));
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&done));
}

/// Sends a message that answers with an object, without objc2's checks.
unsafe fn raw_object<T: objc2::Message>(to: &NSURLAuthenticationChallenge, selector: objc2::runtime::Sel) -> Retained<T> {
    let send: unsafe extern "C-unwind" fn(*const NSURLAuthenticationChallenge, objc2::runtime::Sel) -> *mut T = unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as unsafe extern "C-unwind" fn()) };
    unsafe { Retained::retain(send(to, selector)).expect("a protection space") }
}

unsafe fn raw_integer(to: &NSURLAuthenticationChallenge, selector: objc2::runtime::Sel) -> isize {
    let send: unsafe extern "C-unwind" fn(*const NSURLAuthenticationChallenge, objc2::runtime::Sel) -> isize = unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as unsafe extern "C-unwind" fn()) };
    unsafe { send(to, selector) }
}

/// The web content process of a page ended: it crashed, or macOS took its memory back. A page in
/// sight loads again (unless it keeps crashing); one out of sight loads when it's next shown.
fn process_ended(web: &WKWebView) {
    match who(web) {
        Some(Target::Ui) => {
            log!("interface process ended; loading it again");
            agents::interface_gone();
            app(|app| app.ui_ready = false);
            unsafe { web.reload() };
        }
        Some(Target::Page(id)) => {
            let now = std::time::Instant::now();
            let (shown, again) = app(|app| {
                let Some(view) = app.views.get_mut(&id) else { return (false, false) };
                let again = view.crashed.is_some_and(|when| now.duration_since(when).as_secs() < 10);
                if view.shown {
                    view.crashed = Some(now);
                } else {
                    view.dead = true;
                }
                (view.shown, again)
            });
            log!("page {id}: web content process ended (shown {shown}, again {again})");
            if shown && again {
                emit(json!({ "e": "view", "id": id, "crashed": true, "loading": false }));
            } else if shown {
                unsafe { web.reload() };
            }
        }
        None => {}
    }
}

/// Tells the interface what a page's history allows.
fn report_history(web: &WKWebView, id: &str) {
    emit(json!({ "e": "view", "id": id, "back": unsafe { web.canGoBack() }, "forward": unsafe { web.canGoForward() } }));
}

/// Says where a page is, now that it may be somewhere else.
fn moved(web: &WKWebView, id: &str) {
    let address = arrived_at(id, web);
    if address.is_empty() {
        return;
    }
    app(|app| {
        if let Some(view) = app.views.get_mut(id) {
            view.landed.clone_from(&address);
        }
    });
    links::swapped(id);
    emit(json!({ "e": "view", "id": id, "url": address }));
}

/// One of the things Drift watches on a web view changed.
fn changed(web: &WKWebView, key: &str) {
    let Some(id) = page_id(web) else { return };
    crate::ext::tab_changed(&id, key);
    match key {
        "title" => {
            let title = unsafe { web.title() }.map(|title| title.to_string()).unwrap_or_default();
            emit(json!({ "e": "view", "id": id, "title": title }));
            crate::rest::titled(&id);
        }
        "URL" => {
            moved(web, &id);
        }
        "canGoBack" | "canGoForward" => report_history(web, &id),
        "loading" => {
            if unsafe { !web.isLoading() } {
                // Sent to another part of the page that's there, it has said so only as it set off.
                let landed = app(|app| app.views.get(&id).map(|view| view.landed.clone())).unwrap_or_default();
                if arrived_at(&id, web) != landed {
                    crate::ext::tab_changed(&id, "URL");
                    moved(web, &id);
                }
                emit(json!({ "e": "view", "id": id, "loading": false }));
            }
        }
        "_isPlayingAudio" => {
            emit(json!({ "e": "view", "id": id, "audible": web::is_playing(web), "muted": web::is_muted(web) }));
        }
        "fullscreenState" => {
            let state = unsafe { web.fullscreenState() };
            let full = state == WKFullscreenState::InFullscreen || state == WKFullscreenState::EnteringFullscreen;
            let was = app(|app| app.views.get(&id).map(|view| view.round));
            let _ = was;
            emit(json!({ "e": "view", "id": id, "fullscreen": full }));
        }
        _ => {}
    }
}

// ---------- What pages' scripts say ----------

fn heard(message: &WKScriptMessage) {
    let Some(web) = (unsafe { message.webView() }) else { return };
    let frame = unsafe { message.frameInfo() };
    let body = unsafe { message.body() };
    let Some(text) = body.downcast_ref::<NSString>().map(|text| text.to_string()) else { return };
    let Ok(said) = serde_json::from_str::<Value>(&text) else { return };
    let world = unsafe { message.world() };
    let world = unsafe { world.name() }.map(|name| name.to_string());
    let main = unsafe { frame.isMainFrame() };
    let origin = unsafe { frame.securityOrigin() };
    let from_drift = unsafe { origin.protocol().to_string() == SCHEME && origin.host().to_string() == "app" };
    let frame_address = util::url_text(unsafe { frame.request() }.URL().as_deref());
    match who(&web) {
        Some(Target::Ui) => {
            // Only the interface's own page in its main frame, in the page's world.
            if main && from_drift && world.is_none() && frame_address.starts_with(SITE) {
                later(move || bridge::command(&Target::Ui, said));
            }
        }
        Some(Target::Page(id)) => {
            if world.as_deref() != Some("drift") {
                return;
            }
            let word = |name: &str| said.get(name).and_then(Value::as_str).unwrap_or("").to_string();
            match word("k").as_str() {
                "click" | "armed" | "disarm" if !id.starts_with('~') => links::clicked(&id, &said),
                "icon" if main => emit(json!({ "e": "view", "id": id, "icon": word("url") })),
                "size" if main && id.starts_with("~popup") => {
                    let size = |name: &str| said.get(name).and_then(Value::as_f64).unwrap_or(0.0).clamp(0.0, 4000.0);
                    emit(json!({ "e": "popup", "id": id, "w": size("w"), "h": size("h") }));
                }
                "con" => agents::console(&id, &said),
                "hover" => {
                    let url = word("url");
                    let shown = app(|app| app.views.get(&id).is_some_and(|view| view.shown));
                    if shown {
                        links::hovered(&id, &url);
                        emit(json!({ "e": "hover", "id": id, "url": url }));
                    }
                }
                "media" => {
                    app(|app| {
                        if let Some(view) = app.views.get_mut(&id)
                            && view.frames.len() < 64 {
                                view.frames.push(frame.retain());
                            }
                    });
                    web::frame_plays(&id, &frame);
                }
                "ctx" => {
                    if let Some(view) = app(|app| app.views.get(&id).map(|view| view.web.clone())) {
                        *view.ivars().clicked.borrow_mut() = Some(said.clone());
                    }
                }
                // One of Drift's own pages asking for something: only from Drift's own page, in
                // the tab's main frame.
                "up" if main && from_drift && frame_address.starts_with(SITE) => {
                    let landed = app(|app| app.views.get(&id).map(|view| view.landed.clone())).filter(|landed| landed.starts_with(SITE));
                    if let (Some(landed), Ok(asked)) = (landed, serde_json::from_str::<Value>(&word("m")))
                        && bridge::may(&landed, &asked)
                    {
                        later(move || bridge::command(&Target::Page(id), asked));
                    }
                }
                _ => {}
            }
        }
        // The bar of a mini window may move its own window, and nothing else.
        None => {
            if let Some(id) = mini::framed_by(&web).filter(|_| main && from_drift && world.is_none() && frame_address.starts_with(SITE)) {
                mini::asked(&id, &said);
            }
        }
    }
}

// ---------- drift:// ----------

fn serve(web: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
    let request = unsafe { task.request() };
    let address = util::url_text(request.URL().as_deref());
    let document = util::url_text(request.mainDocumentURL().as_deref());
    let is_ui = who(web) == Some(Target::Ui) || mini::framed_by(web).is_some();
    // A page in a tab may have Drift's files only for one of Drift's own pages, and never the
    // interface's.
    let allowed = document.starts_with(SITE) || (document.is_empty() && address.starts_with(SITE));
    let found = if allowed { bridge::asset(&address, !is_ui) } else { None };
    let Some(url) = request.URL() else { return };
    let (status, kind, body): (isize, &str, std::borrow::Cow<'static, [u8]>) = match found {
        Some((kind, body)) => (200, kind, body),
        None => {
            log!("drift file refused or missing: {address} for {document}");
            (404, "text/plain; charset=utf-8", std::borrow::Cow::Borrowed(b"Not found"))
        }
    };
    let headers = NSDictionary::from_slices(&[&*ns("Content-Type"), &*ns("Cache-Control"), &*ns("Access-Control-Allow-Origin")], &[&*ns(kind), &*ns("no-cache"), &*ns("drift://app")]);
    let response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(NSHTTPURLResponse::alloc(), &url, status, Some(&ns("HTTP/1.1")), Some(&headers));
    let Some(response) = response else { return };
    unsafe {
        task.didReceiveResponse(&response);
        task.didReceiveData(&NSData::with_bytes(&body));
        task.didFinish();
    }
}

// ---------- Dialogs ----------

/// The window a page's dialogs go on.
fn window_for(web: &WKWebView) -> Option<Retained<objc2_app_kit::NSWindow>> {
    page_id(web).and_then(|id| web::window_of(&id)).or_else(|| app(|app| app.window.clone()))
}

enum Ask {
    Alert,
    Confirm,
    Prompt(String),
}

/// A page's alert, confirm or prompt, as a sheet on the window. A page out of sight is answered
/// at once, as if dismissed, so a tab in the background can't hold the window.
fn dialog(web: &WKWebView, frame: &WKFrameInfo, message: &str, ask: Ask, done: Box<dyn Fn(Option<String>)>) {
    if let Some(id) = page_id(web).filter(|id| agents::owns(id)) {
        agents::dialog(&id, message, !matches!(ask, Ask::Alert));
        return done(None);
    }
    let shown = match who(web) {
        Some(Target::Page(id)) => app(|app| app.views.get(&id).is_some_and(|view| view.shown)),
        _ => false,
    };
    let (window, mtm) = (window_for(web), MainThreadMarker::new());
    let (Some(window), Some(mtm), true) = (window, mtm, shown) else {
        return done(None);
    };
    if window.attachedSheet().is_some() {
        return done(None);
    }
    let origin = unsafe { frame.securityOrigin() };
    let host = unsafe { origin.host() }.to_string();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns(&if host.is_empty() { "This page says".to_string() } else { format!("{host} says") }));
    let shortened: String = message.chars().take(2000).collect();
    alert.setInformativeText(&ns(&shortened));
    alert.addButtonWithTitle(&ns("OK"));
    if !matches!(ask, Ask::Alert) {
        alert.addButtonWithTitle(&ns("Cancel"));
    }
    let field = match &ask {
        Ask::Prompt(default) => {
            let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(260.0, 24.0)));
            field.setStringValue(&ns(default));
            alert.setAccessoryView(Some(&field));
            alert.window().setInitialFirstResponder(Some(&field));
            Some(field)
        }
        _ => None,
    };
    alert.setAlertStyle(NSAlertStyle::Informational);
    let handler = RcBlock::new(move |response: NSModalResponse| {
        if response == objc2_app_kit::NSAlertFirstButtonReturn {
            done(Some(field.as_ref().map(|field| field.stringValue().to_string()).unwrap_or_default()));
        } else {
            done(None);
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&handler));
}

/// A file picker for a page's `<input type=file>`, as a sheet.
fn choose_files(web: &WKWebView, many: bool, folders: bool, done: RcBlock<dyn Fn(*mut NSArray<NSURL>)>) {
    // Which files a page gets is the owner's to say, and not a tool's.
    if page_id(web).is_some_and(|id| agents::owns(&id) || agents::acting(&id)) {
        return done.call((std::ptr::null_mut(),));
    }
    let (window, mtm) = (window_for(web), MainThreadMarker::new());
    let (Some(window), Some(mtm)) = (window, mtm) else {
        return done.call((std::ptr::null_mut(),));
    };
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setAllowsMultipleSelection(many);
    panel.setCanChooseDirectories(folders);
    panel.setCanChooseFiles(true);
    let chosen = panel.clone();
    let handler = RcBlock::new(move |response: NSModalResponse| {
        if response == objc2_app_kit::NSModalResponseOK {
            let urls = chosen.URLs();
            done.call((Retained::as_ptr(&urls) as *mut _,));
        } else {
            done.call((std::ptr::null_mut(),));
        }
    });
    panel.beginSheetModalForWindow_completionHandler(&window, &handler);
}

// ---------- Permissions ----------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Camera,
    Microphone,
    Both,
    Location,
}

impl Permission {
    pub fn number(self) -> i64 {
        match self {
            Permission::Microphone => 1,
            Permission::Camera => 2,
            Permission::Location => 3,
            Permission::Both => 4,
        }
    }

    pub fn name(number: i64) -> &'static str {
        match number {
            1 => "Microphone",
            2 => "Camera",
            3 => "Location",
            4 => "Camera and microphone",
            _ => "Other",
        }
    }

    fn asking(self) -> &'static str {
        match self {
            Permission::Microphone => "use your microphone",
            Permission::Camera => "use your camera",
            Permission::Both => "use your camera and microphone",
            Permission::Location => "know your location",
        }
    }
}

pub fn origin_text(origin: &WKSecurityOrigin) -> String {
    let (protocol, host, port) = unsafe { (origin.protocol().to_string(), origin.host().to_string(), origin.port()) };
    if port > 0 { format!("{protocol}://{host}:{port}") } else { format!("{protocol}://{host}") }
}

/// What has been decided for websites: `[{ kind, origin, allowed }]`, kept in permissions.json.
pub fn decided() -> Vec<Value> {
    bridge::stored("permissions").as_array().cloned().unwrap_or_default()
}

/// Asks whether a website may use something, unless it was decided before; remembers the answer.
fn ask_permission(web: &WKWebView, origin: &str, kind: Permission, decide: Box<dyn Fn(bool)>) {
    // An AI tool's tab asks for nothing, whatever the site has been allowed.
    if page_id(web).is_some_and(|id| agents::owns(&id)) {
        return decide(false);
    }
    let known = decided().into_iter().find(|entry| entry.get("origin").and_then(Value::as_str) == Some(origin) && entry.get("kind").and_then(Value::as_i64) == Some(kind.number()));
    if let Some(allowed) = known.and_then(|entry| entry.get("allowed").and_then(Value::as_bool)) {
        return decide(allowed);
    }
    let shown = page_id(web).is_some_and(|id| app(|app| app.views.get(&id).is_some_and(|view| view.shown)));
    let (window, mtm) = (window_for(web), MainThreadMarker::new());
    let (Some(window), Some(mtm), true) = (window, mtm, shown) else { return decide(false) };
    if window.attachedSheet().is_some() {
        return decide(false);
    }
    let host = util::url(origin).and_then(|url| url.host()).map(|host| host.to_string()).unwrap_or_else(|| origin.to_string());
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns(&format!("{host} wants to {}", kind.asking())));
    alert.setInformativeText(&ns("You can change this later in Drift's settings, under Privacy."));
    alert.addButtonWithTitle(&ns("Allow"));
    alert.addButtonWithTitle(&ns("Don\u{2019}t Allow"));
    let origin = origin.to_string();
    let handler = RcBlock::new(move |response: NSModalResponse| {
        let allowed = response == objc2_app_kit::NSAlertFirstButtonReturn;
        let mut list = decided();
        list.retain(|entry| !(entry.get("origin").and_then(Value::as_str) == Some(origin.as_str()) && entry.get("kind").and_then(Value::as_i64) == Some(kind.number())));
        list.push(json!({ "kind": kind.number(), "origin": origin, "allowed": allowed }));
        bridge::save("permissions", &Value::Array(list));
        decide(allowed);
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&handler));
}

// ---------- Right-click menus ----------

/// Adds Drift's items to WebKit's menu for a right click on a link or an image: tabs in place of
/// windows, glancing and splitting.
pub fn fill_menu(web: &WebView, menu: &NSMenu) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(id) = page_id(web) else { return };
    let clicked = web.ivars().clicked.borrow_mut().take().unwrap_or(Value::Null);
    let link = clicked.get("link").and_then(Value::as_str).filter(|link| link.starts_with("http:") || link.starts_with("https:")).map(str::to_string);
    let image = clicked.get("image").and_then(Value::as_str).filter(|image| image.starts_with("http:") || image.starts_with("https:") || image.starts_with("data:")).map(str::to_string);
    let items = menu.itemArray();
    let find = |name: &str| items.iter().position(|item| item.identifier().is_some_and(|identifier| identifier.to_string() == name));
    let in_glance = id.starts_with('~');
    if let (Some(link), Some(at)) = (link.as_ref(), find("WKMenuItemIdentifierOpenLinkInNewWindow")) {
        menu.removeItemAtIndex(at as isize);
        let mut place = at as isize;
        for (title, act) in [("Open Link in New Tab", "tab"), ("Open Link in Background Tab", "background"), ("Open Link in Split View", "split"), ("Glance at Link", "glance")] {
            if in_glance && act == "glance" {
                continue;
            }
            let item = web::menu_item(title, json!({ "do": act, "url": link, "id": id }), mtm);
            menu.insertItem_atIndex(&item, place);
            place += 1;
        }
    }
    let items = menu.itemArray();
    let find = |name: &str| items.iter().position(|item| item.identifier().is_some_and(|identifier| identifier.to_string() == name));
    if let (Some(image), Some(at)) = (image.as_ref(), find("WKMenuItemIdentifierOpenImageInNewWindow")) {
        menu.removeItemAtIndex(at as isize);
        let item = web::menu_item("Open Image in New Tab", json!({ "do": "tab", "url": image, "id": id }), mtm);
        menu.insertItem_atIndex(&item, at as isize);
    }
    // Frames and media in windows of their own aren't how Drift works.
    for name in ["WKMenuItemIdentifierOpenFrameInNewWindow", "WKMenuItemIdentifierOpenMediaInNewWindow"] {
        let items = menu.itemArray();
        if let Some(at) = items.iter().position(|item| item.identifier().is_some_and(|identifier| identifier.to_string() == name)) {
            menu.removeItemAtIndex(at as isize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_on_its_way_is_not_the_one_on_show() {
        let bank = || "https://bank.example:81/".to_string();
        assert_eq!(there("https://evil.example/", bank(), true), "https://evil.example/");
        assert_eq!(there("https://evil.example/", "https://evil.example/#two".to_string(), false), "https://evil.example/#two");
        assert_eq!(there("", bank(), true), "");
    }
}
