//! A spectrum wave, like the illogical-impulse media widget's: a soft filled
//! curve rising from the bottom. It follows the real audio when Riff plays it
//! on this device, and breathes on its own when playing elsewhere.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

use riff_audio_engine::analyzer::{levels_at, BANDS};

/// Neighbours averaged into each point, as ii does.
const SMOOTHING: usize = 2;
/// Per-second rates at which levels rise and fall.
const ATTACK: f32 = 18.0;
const DECAY: f32 = 5.0;
/// The back layer trails the front one, for depth.
const TRAIL: f32 = 2.5;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct WaveVisualizer {
        pub front: RefCell<[f32; BANDS]>,
        pub back: RefCell<[f32; BANDS]>,
        pub playing: Cell<bool>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
        pub last_frame: Cell<i64>,
        pub started: Cell<Option<Instant>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for WaveVisualizer {
        const NAME: &'static str = "WaveVisualizer";
        type Type = super::WaveVisualizer;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("wavevisualizer");
        }
    }

    impl ObjectImpl for WaveVisualizer {}

    impl WidgetImpl for WaveVisualizer {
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
            let (w, h) = (widget.width() as f32, widget.height() as f32);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let color = widget.color();
            draw_layer(snapshot, &self.back.borrow(), w, h, 0.85, &color.with_alpha(0.18));
            draw_layer(snapshot, &self.front.borrow(), w, h, 1.0, &color.with_alpha(0.42));
        }
    }
}

fn smoothed(levels: &[f32; BANDS]) -> [f32; BANDS] {
    let mut out = [0.0; BANDS];
    for (i, value) in out.iter_mut().enumerate() {
        let from = i.saturating_sub(SMOOTHING);
        let to = (i + SMOOTHING).min(BANDS - 1);
        *value = levels[from..=to].iter().sum::<f32>() / (to - from + 1) as f32;
    }
    out
}

/// A filled curve through the levels, fading towards the bottom.
fn draw_layer(
    snapshot: &gtk::Snapshot,
    levels: &[f32; BANDS],
    w: f32,
    h: f32,
    scale: f32,
    color: &gdk::RGBA,
) {
    let points = smoothed(levels);
    if points.iter().all(|p| *p < 0.005) {
        return;
    }
    let y = |v: f32| h - v.clamp(0.0, 1.0) * h * scale;
    let x = |i: usize| i as f32 * w / (BANDS - 1) as f32;
    let builder = gsk::PathBuilder::new();
    builder.move_to(0.0, h);
    builder.line_to(0.0, y(points[0]));
    // Quadratic segments through midpoints make a smooth curve.
    for i in 1..BANDS {
        let (px, py) = (x(i - 1), y(points[i - 1]));
        let (cx, cy) = (x(i), y(points[i]));
        builder.quad_to(px, py, (px + cx) / 2.0, (py + cy) / 2.0);
    }
    builder.line_to(w, y(points[BANDS - 1]));
    builder.line_to(w, h);
    builder.close();
    let path = builder.to_path();

    snapshot.push_fill(&path, gsk::FillRule::Winding);
    snapshot.append_linear_gradient(
        &graphene::Rect::new(0.0, 0.0, w, h),
        &graphene::Point::new(0.0, 0.0),
        &graphene::Point::new(0.0, h),
        &[
            gsk::ColorStop::new(0.0, *color),
            gsk::ColorStop::new(1.0, color.with_alpha(color.alpha() * 0.25)),
        ],
    );
    snapshot.pop();
}


/// Gentle motion for when the audio is not available here (another device
/// plays it): bass-heavy, slowly shifting.
fn simulated(t: f32) -> [f32; BANDS] {
    let mut levels = [0.0; BANDS];
    let beat = 0.5 + 0.5 * (t * std::f32::consts::TAU * 1.9).sin().max(0.0).powf(3.0);
    for (i, level) in levels.iter_mut().enumerate() {
        let f = i as f32;
        let tilt = 1.0 - f / BANDS as f32 * 0.55;
        let ripple = 0.5
            + 0.25 * (t * 2.3 + f * 0.55).sin()
            + 0.15 * (t * 3.7 + f * 1.3).sin();
        *level = (tilt * ripple * (0.55 + 0.45 * beat)).clamp(0.0, 1.0);
    }
    levels
}

glib::wrapper! {
    pub struct WaveVisualizer(ObjectSubclass<imp::WaveVisualizer>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for WaveVisualizer {
    fn default() -> Self {
        glib::Object::builder().build()
    }
}

impl WaveVisualizer {
    pub fn set_playing(&self, playing: bool) {
        self.imp().playing.set(playing);
        self.sync_ticking();
    }

    /// Ticks while playing, and until the wave has settled after a pause.
    fn sync_ticking(&self) {
        let imp = self.imp();
        if !self.is_mapped() || imp.tick.borrow().is_some() {
            return;
        }
        let settled = imp.front.borrow().iter().all(|l| *l < 0.005);
        if !imp.playing.get() && settled {
            return;
        }
        imp.last_frame.set(0);
        if imp.started.get().is_none() {
            imp.started.set(Some(Instant::now()));
        }
        let id = self.add_tick_callback(|widget, clock| {
            let imp = widget.imp();
            let now = clock.frame_time();
            let last = imp.last_frame.replace(now);
            let dt = if last > 0 {
                ((now - last) as f32 / 1_000_000.0).min(0.1)
            } else {
                0.0
            };

            let target = if imp.playing.get() {
                levels_at(Instant::now()).unwrap_or_else(|| {
                    let t = imp.started.get().map_or(0.0, |s| s.elapsed().as_secs_f32());
                    simulated(t)
                })
            } else {
                [0.0; BANDS]
            };

            let mut settled = true;
            {
                let mut front = imp.front.borrow_mut();
                let mut back = imp.back.borrow_mut();
                for i in 0..BANDS {
                    let rate = if target[i] > front[i] { ATTACK } else { DECAY };
                    front[i] += (target[i] - front[i]) * (rate * dt).min(1.0);
                    back[i] += (front[i] - back[i]) * (TRAIL * dt).min(1.0);
                    settled &= front[i] < 0.005 && back[i] < 0.005;
                }
            }
            widget.queue_draw();
            if !imp.playing.get() && settled {
                imp.tick.take();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
        imp.tick.replace(Some(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothing_averages_neighbours_and_keeps_flat_input() {
        let flat = [0.5; BANDS];
        assert!(smoothed(&flat).iter().all(|v| (v - 0.5).abs() < 1e-6));
        let mut spike = [0.0; BANDS];
        spike[10] = 1.0;
        let out = smoothed(&spike);
        // Spread over 2 * SMOOTHING + 1 points.
        assert!((out[10] - 0.2).abs() < 1e-6);
        assert!((out[8] - 0.2).abs() < 1e-6 && out[7] == 0.0);
    }

    #[test]
    fn simulated_levels_stay_in_range() {
        for step in 0..200 {
            let levels = simulated(step as f32 * 0.05);
            assert!(levels.iter().all(|l| (0.0..=1.0).contains(l)));
        }
    }
}
