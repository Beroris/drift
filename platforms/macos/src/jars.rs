//! Workspaces with sign-ins of their own.
//!
//! Each has a "jar": a website data store of its own, named after the profile and the jar, so
//! what a site keeps in one is out of sight of the others. Tabs without a jar share the usual
//! store. A page a website opens keeps the store of the page that opened it.

use crate::app::app;
use crate::util::{self, ns};
use crate::{bridge, log, private, web};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_foundation::{NSDate, NSError, NSUUID};
use objc2_web_kit::WKWebsiteDataStore;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static STORES: RefCell<HashMap<String, Retained<WKWebsiteDataStore>>> = RefCell::new(HashMap::new());
}

/// The file that says which jars there are, so all of them can be cleared.
const LIST: &str = "jars";

pub fn valid(jar: &str) -> bool {
    jar.strip_prefix("space-").is_some_and(|rest| (1..=40).contains(&rest.len()) && rest.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()))
}

fn uuid(jar: &str) -> Retained<NSUUID> {
    let name = web::uuid_of(&format!("{}\n{jar}", util::data_dir().to_string_lossy()));
    NSUUID::initWithUUIDString(NSUUID::alloc(), &ns(&name)).unwrap_or_default()
}

fn listed() -> Vec<String> {
    bridge::stored(LIST).as_array().into_iter().flatten().filter_map(Value::as_str).filter(|jar| valid(jar)).map(str::to_string).collect()
}

/// Says which jar a tab that's about to be made belongs to.
pub fn put(id: &str, jar: &str) {
    app(|app| if valid(jar) { app.jars.insert(id.to_string(), jar.to_string()) } else { app.jars.remove(id) });
}

/// Which jar a tab belongs to, or nothing for the one everybody shares.
pub fn of(id: &str) -> String {
    app(|app| app.jars.get(id).cloned()).unwrap_or_default()
}

/// Where the pages of a jar keep things. The one everybody shares for none.
pub fn store(jar: &str, mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    if !valid(jar) {
        return web::data_store(mtm);
    }
    if let Some(store) = STORES.with(|stores| stores.borrow().get(jar).cloned()) {
        return store;
    }
    let store = if private::is() {
        unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) }
    } else {
        let mut all = listed();
        if !all.iter().any(|each| each == jar) {
            all.push(jar.to_string());
            bridge::save(LIST, &json!(all));
        }
        unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&uuid(jar), mtm) }
    };
    #[cfg(feature = "trial")]
    crate::trial::furnish(&store);
    STORES.with(|stores| stores.borrow_mut().insert(jar.to_string(), store.clone()));
    store
}

/// The store a tab's page uses.
pub fn store_of(id: &str, mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    store(&of(id), mtm)
}

/// Every jar's store.
pub fn all(mtm: MainThreadMarker) -> Vec<Retained<WKWebsiteDataStore>> {
    let names = if private::is() { STORES.with(|stores| stores.borrow().keys().cloned().collect()) } else { listed() };
    names.iter().map(|jar| store(jar, mtm)).collect()
}

/// Throws a jar away, with all it holds, once its workspace has gone or given it up.
pub fn remove(jar: String, answer: impl FnOnce(Value) + 'static) {
    let Some(mtm) = MainThreadMarker::new().filter(|_| valid(&jar)) else { return answer(json!(false)) };
    if !private::is() && !listed().contains(&jar) {
        return answer(json!(true));
    }
    let store = store(&jar, mtm);
    let answer = RefCell::new(Some(answer));
    let emptied = RcBlock::new(move || {
        STORES.with(|stores| stores.borrow_mut().remove(&jar));
        if !private::is() {
            bridge::save(LIST, &json!(listed().into_iter().filter(|each| *each != jar).collect::<Vec<_>>()));
            // Its folder goes too, once WebKit has let go of it. Empty as it is, one that stays
            // does no harm.
            let id = uuid(&jar);
            crate::app::after(2_000, move || {
                let gone = RcBlock::new(|error: *mut NSError| {
                    if let Some(error) = unsafe { error.as_ref() } {
                        log!("jars: a folder stays: {}", util::error_text(error));
                    }
                });
                if let Some(mtm) = MainThreadMarker::new() {
                    unsafe { WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(&id, &gone, mtm) };
                }
            });
        }
        if let Some(answer) = answer.borrow_mut().take() {
            answer(json!(true));
        }
    });
    unsafe { store.removeDataOfTypes_modifiedSince_completionHandler(&WKWebsiteDataStore::allWebsiteDataTypes(mtm), &NSDate::distantPast(), &emptied) };
}

#[cfg(test)]
mod tests {
    use super::valid;

    #[test]
    fn names_are_checked() {
        assert!(valid("space-s1"));
        assert!(!valid(""));
        assert!(!valid("space-"));
        assert!(!valid("space-../x"));
        assert!(!valid("other-s1"));
    }
}
