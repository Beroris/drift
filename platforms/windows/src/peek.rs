//! Letting the engine draw a page that nobody can see, for a moment, so that a picture can be
//! taken of it or something on it can be measured.
//!
//! The engine draws only a page it's told can be seen, and the developer tools' pictures wait for
//! a drawing that never comes otherwise. So the page is told it can be seen while its visual is
//! made wholly clear: the engine draws it, and nothing changes on the screen, whether the page is
//! behind the one in front, the window is covered, or it's minimised. Once nothing needs it any
//! more it goes back to how it was, or stays drawn if it has come in front meanwhile.

use crate::app::{Target, app};
use crate::log;
use std::cell::RefCell;
use std::collections::HashMap;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller;
use windows::Win32::Graphics::DirectComposition::{IDCompositionDesktopDevice, IDCompositionEffect, IDCompositionVisual2};

thread_local! {
    /// How many things need each page drawn that otherwise wouldn't be.
    static HELD: RefCell<HashMap<String, u32>> = RefCell::new(HashMap::new());
}

/// What letting a page be drawn needs.
struct Parts {
    controller: ICoreWebView2Controller,
    visual: IDCompositionVisual2,
    device: Option<IDCompositionDesktopDevice>,
    /// It's drawn already: shown in a pane of a window that can be seen.
    drawn: bool,
}

fn parts(id: &str) -> Option<Parts> {
    app(|app| {
        let device = app.device.clone();
        let away = app.away;
        app.view(&Target::Page(id.to_string())).filter(|view| !view.mini).map(|view| Parts { controller: view.controller.clone(), visual: view.visual.clone(), device, drawn: view.shown && !away })
    })
}

/// Whether [`hold`] would change nothing for a page.
pub fn drawn(id: &str) -> bool {
    parts(id).is_none_or(|parts| parts.drawn)
}

/// Has page `id` drawn until [`release`] is called as many times as this was. Says whether it
/// will be: false for a page that has gone, or one in a window of its own.
pub fn hold(id: &str) -> bool {
    let Some(parts) = parts(id) else { return false };
    let first = HELD.with(|held| {
        let mut held = held.borrow_mut();
        let count = held.entry(id.to_string()).or_insert(0);
        *count += 1;
        *count == 1
    });
    if first && !parts.drawn {
        unsafe {
            if let Some(device) = &parts.device {
                if let Ok(clear) = device.CreateEffectGroup() {
                    let _ = clear.SetOpacity2(0.0);
                    let _ = parts.visual.SetEffect(&clear);
                }
                let _ = device.Commit();
            }
            let _ = parts.controller.SetIsVisible(true);
        }
        log!("page {id}: drawn out of sight");
    }
    true
}

/// Lets go of what [`hold`] took.
pub fn release(id: &str) {
    let last = HELD.with(|held| {
        let mut held = held.borrow_mut();
        match held.get_mut(id) {
            Some(count) if *count > 1 => {
                *count -= 1;
                false
            }
            Some(_) => {
                held.remove(id);
                true
            }
            None => false,
        }
    });
    if last {
        settle(id);
    }
}

/// Whether something holds a page drawn: the window's own arranging leaves it be meanwhile.
pub fn held(id: &str) -> bool {
    HELD.with(|held| held.borrow().contains_key(id))
}

/// Puts a page back as the window has it now: drawn and as solid as its pane says if it's in
/// sight, out of sight if it isn't.
fn settle(id: &str) {
    let Some(parts) = parts(id) else { return };
    let fade = app(|app| app.views.get(id).map_or(1.0, |view| view.fade));
    unsafe {
        if let Some(device) = &parts.device {
            match device.CreateEffectGroup().ok().filter(|_| fade < 1.0) {
                Some(group) => {
                    let _ = group.SetOpacity2(fade.max(0.0));
                    let _ = parts.visual.SetEffect(&group);
                }
                None => {
                    let _ = parts.visual.SetEffect(None::<&IDCompositionEffect>);
                }
            }
            let _ = device.Commit();
        }
        if !parts.drawn {
            let _ = parts.controller.SetIsVisible(false);
        }
    }
}
