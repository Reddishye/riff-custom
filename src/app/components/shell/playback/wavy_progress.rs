//! Material 3 wavy progress, as in the illogical-impulse media controls: the
//! played part is a wave in the primary color that flattens when paused, the
//! rest a rounded track ending in a stop dot.
//!
//! It only draws; the seek bar laid over it still handles input.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene, gsk};

const THICKNESS: f32 = 4.0;
/// Gap between the played part and the remaining track.
const GAP: f32 = 4.0;
const AMPLITUDE: f32 = THICKNESS * 0.6;
const WAVELENGTH: f32 = 44.0;
/// Radians per second the wave travels.
const PHASE_SPEED: f64 = 2.5;
const HEIGHT: i32 = 16;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct WavyProgress {
        /// Where the progress is heading; `fraction` eases towards it, since
        /// the position only updates once a second.
        pub target: Cell<f64>,
        pub fraction: Cell<f64>,
        pub playing: Cell<bool>,
        /// 0 = flat, 1 = full wave; eased towards `playing`.
        pub wave: Cell<f64>,
        pub phase: Cell<f64>,
        pub last_frame: Cell<i64>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for WavyProgress {
        const NAME: &'static str = "WavyProgress";
        type Type = super::WavyProgress;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("wavyprogress");
        }
    }

    impl ObjectImpl for WavyProgress {}

    impl WidgetImpl for WavyProgress {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Horizontal => (0, 0, -1, -1),
                _ => (HEIGHT, HEIGHT, -1, -1),
            }
        }

        fn map(&self) {
            self.parent_map();
            self.obj().sync_ticking();
        }

        fn unmap(&self) {
            if let Some(tick) = self.tick.take() {
                tick.remove();
            }
            self.parent_unmap();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let width = widget.width() as f32;
            if width <= 0.0 {
                return;
            }
            let center = widget.height() as f32 / 2.0;
            let primary = widget.color();
            #[allow(deprecated)]
            let track = widget
                .style_context()
                .lookup_color("ii_progress_track")
                .unwrap_or_else(|| primary.with_alpha(primary.alpha() * 0.3));

            let fill = (self.fraction.get().clamp(0.0, 1.0) as f32) * width;
            let amplitude = AMPLITUDE * self.wave.get() as f32;
            let phase = self.phase.get() as f32;

            // Played part: a stroked wave with round caps.
            let start = THICKNESS / 2.0;
            if fill > start {
                let builder = gsk::PathBuilder::new();
                let wave_y = |x: f32| {
                    center + amplitude * (std::f32::consts::TAU * x / WAVELENGTH + phase).sin()
                };
                builder.move_to(start, wave_y(start));
                let mut x = start + 1.0;
                while x < fill {
                    builder.line_to(x, wave_y(x));
                    x += 1.0;
                }
                builder.line_to(fill, wave_y(fill));
                let stroke = gsk::Stroke::new(THICKNESS);
                stroke.set_line_cap(gsk::LineCap::Round);
                stroke.set_line_join(gsk::LineJoin::Round);
                snapshot.append_stroke(&builder.to_path(), &stroke, &primary);
            }

            // Remaining track.
            let track_start = (fill + GAP + THICKNESS / 2.0).min(width);
            let track_width = width - track_start;
            if track_width > 0.0 {
                let rect = graphene::Rect::new(
                    track_start,
                    center - THICKNESS / 2.0,
                    track_width,
                    THICKNESS,
                );
                snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(rect, THICKNESS / 2.0));
                snapshot.append_color(&track, &rect);
                snapshot.pop();
            }

            // Stop dot at the end.
            let dot = graphene::Rect::new(width - THICKNESS, center - THICKNESS / 2.0, THICKNESS, THICKNESS);
            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(dot, THICKNESS / 2.0));
            snapshot.append_color(&primary, &dot);
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct WavyProgress(ObjectSubclass<imp::WavyProgress>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for WavyProgress {
    fn default() -> Self {
        glib::Object::builder().build()
    }
}

impl WavyProgress {
    pub fn set_fraction(&self, fraction: f64) {
        let imp = self.imp();
        let fraction = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
        imp.target.set(fraction);
        // Seeks and track changes jump; only playback glides.
        let jump = (imp.fraction.get() - fraction).abs() > 0.02 || imp.tick.borrow().is_none();
        if jump {
            imp.fraction.set(fraction);
            self.queue_draw();
        }
    }

    pub fn set_playing(&self, playing: bool) {
        self.imp().playing.set(playing);
        self.sync_ticking();
    }

    /// Ticks while the wave moves or is still settling flat.
    fn sync_ticking(&self) {
        let imp = self.imp();
        let wanted = self.is_mapped() && (imp.playing.get() || imp.wave.get() > 0.0);
        if !wanted || imp.tick.borrow().is_some() {
            return;
        }
        imp.last_frame.set(0);
        let id = self.add_tick_callback(|widget, clock| {
            let imp = widget.imp();
            let now = clock.frame_time();
            let last = imp.last_frame.replace(now);
            let dt = if last > 0 {
                (now - last) as f64 / 1_000_000.0
            } else {
                0.0
            };
            imp.phase
                .set((imp.phase.get() + dt * PHASE_SPEED) % std::f64::consts::TAU);
            let target = if imp.playing.get() { 1.0 } else { 0.0 };
            let step = dt / 0.35;
            let wave = imp.wave.get();
            let next = if wave < target {
                (wave + step).min(target)
            } else {
                (wave - step).max(target)
            };
            imp.wave.set(next);
            let shown = imp.fraction.get();
            imp.fraction
                .set(shown + (imp.target.get() - shown) * (dt * 6.0).min(1.0));
            widget.queue_draw();
            if !imp.playing.get() && next <= 0.0 {
                imp.tick.take();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
        imp.tick.replace(Some(id));
    }
}
