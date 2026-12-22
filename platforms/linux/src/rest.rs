//! Whether a page that's been left alone can be closed to give its memory back. The interface
//! decides when to ask.

use crate::app::{self, app};
use crate::{downloads, mini};
use webkit::MediaCaptureState;
use webkit::prelude::*;

/// Whether a page is in use, though nobody may be looking at it.
pub fn busy(id: &str) -> bool {
    if app(|app| app.views.get(id).is_some_and(|view| view.shown || view.going.is_some() || view.mini)) || mini::opened_by(id) {
        return true;
    }
    let Some(sheet) = app::sheet(id) else { return false };
    // A call, or something being recorded.
    let on = |state: MediaCaptureState| state != MediaCaptureState::None;
    sheet.is_playing_audio() || on(sheet.camera_capture_state()) || on(sheet.microphone_capture_state()) || on(sheet.display_capture_state()) || downloads::from(id)
}
