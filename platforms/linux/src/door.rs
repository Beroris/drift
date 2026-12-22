//! A way in for tests: a socket in the profile's folder that runs a script in the interface or in a
//! page and says what came of it.
//!
//! It's only made with both `DRIFT_TEST` and `DRIFT_DATA_DIR` set, so a copy somebody browses with
//! never has one. Tests read through it. What they do, they do with a real mouse and keyboard.
//!
//! One JSON object to a line. `{"ui": "script"}`, `{"page": "id", "script": "..."}`, or
//! `{"pages": true}` for where each page is.

use crate::app::{self, app};
use crate::{log, util};
use crate::view;
use gtk::gio::prelude::*;
use gtk::prelude::WidgetExt;
use gtk::{gio, glib};
use serde_json::{Value, json};

pub fn open() {
    if !util::quiet() || !util::apart() {
        return;
    }
    let path = util::data_dir().join(if crate::private::is() { "door-private" } else { "door" });
    let _ = std::fs::remove_file(&path);
    let service = gio::SocketService::new();
    if let Err(error) = service.add_address(&gio::UnixSocketAddress::new(&path), gio::SocketType::Stream, gio::SocketProtocol::Default, None::<&glib::Object>) {
        return log!("door: {error}");
    }
    service.connect_incoming(|_, connection, _| {
        let connection = connection.clone();
        glib::spawn_future_local(async move {
            let lines = gio::DataInputStream::new(&connection.input_stream());
            while let Ok(Some(line)) = lines.read_line_utf8_future(glib::Priority::DEFAULT).await {
                let said = asked(&serde_json::from_str(&line).unwrap_or_default()).await;
                if connection.output_stream().write_all_future(format!("{said}\n").into_bytes(), glib::Priority::DEFAULT).await.is_err() {
                    break;
                }
            }
        });
        true
    });
    service.start();
    // Kept for as long as Drift runs.
    std::mem::forget(service);
}

async fn asked(message: &Value) -> Value {
    if message.get("pages").is_some() {
        return app(|app| json!({
            "focus": format!("{:?}", app.focus),
            "overlay": app.overlay,
            "only": app.only,
            "scale": app.scale,
            "pages": app.views.iter().map(|(id, view)| json!({
                "id": id, "address": view.address, "shown": view.shown, "mapped": view.sheet.is_mapped(), "place": place(&view.sheet),
                "before": webkit::prelude::WebViewExt::back_forward_list(&view.sheet).map(|list| list.back_list().iter().filter_map(|item| item.uri()).map(|uri| uri.to_string()).collect::<Vec<_>>()),
            })).collect::<Vec<_>>(),
        }));
    }
    let (sheet, script) = match message.get("ui").and_then(Value::as_str) {
        Some(script) => (app(|app| app.ui.as_ref().map(|ui| ui.sheet.clone())), script),
        None => (message.get("page").and_then(Value::as_str).and_then(app::sheet), message.get("script").and_then(Value::as_str).unwrap_or("")),
    };
    let Some(sheet) = sheet else { return Value::Null };
    let (tell, told) = later();
    view::run(&sheet, script, None, tell);
    told.await
}

/// Where a web view was really put: left, top, width and height.
fn place(sheet: &crate::stage::Sheet) -> [f32; 4] {
    let bounds = sheet.parent().and_then(|stage| sheet.compute_bounds(&stage));
    bounds.map_or([0.0; 4], |at| [at.x(), at.y(), at.width(), at.height()])
}

/// A value that arrives later, for the one place that waits for one.
fn later() -> (impl FnOnce(Value) + 'static, impl Future<Output = Value>) {
    use std::{cell::RefCell, rc::Rc, task::{Poll, Waker}};
    let slot: Rc<RefCell<(Option<Value>, Option<Waker>)>> = Rc::default();
    let filled = slot.clone();
    let tell = move |value| {
        let mut slot = filled.borrow_mut();
        slot.0 = Some(value);
        if let Some(waker) = slot.1.take() {
            waker.wake();
        }
    };
    let told = std::future::poll_fn(move |context| {
        let mut slot = slot.borrow_mut();
        match slot.0.take() {
            Some(value) => Poll::Ready(value),
            None => {
                slot.1 = Some(context.waker().clone());
                Poll::Pending
            }
        }
    });
    (tell, told)
}
