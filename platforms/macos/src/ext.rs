//! Extensions. Filled in once WebKit's extension support has been tried with the ones Drift
//! offers; for now none are loaded.

use objc2::MainThreadMarker;
use objc2_web_kit::WKWebViewConfiguration;
use serde_json::{Value, json};

pub fn start(_mtm: MainThreadMarker) {}

pub fn attach(_config: &WKWebViewConfiguration) {}

pub fn set_front(id: Option<String>) {
    crate::app::app(|app| app.front = id);
}

pub fn list(answer: impl FnOnce(Value) + 'static) {
    answer(json!([]));
}

pub fn tell_list() {}

pub fn install(_id: String, _store: String, answer: impl FnOnce(Value) + 'static) {
    answer(json!({ "error": "Extensions aren't available yet." }));
}

pub fn change(_id: String, _on: Option<bool>, answer: impl FnOnce(Value) + 'static) {
    answer(json!(false));
}

pub fn popup(_id: &str, answer: impl FnOnce(Value) + 'static) {
    answer(Value::Null);
}

pub fn close_popup() {}
