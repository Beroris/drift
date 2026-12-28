//! The two widgets the window is made of: a sheet, which is a web view, and the stage the sheets
//! are laid out on.
//!
//! GTK sends the mouse to the topmost widget that says it contains the place it's at. A sheet
//! answers that by asking the window what's there, so the interface can lie over every page and
//! still let clicks through wherever a page shows.

use crate::app::{Target, app};
use crate::util::Rect;
use gtk::glib;
use gtk::graphene;
use gtk::gsk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::{Cell, RefCell};

/// Where a sheet is on its stage.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    /// What of it is seen.
    pub rect: Rect,
    /// How large the page itself is, which may be more than is seen while a pane slides.
    pub size: (f64, f64),
    /// How far its corners are rounded off.
    pub round: f64,
    /// The page is drawn smaller, to the width of what's seen, rather than cut to it.
    pub fit: bool,
    /// How solid it's drawn, from 0 to 1. A page nobody is to see is still drawn, at 0, so the
    /// engine goes on painting it.
    pub fade: f64,
}

impl Spot {
    pub fn new(rect: Rect) -> Self {
        Self { rect, size: (rect.w, rect.h), round: 0.0, fit: false, fade: 1.0 }
    }

    /// How large it's drawn against how large the page is.
    pub fn scale(&self) -> f64 {
        if self.fit && self.size.0 > 0.0 { (self.rect.w / self.size.0).max(0.001) } else { 1.0 }
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Sheet {
        pub target: RefCell<Option<Target>>,
        /// None fills the stage.
        pub spot: Cell<Option<Spot>>,
        /// How far in from each edge of its stage it stays, left, top, right and bottom, for a
        /// page whose window is all it has to fit. Its corners are rounded off by the last.
        pub inset: Cell<Option<[f64; 5]>>,
        /// In a window that isn't the main one, where nothing lies over it.
        pub alone: Cell<bool>,
        /// Its tab has let go of it, and it was an AI tool's or had been.
        pub over: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Sheet {
        const NAME: &'static str = "DriftSheet";
        type Type = super::Sheet;
        type ParentType = webkit::WebView;
    }

    impl ObjectImpl for Sheet {}

    impl WidgetImpl for Sheet {
        // The one thing a sheet does differently from a web view.
        fn contains(&self, x: f64, y: f64) -> bool {
            let sheet = self.obj();
            if x < 0.0 || y < 0.0 || x >= f64::from(sheet.width()) || y >= f64::from(sheet.height()) {
                return false;
            }
            if self.alone.get() {
                return true;
            }
            let (left, top, scale) = self.spot.get().map_or((0.0, 0.0, 1.0), |spot| (spot.rect.x, spot.rect.y, spot.scale()));
            let target = self.target.borrow();
            target.as_ref().is_some_and(|target| crate::app::try_at(left + x * scale, top + y * scale).as_ref() == Some(target))
        }
    }

    #[derive(Default)]
    pub struct Stage;

    #[glib::object_subclass]
    impl ObjectSubclass for Stage {
        const NAME: &'static str = "DriftStage";
        type Type = super::Stage;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("stage");
        }
    }

    impl ObjectImpl for Stage {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_overflow(gtk::Overflow::Hidden);
        }

        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Stage {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            // The sheets take what they're given.
            let mut child = self.obj().first_child();
            while let Some(each) = child {
                each.measure(gtk::Orientation::Horizontal, -1);
                child = each.next_sibling();
            }
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let mut child = self.obj().first_child();
            while let Some(each) = child {
                child = each.next_sibling();
                let spot = each.downcast_ref::<super::Sheet>().and_then(|sheet| {
                    if let Some([left, top, right, bottom, round]) = sheet.imp().inset.get() {
                        let rect = Rect { x: left, y: top, w: (f64::from(width) - left - right).max(1.0), h: (f64::from(height) - top - bottom).max(1.0) };
                        sheet.imp().spot.set(Some(Spot { round, ..Spot::new(rect) }));
                    }
                    sheet.imp().spot.get()
                });
                match spot {
                    None => each.allocate(width, height, -1, None),
                    Some(spot) => {
                        // Up to a whole unit, so no gap opens at the far edges. What's over is cut.
                        let (w, h) = (whole(spot.size.0), whole(spot.size.1));
                        let mut to = gsk::Transform::new().translate(&graphene::Point::new(spot.rect.x as f32, spot.rect.y as f32));
                        if spot.fit {
                            to = to.scale(spot.scale() as f32, spot.scale() as f32);
                        }
                        each.allocate(w, h, -1, Some(to));
                    }
                }
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let stage = self.obj();
            let mut child = stage.first_child();
            while let Some(each) = child {
                child = each.next_sibling();
                if !each.is_child_visible() {
                    continue;
                }
                let Some(spot) = each.downcast_ref::<super::Sheet>().and_then(|sheet| sheet.imp().spot.get()) else {
                    stage.snapshot_child(&each, snapshot);
                    continue;
                };
                let seen = graphene::Rect::new(spot.rect.x as f32, spot.rect.y as f32, spot.rect.w as f32, spot.rect.h as f32);
                if spot.fade < 1.0 {
                    snapshot.push_opacity(spot.fade);
                }
                if spot.round > 0.0 {
                    snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(seen, spot.round as f32));
                } else {
                    snapshot.push_clip(&seen);
                }
                stage.snapshot_child(&each, snapshot);
                snapshot.pop();
                if spot.fade < 1.0 {
                    snapshot.pop();
                }
            }
        }
    }

    fn whole(size: f64) -> i32 {
        ((size - 0.01).ceil() as i32).max(1)
    }
}

// The bindings don't offer web views as something to build on. Nothing more is needed than that
// the class starts out as a web view's own, which GObject sees to.
unsafe impl IsSubclassable<imp::Sheet> for webkit::WebView {}
unsafe impl IsSubclassable<imp::Sheet> for webkit::WebViewBase {}

glib::wrapper! {
    pub struct Sheet(ObjectSubclass<imp::Sheet>)
        @extends webkit::WebView, webkit::WebViewBase, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

glib::wrapper! {
    pub struct Stage(ObjectSubclass<imp::Stage>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// What a sheet is made with that can't be changed after.
pub struct Making<'a> {
    pub session: &'a webkit::NetworkSession,
    pub context: &'a webkit::WebContext,
    pub manager: &'a webkit::UserContentManager,
    pub settings: &'a webkit::Settings,
    pub policies: Option<&'a webkit::WebsitePolicies>,
    /// The page that opened it, which it stays in touch with.
    pub related: Option<&'a Sheet>,
}

impl Sheet {
    pub fn new(target: Target, making: Making) -> Self {
        let mut building = glib::Object::builder::<Sheet>().property("user-content-manager", making.manager).property("settings", making.settings);
        // One that's related to another is in its session and context already.
        building = match making.related {
            Some(related) => building.property("related-view", related.upcast_ref::<webkit::WebView>()),
            None => building.property("network-session", making.session).property("web-context", making.context),
        };
        if let Some(policies) = making.policies {
            building = building.property("website-policies", policies);
        }
        let sheet = building.build();
        sheet.imp().target.replace(Some(target));
        sheet
    }

    /// Its tab lets go of it. See [`Sheet::over`].
    pub fn let_go(&self, over: bool) {
        self.imp().over.set(over);
    }

    /// Whether it was an AI tool's page, or had been, and its tab has let go of it. The engine may let a page run
    /// on for a moment after that, when its tab may have another already. It goes nowhere, and what it starts is
    /// nobody's.
    pub fn over(&self) -> bool {
        self.imp().over.get()
    }

    pub fn target(&self) -> Option<Target> {
        self.imp().target.borrow().clone()
    }

    pub fn spot(&self) -> Option<Spot> {
        self.imp().spot.get()
    }

    pub fn set_spot(&self, spot: Option<Spot>) {
        if self.imp().spot.replace(spot) != spot
            && let Some(stage) = self.parent()
        {
            stage.queue_allocate();
            stage.queue_draw();
        }
    }

    /// Has it take every click inside it, in a window of its own, or not.
    pub fn set_alone(&self, alone: bool) {
        self.imp().alone.set(alone);
    }

    /// Has it follow the size of its stage, this far in from the edges.
    pub fn set_inset(&self, inset: Option<[f64; 5]>) {
        self.imp().inset.set(inset);
        if inset.is_none() {
            self.imp().spot.set(None);
        }
        if let Some(stage) = self.parent() {
            stage.queue_allocate();
            stage.queue_draw();
        }
    }
}

impl Default for Stage {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Stage {
    /// Puts a page under the interface, in front of the other pages.
    pub fn add_page(&self, sheet: &Sheet, under: Option<&Sheet>) {
        sheet.set_child_visible(false);
        match under {
            Some(under) => sheet.insert_before(self, Some(under)),
            None => sheet.insert_before(self, None::<&gtk::Widget>),
        }
    }

    /// Puts a sheet over everything on the stage.
    pub fn add_over(&self, sheet: &Sheet) {
        sheet.insert_before(self, None::<&gtk::Widget>);
    }
}

/// The sheet a widget is, or is inside of.
pub fn sheet_of(widget: Option<gtk::Widget>) -> Option<Sheet> {
    let widget = widget?;
    widget.downcast_ref::<Sheet>().cloned().or_else(|| widget.ancestor(Sheet::static_type()).and_downcast())
}

/// The window's own state isn't to be held while a widget may ask for it.
pub fn target_of(widget: Option<gtk::Widget>) -> Option<Target> {
    sheet_of(widget).and_then(|sheet| sheet.target()).filter(|target| *target == Target::Ui || app(|app| app.view(target).is_some()))
}
