//! Where the pages are, and which view a point in the window belongs to.
//!
//! The interface says where each page goes in the pixels its page measures in, which are device
//! pixels: it multiplies by `devicePixelRatio`. AppKit places views in points with the origin at
//! the top left of a flipped view. Everything here is in points, converted once when a layout
//! arrives, so a Retina screen and an ordinary one place pages alike.
//!
//! The rules for which view gets a click are the Windows host's (`App::at` in app.rs there).

use serde_json::Value;

/// A rectangle in points, from the top left of the window's content.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
}

/// A page on the screen: which one, where, and how far its corners are rounded, in points.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub id: String,
    pub rect: Rect,
    pub round: f64,
    /// The size the page itself keeps while the pane changes, so it's laid out once.
    pub held: Option<(f64, f64)>,
    /// The page, laid out at its `held` size, is drawn smaller to fit the pane, rather than cut
    /// off: a glance on its way out of a link. It can't be clicked meanwhile.
    pub fit: bool,
    /// How solid it is: 1 hides all behind it, 0 shows none of it.
    pub fade: f64,
    /// A glance at rest: under the interface, as any page is, rather than over it.
    pub under: bool,
}

/// Which view something is meant for.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Target {
    /// The interface.
    Ui,
    /// A page, by the name the interface knows it by.
    Page(String),
}

/// What the interface last said about the window: where pages go, what lies over them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub panes: Vec<Pane>,
    /// Parts of the window where the interface lies over a page, such as the sidebar slid out.
    pub covers: Vec<Rect>,
    /// The interface has something open over the pages and gets every click.
    pub overlay: bool,
    /// The page being used in the brain view, which gets its own clicks although the view is open.
    pub using: Option<String>,
    /// A page shown over the others: a click anywhere outside it is the interface's.
    pub only: Option<String>,
    /// Where the window's three buttons go: the left end and the middle of the interface's top
    /// row, in points. None hides them.
    pub lights: Option<(f64, f64)>,
    /// Where a page goes when it has the window to itself.
    pub area: Option<Rect>,
}

fn number(value: &Value, name: &str) -> f64 {
    value.get(name).and_then(Value::as_f64).filter(|number| number.is_finite()).unwrap_or(0.0)
}

fn rect(value: &Value, scale: f64) -> Rect {
    Rect { x: number(value, "x") / scale, y: number(value, "y") / scale, w: number(value, "w") / scale, h: number(value, "h") / scale }
}

impl Layout {
    /// Reads a `layout` command. `scale` is what the interface multiplied by: the `scale` it sent
    /// if it sent one, else the window's backing scale.
    pub fn read(message: &Value, backing: f64) -> Layout {
        let scale = message.get("scale").and_then(Value::as_f64).filter(|scale| *scale > 0.1 && scale.is_finite()).unwrap_or(backing).max(0.1);
        let list = |name: &str| message.get(name).and_then(Value::as_array).cloned().unwrap_or_default();
        let panes = list("panes")
            .iter()
            .map(|pane| {
                let truth = |name: &str| pane.get(name).and_then(Value::as_bool).unwrap_or(false);
                Pane {
                    id: pane.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                    rect: rect(pane, scale),
                    round: number(pane, "r") / scale,
                    held: pane.get("sw").map(|_| (number(pane, "sw") / scale, number(pane, "sh") / scale)).filter(|(w, h)| *w > 0.0 && *h > 0.0),
                    fit: truth("fit"),
                    fade: pane.get("fade").and_then(Value::as_f64).filter(|fade| fade.is_finite()).map_or(1.0, |fade| fade.clamp(0.0, 1.0)),
                    under: truth("under"),
                }
            })
            .collect();
        let covers = list("covers").iter().map(|cover| rect(cover, scale)).collect();
        let lights = message.get("lights").filter(|lights| lights.is_object()).map(|lights| (number(lights, "x") / scale, number(lights, "y") / scale));
        Layout {
            panes,
            covers,
            overlay: message.get("overlay").and_then(Value::as_bool).unwrap_or(false),
            using: message.get("using").and_then(Value::as_str).map(str::to_string),
            only: message.get("only").and_then(Value::as_str).map(str::to_string),
            lights,
            area: message.get("area").filter(|area| area.is_object()).map(|area| rect(area, scale)).filter(|area| !area.is_empty()),
        }
    }

    /// What's at a place in the window: the page showing there, or the interface. `exists` says
    /// whether a page has a view yet; one still being made can't take a click.
    pub fn at(&self, x: f64, y: f64, exists: impl Fn(&str) -> bool) -> Target {
        if self.overlay {
            let using = self.using.as_ref().filter(|id| self.only.is_none() && exists(id) && !self.covers.iter().any(|cover| cover.contains(x, y)));
            let here = using.filter(|id| self.panes.iter().any(|pane| pane.id == **id && pane.rect.contains(x, y)));
            return here.map_or(Target::Ui, |id| Target::Page(id.clone()));
        }
        // A page shown over everything, such as a pop-up, is over the interface too.
        if let Some(only) = self.only.as_ref() {
            // One on the move isn't there to be clicked yet.
            let pane = self.panes.iter().find(|pane| pane.id == *only && !pane.fit && pane.rect.contains(x, y));
            // A glance at rest is under the interface, as any page is.
            let covered = pane.is_some_and(|pane| pane.under) && self.covers.iter().any(|cover| cover.contains(x, y));
            let inside = pane.is_some() && !covered && exists(only);
            return if inside { Target::Page(only.clone()) } else { Target::Ui };
        }
        if self.covers.iter().any(|cover| cover.contains(x, y)) {
            return Target::Ui;
        }
        self.panes.iter().rev().find(|pane| !pane.fit && pane.rect.contains(x, y) && exists(&pane.id) && self.only.as_ref().is_none_or(|only| *only == pane.id)).map_or(Target::Ui, |pane| Target::Page(pane.id.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(scale: f64) -> Value {
        let s = scale;
        json!({
            "panes": [
                { "id": "a", "x": 248.0 * s, "y": 8.0 * s, "w": 600.0 * s, "h": 700.0 * s, "r": 0 },
                { "id": "g", "x": 300.0 * s, "y": 50.0 * s, "w": 400.0 * s, "h": 400.0 * s, "r": 12.0 * s },
            ],
            "covers": [{ "x": 0, "y": 0, "w": 250.0 * s, "h": 720.0 * s }],
            "overlay": false,
            "only": null,
        })
    }

    #[test]
    fn reads_device_pixels_as_points() {
        for scale in [1.0, 2.0, 1.5] {
            let layout = Layout::read(&sample(scale), scale);
            assert_eq!(layout.panes[0].rect, Rect { x: 248.0, y: 8.0, w: 600.0, h: 700.0 });
            assert_eq!(layout.panes[1].round, 12.0);
            assert_eq!(layout.covers[0].w, 250.0);
        }
    }

    #[test]
    fn a_scale_in_the_message_wins_over_the_window() {
        let mut message = sample(2.0);
        message["scale"] = json!(2.0);
        let layout = Layout::read(&message, 1.0);
        assert_eq!(layout.panes[0].rect.x, 248.0);
    }

    #[test]
    fn the_top_page_takes_the_click() {
        let layout = Layout::read(&sample(2.0), 2.0);
        let all = |_: &str| true;
        assert_eq!(layout.at(310.0, 60.0, all), Target::Page("g".into()));
        assert_eq!(layout.at(800.0, 600.0, all), Target::Page("a".into()));
        // Under the cover (the sidebar), the interface.
        assert_eq!(layout.at(249.0, 100.0, all), Target::Ui);
        // Outside every pane.
        assert_eq!(layout.at(900.0, 712.0, all), Target::Ui);
        // A page that has no view yet can't take it.
        assert_eq!(layout.at(310.0, 60.0, |id: &str| id != "g"), Target::Page("a".into()));
    }

    #[test]
    fn overlay_and_only() {
        let mut layout = Layout::read(&sample(1.0), 1.0);
        layout.overlay = true;
        assert_eq!(layout.at(800.0, 600.0, |_: &str| true), Target::Ui);
        layout.overlay = false;
        layout.only = Some("g".into());
        assert_eq!(layout.at(310.0, 60.0, |_: &str| true), Target::Page("g".into()));
        // Outside the page shown over everything: the interface, even over another page.
        assert_eq!(layout.at(800.0, 600.0, |_: &str| true), Target::Ui);
    }

    #[test]
    fn a_page_in_use_on_its_card_has_its_own_clicks() {
        let mut message = sample(2.0);
        message["overlay"] = json!(true);
        message["using"] = json!("a");
        message["panes"][0]["fit"] = json!(true);
        let mut layout = Layout::read(&message, 2.0);
        let all = |_: &str| true;
        assert_eq!(layout.at(800.0, 600.0, all), Target::Page("a".into()));
        // Off its card, under the sidebar, and before it has a view, the interface.
        assert_eq!(layout.at(860.0, 600.0, all), Target::Ui);
        assert_eq!(layout.at(249.0, 100.0, all), Target::Ui);
        assert_eq!(layout.at(800.0, 600.0, |_: &str| false), Target::Ui);
        layout.only = Some("g".into());
        assert_eq!(layout.at(800.0, 600.0, all), Target::Ui);
    }

    #[test]
    fn edges_are_half_open() {
        let rect = Rect { x: 10.0, y: 10.0, w: 5.0, h: 5.0 };
        assert!(rect.contains(10.0, 10.0));
        assert!(!rect.contains(15.0, 12.0));
        assert!(rect.contains(14.99, 14.99));
    }

    #[test]
    fn lights() {
        let mut message = sample(2.0);
        message["lights"] = json!({ "x": 16, "y": 40 });
        assert_eq!(Layout::read(&message, 2.0).lights, Some((8.0, 20.0)));
        message["lights"] = Value::Null;
        assert_eq!(Layout::read(&message, 2.0).lights, None);
    }
}
