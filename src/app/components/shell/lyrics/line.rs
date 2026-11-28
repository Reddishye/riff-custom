//! One lyrics line, drawn by hand: GTK CSS cannot fill text partially, so the
//! dimmed layout is drawn first and the bright one on top, clipped to how
//! much of each syllable has been sung.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};
use libadwaita::prelude::*;

use riff_api::lyrics::{syllable_progress, LineKind, LyricLine, Syllable, VocalGroup};

/// Inactive lines are drawn this much smaller than the active one.
const INACTIVE_SCALE: f32 = 0.94;
const BACKGROUND_SCALE: f64 = 0.62;
const BACKGROUND_GAP: i32 = 6;
const DIM_ALPHA: f32 = 0.30;
const STATIC_ALPHA: f32 = 0.85;
const MAX_BLUR: f32 = 3.0;
const INTERLUDE_DOT: f32 = 12.0;
const INTERLUDE_GAP: f32 = 10.0;
const INTERLUDE_HEIGHT: f32 = 44.0;

/// A syllable's byte range in its layout's text, and its timing.
pub struct Segment {
    start: i32,
    last_char: i32,
    start_ms: u32,
    end_ms: u32,
}

pub struct GroupLayout {
    layout: pango::Layout,
    segments: Vec<Segment>,
}

fn group_text(group: &VocalGroup) -> (String, Vec<Segment>) {
    let mut text = String::new();
    let mut segments = Vec::with_capacity(group.syllables.len());
    for (i, Syllable {
        text: s,
        start_ms,
        end_ms,
        part_of_word,
    }) in group.syllables.iter().enumerate()
    {
        if s.is_empty() {
            continue;
        }
        let start = text.len();
        text.push_str(s);
        let last_char = text
            .char_indices()
            .last()
            .map(|(idx, _)| idx)
            .unwrap_or(start);
        segments.push(Segment {
            start: start as i32,
            last_char: last_char as i32,
            start_ms: *start_ms,
            end_ms: *end_ms,
        });
        if i + 1 < group.syllables.len() && !part_of_word {
            text.push(' ');
        }
    }
    (text, segments)
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct LyricsLine {
        pub line: RefCell<Option<LyricLine>>,
        pub synced: Cell<bool>,
        pub lead: RefCell<Option<GroupLayout>>,
        pub background: RefCell<Vec<GroupLayout>>,
        pub position_ms: Cell<u32>,
        pub live: Cell<bool>,
        /// 0 = inactive, 1 = active; animated.
        pub focus: Cell<f64>,
        pub distance: Cell<u32>,
        pub animation: RefCell<Option<libadwaita::TimedAnimation>>,
        pub width: Cell<i32>,
        /// The pango context serial the layouts were built with; it changes
        /// when CSS changes the font, so the layouts are rebuilt then.
        pub layout_serial: Cell<Option<u32>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LyricsLine {
        const NAME: &'static str = "LyricsLine";
        type Type = super::LyricsLine;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("lyricsline");
        }
    }

    impl ObjectImpl for LyricsLine {}

    impl WidgetImpl for LyricsLine {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            self.ensure_layouts();
            if self.is_interlude() {
                let height = (INTERLUDE_HEIGHT as f64 * self.focus.get()).round() as i32;
                return match orientation {
                    gtk::Orientation::Horizontal => (0, 0, -1, -1),
                    _ => (height, height, -1, -1),
                };
            }
            match orientation {
                gtk::Orientation::Horizontal => {
                    let natural = self.with_width(-1, |lead, bgs| {
                        bgs.iter()
                            .map(|g| g.layout.pixel_size().0)
                            .fold(lead.map_or(0, |l| l.layout.pixel_size().0), i32::max)
                    });
                    (0, natural, -1, -1)
                }
                _ => {
                    let height = self.with_width(for_size, |lead, bgs| {
                        let lead_h = lead.map_or(0, |l| l.layout.pixel_size().1);
                        bgs.iter()
                            .map(|g| g.layout.pixel_size().1 + BACKGROUND_GAP)
                            .sum::<i32>()
                            + lead_h
                    });
                    (height, height, -1, -1)
                }
            }
        }

        fn size_allocate(&self, width: i32, _height: i32, _baseline: i32) {
            self.ensure_layouts();
            self.width.set(width);
            self.with_width(width, |_, _| ());
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let fg = widget.color();
            let focus = self.focus.get() as f32;

            if self.is_interlude() {
                self.snapshot_interlude(snapshot, &fg, focus);
                return;
            }

            let synced = self.synced.get();
            let blur = if synced {
                (self.distance.get().min(4) as f32 * 0.9).min(MAX_BLUR) * (1.0 - focus)
            } else {
                0.0
            };
            if blur > 0.2 {
                snapshot.push_blur(blur as f64);
            }

            // Scale around the side the text is aligned to.
            let scale = INACTIVE_SCALE + (1.0 - INACTIVE_SCALE) * focus;
            let opposite = matches!(
                self.line.borrow().as_ref().map(|l| &l.kind),
                Some(LineKind::Vocal {
                    opposite_aligned: true,
                    ..
                })
            );
            let width = widget.width() as f32;
            snapshot.save();
            if opposite {
                snapshot.translate(&graphene::Point::new(width * (1.0 - scale), 0.0));
            }
            snapshot.scale(scale, scale);

            let position = self.position_ms.get();
            let mut y = 0;
            if let Some(lead) = self.lead.borrow().as_ref() {
                self.snapshot_group(snapshot, lead, y, &fg, focus, position, synced);
                y += lead.layout.pixel_size().1;
            }
            for group in self.background.borrow().iter() {
                y += BACKGROUND_GAP;
                self.snapshot_group(snapshot, group, y, &fg, focus * 0.6, position, synced);
                y += group.layout.pixel_size().1;
            }
            snapshot.restore();

            if blur > 0.2 {
                snapshot.pop();
            }
        }
    }

    impl LyricsLine {
        pub fn is_interlude(&self) -> bool {
            matches!(
                self.line.borrow().as_ref().map(|l| &l.kind),
                Some(LineKind::Interlude)
            )
        }

        /// Builds the layouts on first use and whenever the font changes.
        pub fn ensure_layouts(&self) {
            let serial = self.obj().pango_context().serial();
            if self.layout_serial.replace(Some(serial)) != Some(serial) {
                self.rebuild_layouts();
            }
        }

        pub fn rebuild_layouts(&self) {
            let widget = self.obj();
            let line = self.line.borrow();
            let Some(LyricLine {
                kind:
                    LineKind::Vocal {
                        lead,
                        background,
                        opposite_aligned,
                    },
                ..
            }) = line.as_ref()
            else {
                self.lead.replace(None);
                self.background.replace(vec![]);
                return;
            };

            let alignment = if *opposite_aligned {
                pango::Alignment::Right
            } else {
                pango::Alignment::Left
            };
            let make = |group: &VocalGroup, scale: Option<f64>| {
                let (text, segments) = group_text(group);
                let layout = widget.create_pango_layout(Some(&text));
                layout.set_wrap(pango::WrapMode::WordChar);
                layout.set_alignment(alignment);
                if let Some(scale) = scale {
                    let attrs = pango::AttrList::new();
                    attrs.insert(pango::AttrFloat::new_scale(scale));
                    layout.set_attributes(Some(&attrs));
                }
                GroupLayout { layout, segments }
            };
            self.lead.replace(Some(make(lead, None)));
            self.background.replace(
                background
                    .iter()
                    .map(|g| make(g, Some(BACKGROUND_SCALE)))
                    .collect(),
            );
            let width = self.width.get();
            if width > 0 {
                self.with_width(width, |_, _| ());
            }
        }

        fn with_width<R>(
            &self,
            width: i32,
            f: impl FnOnce(Option<&GroupLayout>, &[GroupLayout]) -> R,
        ) -> R {
            let pango_width = if width > 0 { width * pango::SCALE } else { -1 };
            let lead = self.lead.borrow();
            let background = self.background.borrow();
            if let Some(lead) = lead.as_ref() {
                lead.layout.set_width(pango_width);
            }
            for group in background.iter() {
                group.layout.set_width(pango_width);
            }
            f(lead.as_ref(), &background)
        }

        #[allow(clippy::too_many_arguments)]
        fn snapshot_group(
            &self,
            snapshot: &gtk::Snapshot,
            group: &GroupLayout,
            y: i32,
            fg: &gdk::RGBA,
            focus: f32,
            position_ms: u32,
            synced: bool,
        ) {
            snapshot.save();
            snapshot.translate(&graphene::Point::new(0.0, y as f32));

            let base_alpha = if synced { DIM_ALPHA } else { STATIC_ALPHA };
            let dim = fg.with_alpha(fg.alpha() * base_alpha);
            snapshot.append_layout(&group.layout, &dim);

            // Only the active line is lit; sung lines fade back to dim
            // as the next one takes over.
            if synced && focus > 0.01 {
                let bright = fg.with_alpha(fg.alpha() * focus);
                let glow = true;
                if glow {
                    let shadow =
                        gsk::Shadow::new(fg.with_alpha(fg.alpha() * 0.45 * focus), 0.0, 0.0, 12.0);
                    snapshot.push_shadow(&[shadow]);
                }
                let layout_width = group.layout.pixel_size().0.max(self.obj().width()) as f32;
                for segment in &group.segments {
                    let syllable = Syllable {
                        text: String::new(),
                        start_ms: segment.start_ms,
                        end_ms: segment.end_ms,
                        part_of_word: false,
                    };
                    let progress = syllable_progress(&syllable, position_ms);
                    if progress <= 0.0 {
                        continue;
                    }
                    for rect in segment_fill(&group.layout, segment, progress, layout_width) {
                        snapshot.push_clip(&rect);
                        snapshot.append_layout(&group.layout, &bright);
                        snapshot.pop();
                    }
                }
                if glow {
                    snapshot.pop();
                }
            }
            snapshot.restore();
        }

        fn snapshot_interlude(&self, snapshot: &gtk::Snapshot, fg: &gdk::RGBA, focus: f32) {
            if focus <= 0.01 {
                return;
            }
            let line = self.line.borrow();
            let Some(line) = line.as_ref() else { return };
            let span = line.end_ms.saturating_sub(line.start_ms).max(1) as f32;
            let progress =
                (self.position_ms.get().saturating_sub(line.start_ms) as f32 / span).clamp(0.0, 1.0);
            // A slow breath while waiting for the vocals to come back.
            let breath = 1.0 + 0.08 * (progress * std::f32::consts::PI * 6.0).sin();
            let height = INTERLUDE_HEIGHT * focus;

            snapshot.save();
            snapshot.translate(&graphene::Point::new(4.0, (height - INTERLUDE_DOT) / 2.0));
            snapshot.scale(breath * focus, breath * focus);
            for i in 0..3 {
                let fill = ((progress * 3.0) - i as f32).clamp(0.0, 1.0);
                let alpha = DIM_ALPHA + (1.0 - DIM_ALPHA) * fill;
                let x = i as f32 * (INTERLUDE_DOT + INTERLUDE_GAP);
                let rect = graphene::Rect::new(x, 0.0, INTERLUDE_DOT, INTERLUDE_DOT);
                let rounded = gsk::RoundedRect::from_rect(rect, INTERLUDE_DOT / 2.0);
                snapshot.push_rounded_clip(&rounded);
                snapshot.append_color(&fg.with_alpha(fg.alpha() * alpha), &rect);
                snapshot.pop();
            }
            snapshot.restore();
        }
    }
}

/// The rectangles (in layout pixels) covering the sung part of a syllable.
/// A syllable wrapped across two lines is filled line by line.
fn segment_fill(
    layout: &pango::Layout,
    segment: &Segment,
    progress: f32,
    layout_width: f32,
) -> Vec<graphene::Rect> {
    let to_px = |v: i32| v as f32 / pango::SCALE as f32;
    let first = layout.index_to_pos(segment.start);
    let last = layout.index_to_pos(segment.last_char);
    let (fx, fy, fh) = (to_px(first.x()), to_px(first.y()), to_px(first.height()));
    let (lx, ly, lw, lh) = (
        to_px(last.x()),
        to_px(last.y()),
        to_px(last.width()),
        to_px(last.height()),
    );

    // Pango rects of RTL text can have negative widths.
    let spans: Vec<(f32, f32, f32, f32)> = if (fy - ly).abs() < 0.5 {
        let left = fx.min(lx).min(lx + lw);
        let right = fx.max(lx).max(lx + lw);
        vec![(left, fy, right - left, fh)]
    } else {
        vec![
            (fx, fy, (layout_width - fx).max(0.0), fh),
            (0.0, ly, (lx + lw).max(0.0), lh),
        ]
    };

    let total: f32 = spans.iter().map(|s| s.2).sum();
    let mut remaining = total * progress;
    let mut rects = vec![];
    for (x, y, w, h) in spans {
        if remaining <= 0.0 {
            break;
        }
        let take = remaining.min(w);
        // Extend vertically so descenders and the glow are not cut off.
        rects.push(graphene::Rect::new(x, y - h * 0.25, take, h * 1.5));
        remaining -= take;
    }
    rects
}

glib::wrapper! {
    pub struct LyricsLine(ObjectSubclass<imp::LyricsLine>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl LyricsLine {
    pub fn new(line: LyricLine, synced: bool) -> Self {
        let widget: Self = glib::Object::builder().build();
        widget.add_css_class("lyrics-line");
        let imp = widget.imp();
        let opposite = matches!(
            line.kind,
            LineKind::Vocal {
                opposite_aligned: true,
                ..
            }
        );
        if opposite {
            widget.add_css_class("lyrics-line--opposite");
        }
        if matches!(line.kind, LineKind::Interlude) {
            widget.add_css_class("lyrics-line--interlude");
        }
        imp.line.replace(Some(line));
        imp.synced.set(synced);
        if !synced {
            imp.focus.set(1.0);
        }
        widget
    }

    pub fn start_ms(&self) -> u32 {
        self.imp().line.borrow().as_ref().map_or(0, |l| l.start_ms)
    }

    pub fn is_interlude(&self) -> bool {
        self.imp().is_interlude()
    }

    /// Redraws only while the line is being sung, or right after.
    pub fn set_position(&self, position_ms: u32) {
        let imp = self.imp();
        let live = imp.line.borrow().as_ref().is_some_and(|l| {
            position_ms + 50 >= l.start_ms && position_ms <= l.end_ms.saturating_add(250)
        });
        let was_live = imp.live.replace(live);
        imp.position_ms.set(position_ms);
        if live || was_live {
            self.queue_draw();
        }
    }

    /// Forces a redraw at a new position, e.g. after a seek.
    pub fn jump_to(&self, position_ms: u32) {
        self.imp().position_ms.set(position_ms);
        self.queue_draw();
    }

    pub fn set_distance(&self, distance: u32) {
        if self.imp().distance.replace(distance) != distance {
            self.queue_draw();
        }
    }

    pub fn set_active(&self, active: bool) {
        let imp = self.imp();
        if !imp.synced.get() {
            return;
        }
        let target = if active { 1.0 } else { 0.0 };
        if let Some(animation) = imp.animation.take() {
            animation.pause();
        }
        let from = imp.focus.get();
        if (from - target).abs() < f64::EPSILON {
            return;
        }
        let weak = self.downgrade();
        let interlude = imp.is_interlude();
        let callback = libadwaita::CallbackAnimationTarget::new(move |value| {
            if let Some(line) = weak.upgrade() {
                line.imp().focus.set(value);
                if interlude {
                    line.queue_resize();
                }
                line.queue_draw();
            }
        });
        let animation = libadwaita::TimedAnimation::new(self, from, target, 450, callback);
        animation.set_easing(libadwaita::Easing::EaseOutCubic);
        animation.play();
        imp.animation.replace(Some(animation));
    }
}
