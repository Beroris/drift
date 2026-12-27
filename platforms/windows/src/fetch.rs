//! Files AI tools download: only while the owner allows it, and only from the sites they've listed.
//!
//! What may be fetched is decided in `drift_mcp::downloads`, the same on every system. The owner's
//! switch and list are kept in a file of their own, apart from the other settings, on this PC only.

use crate::{agents, bridge, log};
use drift_mcp::downloads::Rules;
use serde_json::Value;
use std::cell::RefCell;

/// The file the owner's rules are kept in.
const KEPT: &str = "ai-downloads";

thread_local! {
    static RULES: RefCell<Option<Rules>> = const { RefCell::new(None) };
}

fn rules<T>(act: impl FnOnce(&mut Rules) -> T) -> T {
    RULES.with(|rules| act(rules.borrow_mut().get_or_insert_with(|| Rules::from(&bridge::stored(KEPT)))))
}

/// The rules, for the interface and Settings to show.
pub fn shown() -> Value {
    rules(|rules| rules.kept())
}

fn keep() {
    bridge::save(KEPT, &shown());
    agents::tell();
}

/// The owner changed something in Settings. `Err` says what was wrong with it.
pub fn change(what: &Value) -> Result<(), &'static str> {
    rules(|rules| rules.change(what))?;
    log!("ai downloads: the owner changed the rules");
    keep();
    Ok(())
}

/// The owner's answer about an address a site's files come from.
pub fn answer(site: &str, from: &str, yes: bool) {
    if rules(|rules| rules.answer(site, from, yes)) {
        keep();
    }
}
