//! The sidebar's now-playing card: what is playing (the album, playlist or
//! artist, or the song itself), over the cover's colors and a spectrum wave.
//! On a new song within an album or playlist, it shows the song for a few
//! seconds, then goes back to the album or playlist.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use gettextrs::gettext;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

use super::wave::WaveVisualizer;
use crate::app::components::shell::art_backdrop::{append_palette_mesh, cover_palette};

const ART_SIZE: i32 = 56;
/// Matches `.now-playing-card` in theme/m3.css.
const CARD_RADIUS: f32 = 20.0;
const TINT: f32 = 0.3;
const PALETTE_SIZE: usize = 5;
/// How long a new song is shown before going back to its album or playlist.
const SONG_SHOWN_FOR: Duration = Duration::from_secs(4);

const FACE_CONTEXT: &str = "context";
const FACE_SONG: &str = "song";
const FACE_IDLE: &str = "idle";

pub struct Face {
    pub root: gtk::Box,
    pub art: gtk::Image,
    pub kind: gtk::Label,
    pub title: gtk::Label,
    pub subtitle: gtk::Label,
}

impl Face {
    fn new() -> Self {
        // An Image keeps a fixed size whatever the texture's (covers are
        // loaded larger, for HiDPI).
        let art = gtk::Image::builder()
            .pixel_size(ART_SIZE)
            .valign(gtk::Align::Center)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["now-playing-card__art"])
            .build();
        let label = |classes: &[&str]| {
            gtk::Label::builder()
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(classes.iter().map(|c| c.to_string()).collect::<Vec<_>>())
                .build()
        };
        let kind = label(&["now-playing-card__kind"]);
        let title = label(&["now-playing-card__title"]);
        let subtitle = label(&["now-playing-card__subtitle"]);
        let labels = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(1)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        labels.append(&kind);
        labels.append(&title);
        labels.append(&subtitle);
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        root.append(&art);
        root.append(&labels);
        Self {
            root,
            art,
            kind,
            title,
            subtitle,
        }
    }

    fn set(&self, kind: &str, title: &str, subtitle: &str) {
        self.kind.set_label(kind);
        self.title.set_label(title);
        self.subtitle.set_label(subtitle);
        self.subtitle.set_visible(!subtitle.is_empty());
    }

    fn set_art(&self, texture: Option<&gdk::Texture>) {
        match texture {
            Some(texture) => self.art.set_paintable(Some(texture)),
            None => self.art.set_icon_name(Some("audio-x-generic-symbolic")),
        }
    }
}

mod imp {
    use super::*;

    pub struct NowPlayingCard {
        pub stack: gtk::Stack,
        pub context: Face,
        pub song: Face,
        pub wave: WaveVisualizer,
        pub palette: RefCell<Vec<gdk::RGBA>>,
        pub back_to_context: RefCell<Option<glib::SourceId>>,
        pub has_context: Cell<bool>,
    }

    impl Default for NowPlayingCard {
        fn default() -> Self {
            Self {
                stack: gtk::Stack::new(),
                context: Face::new(),
                song: Face::new(),
                wave: WaveVisualizer::default(),
                palette: RefCell::default(),
                back_to_context: RefCell::default(),
                has_context: Cell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for NowPlayingCard {
        const NAME: &'static str = "NowPlayingCard";
        type Type = super::NowPlayingCard;
        type ParentType = gtk::Button;
    }

    impl ObjectImpl for NowPlayingCard {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.add_css_class("now-playing-card");
            obj.set_overflow(gtk::Overflow::Hidden);
            obj.set_tooltip_text(Some(&gettext("Now Playing")));

            let idle = gtk::Label::builder()
                .label(gettext("Nothing playing"))
                .xalign(0.0)
                .css_classes(["now-playing-card__idle"])
                .build();
            self.stack.set_transition_type(gtk::StackTransitionType::SlideUpDown);
            self.stack.set_transition_duration(420);
            self.stack.set_interpolate_size(true);
            self.stack.set_vhomogeneous(false);
            self.stack.add_named(&self.context.root, Some(FACE_CONTEXT));
            self.stack.add_named(&self.song.root, Some(FACE_SONG));
            self.stack.add_named(&idle, Some(FACE_IDLE));
            self.stack.set_visible_child_name(FACE_IDLE);

            self.wave.set_can_target(false);
            self.wave.set_valign(gtk::Align::End);
            self.wave.set_height_request(46);

            // The wave is the overlay's child so it is drawn behind the
            // text; the text, laid over it, decides the card's size.
            let overlay = gtk::Overlay::new();
            overlay.set_child(Some(&self.wave));
            overlay.add_overlay(&self.stack);
            overlay.set_measure_overlay(&self.stack, true);
            obj.set_child(Some(&overlay));
        }
    }

    impl WidgetImpl for NowPlayingCard {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let palette = self.palette.borrow();
            if !palette.is_empty() {
                // The border box: the snapshot origin is inside the padding.
                let bounds = widget.compute_bounds(&*widget).unwrap_or_else(|| {
                    graphene::Rect::new(0.0, 0.0, widget.width() as f32, widget.height() as f32)
                });
                snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(bounds, CARD_RADIUS));
                append_palette_mesh(snapshot, &bounds, &palette);
                #[allow(deprecated)]
                let tint = widget
                    .style_context()
                    .lookup_color("m3_surface_container_low")
                    .unwrap_or(gdk::RGBA::BLACK);
                snapshot.append_color(&tint.with_alpha(TINT), &bounds);
                snapshot.pop();
            }
            self.parent_snapshot(snapshot);
        }
    }

    impl ButtonImpl for NowPlayingCard {}
}

glib::wrapper! {
    pub struct NowPlayingCard(ObjectSubclass<imp::NowPlayingCard>)
        @extends gtk::Button, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for NowPlayingCard {
    fn default() -> Self {
        glib::Object::builder().build()
    }
}

impl NowPlayingCard {
    fn cancel_back_to_context(&self) {
        if let Some(source) = self.imp().back_to_context.take() {
            source.remove();
        }
    }

    pub fn set_idle(&self) {
        self.cancel_back_to_context();
        let imp = self.imp();
        imp.has_context.set(false);
        imp.palette.replace(vec![]);
        imp.stack.set_visible_child_name(FACE_IDLE);
        imp.wave.set_playing(false);
        self.queue_draw();
    }

    /// The album, playlist or artist being played; `None` for a lone song.
    pub fn set_context(&self, context: Option<(&str, &str)>) {
        let imp = self.imp();
        imp.has_context.set(context.is_some());
        if let Some((kind, title)) = context {
            // The subtitle (the current song) is kept: set_song owns it.
            imp.context.kind.set_label(kind);
            imp.context.title.set_label(title);
        }
        let showing_song = imp.back_to_context.borrow().is_some();
        if !showing_song {
            imp.stack.set_visible_child_name(if context.is_some() {
                FACE_CONTEXT
            } else {
                FACE_SONG
            });
        }
    }

    pub fn set_context_art(&self, texture: Option<&gdk::Texture>) {
        self.imp().context.set_art(texture);
    }

    pub fn set_song(&self, title: &str, artist: &str) {
        let imp = self.imp();
        imp.song.set(&gettext("Now playing"), title, artist);
        // The context face names the current song too.
        imp.context.subtitle.set_label(&format!("{title} · {artist}"));
        imp.context.subtitle.set_visible(true);
    }

    /// The song's cover; its colors become the card's background.
    pub fn set_song_art(&self, texture: Option<&gdk::Texture>) {
        let imp = self.imp();
        imp.song.set_art(texture);
        imp.palette
            .replace(texture.map(|t| cover_palette(t, PALETTE_SIZE)).unwrap_or_default());
        self.queue_draw();
    }

    /// Shows a new song: for a few seconds within an album or playlist,
    /// for good when it plays on its own.
    pub fn announce_song(&self) {
        self.cancel_back_to_context();
        let imp = self.imp();
        imp.stack.set_visible_child_name(FACE_SONG);
        if !imp.has_context.get() {
            return;
        }
        let card = self.downgrade();
        let source = glib::timeout_add_local_once(SONG_SHOWN_FOR, move || {
            if let Some(card) = card.upgrade() {
                let imp = card.imp();
                imp.back_to_context.take();
                if imp.has_context.get() {
                    imp.stack.set_visible_child_name(FACE_CONTEXT);
                }
            }
        });
        imp.back_to_context.replace(Some(source));
    }

    /// Shows the right face for what is playing, without the song break
    /// (e.g. the first song after starting the app).
    pub fn announce_song_quietly(&self) {
        self.cancel_back_to_context();
        let imp = self.imp();
        imp.stack.set_visible_child_name(if imp.has_context.get() {
            FACE_CONTEXT
        } else {
            FACE_SONG
        });
    }

    pub fn set_playing(&self, playing: bool) {
        self.imp().wave.set_playing(playing);
    }
}
