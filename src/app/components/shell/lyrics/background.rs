//! The lyrics backdrop: the album art, heavily blurred and slowly turning,
//! tinted with the window background so text stays readable in any palette.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

use crate::app::components::shell::art_backdrop::blurred_texture;

/// The art is blurred once at this size; each frame only rotates it.
const BLURRED_SIZE: f32 = 256.0;
const BLUR_RADIUS: f64 = 28.0;
/// Degrees per second for the fastest layer.
const SPIN_SPEED: f64 = 4.0;
/// (size relative to the widget's diagonal, spin multiplier, x, y offset,
/// soft edges). The base layer always covers the widget whatever its
/// rotation; the others are soft blobs, so no straight edge ever shows.
const LAYERS: [(f32, f64, f32, f32, bool); 3] = [
    (1.15, 1.0, 0.0, 0.0, false),
    (0.9, -1.6, -0.25, 0.3, true),
    (0.75, 2.2, 0.3, -0.25, true),
];

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct LyricsBackground {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub blurred: RefCell<Option<gdk::Texture>>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
        pub angle: Cell<f64>,
        pub last_frame: Cell<i64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LyricsBackground {
        const NAME: &'static str = "LyricsBackground";
        type Type = super::LyricsBackground;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("lyricsbackground");
        }
    }

    impl ObjectImpl for LyricsBackground {}

    impl WidgetImpl for LyricsBackground {
        fn map(&self) {
            self.parent_map();
            self.obj().start_spinning();
        }

        fn unmap(&self) {
            if let Some(tick) = self.tick.take() {
                tick.remove();
            }
            self.parent_unmap();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (w, h) = (widget.width() as f32, widget.height() as f32);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let bounds = graphene::Rect::new(0.0, 0.0, w, h);
            snapshot.push_clip(&bounds);

            if self.blurred.borrow().is_none() {
                if let Some(art) = self.texture.borrow().as_ref() {
                    let blurred = blurred_texture(&*widget, art, BLURRED_SIZE, BLUR_RADIUS, None);
                    self.blurred.replace(blurred);
                }
            }
            if let Some(texture) = self.blurred.borrow().as_ref() {
                let diagonal = (w * w + h * h).sqrt();
                for (size, speed, ox, oy, soft) in LAYERS {
                    let side = diagonal * size;
                    let rect = graphene::Rect::new(-side / 2.0, -side / 2.0, side, side);
                    snapshot.save();
                    snapshot.translate(&graphene::Point::new(
                        w / 2.0 + ox * w,
                        h / 2.0 + oy * h,
                    ));
                    snapshot.rotate((self.angle.get() * speed % 360.0) as f32);
                    if soft {
                        // Alpha mask: opaque middle fading out before the
                        // texture's edges.
                        snapshot.push_mask(gsk::MaskMode::Alpha);
                        let opaque = gdk::RGBA::new(1.0, 1.0, 1.0, 1.0);
                        snapshot.append_radial_gradient(
                            &rect,
                            &graphene::Point::zero(),
                            side / 2.0,
                            side / 2.0,
                            0.0,
                            1.0,
                            &[
                                gsk::ColorStop::new(0.0, opaque),
                                gsk::ColorStop::new(0.45, opaque),
                                gsk::ColorStop::new(0.95, opaque.with_alpha(0.0)),
                            ],
                        );
                        snapshot.pop();
                        snapshot.append_texture(texture, &rect);
                        snapshot.pop();
                    } else {
                        snapshot.append_texture(texture, &rect);
                    }
                    snapshot.restore();
                }
            }

            // The CSS background color, laid over the art as a tint.
            let tint = widget.color();
            snapshot.append_color(&tint, &bounds);
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct LyricsBackground(ObjectSubclass<imp::LyricsBackground>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for LyricsBackground {
    fn default() -> Self {
        glib::Object::builder().build()
    }
}

impl LyricsBackground {
    pub fn set_texture(&self, texture: Option<gdk::Texture>) {
        self.imp().texture.replace(texture);
        self.imp().blurred.replace(None);
        self.queue_draw();
    }

    fn start_spinning(&self) {
        let imp = self.imp();
        if imp.tick.borrow().is_some() {
            return;
        }
        imp.last_frame.set(0);
        let id = self.add_tick_callback(|widget, clock| {
            let imp = widget.imp();
            let now = clock.frame_time();
            let last = imp.last_frame.replace(now);
            if last > 0 && imp.texture.borrow().is_some() {
                let dt = (now - last) as f64 / 1_000_000.0;
                imp.angle.set((imp.angle.get() + dt * SPIN_SPEED) % 3600.0);
                widget.queue_draw();
            }
            glib::ControlFlow::Continue
        });
        imp.tick.replace(Some(id));
    }
}
