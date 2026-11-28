use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, CompositeTemplate};

use crate::app::components::display_add_css_provider;
use crate::app::components::utils::{decode_px, format_duration, Clock, Debouncer};
use crate::app::models::RepeatMode;

use riff_api::models::is_resource_url;
use riff_api::ApiService;

use riff_core::load;
use std::sync::Arc;

use super::playback_controls::PlaybackControlsWidget;
use super::playback_info::PlaybackInfoWidget;
use super::wavy_progress::WavyProgress;
use crate::app::components::shell::art_backdrop::{append_palette_mesh, cover_palette};
use std::cell::RefCell;

/// Matches `.playback-bar` in theme/m3.css.
const BAR_RADIUS: f32 = 23.0;
/// Opacity of the panel color laid over the cover's colors.
const BACKDROP_TINT: f32 = 0.35;
const PALETTE_SIZE: usize = 5;
use crate::app::components::DeviceSelectorWidget;

const ARTWORK_SIZE: i32 = 56;

mod imp {

    use super::*;

    #[derive(Debug, Default, CompositeTemplate)]
    #[template(resource = "/dev/diegovsky/Riff/components/playback_widget.ui")]
    pub struct PlaybackWidget {
        #[template_child]
        pub controls: TemplateChild<PlaybackControlsWidget>,

        #[template_child]
        pub now_playing: TemplateChild<PlaybackInfoWidget>,

        #[template_child]
        pub now_playing_button: TemplateChild<gtk::Button>,

        #[template_child]
        pub seek_bar: TemplateChild<gtk::Scale>,

        #[template_child]
        pub seek_overlay: TemplateChild<gtk::Overlay>,

        #[template_child]
        pub seek_wave: TemplateChild<WavyProgress>,

        #[template_child]
        pub track_position: TemplateChild<gtk::Label>,

        #[template_child]
        pub track_duration: TemplateChild<gtk::Label>,

        #[template_child]
        pub volume_slider: TemplateChild<gtk::Scale>,

        #[template_child]
        pub queue_button: TemplateChild<gtk::ToggleButton>,

        #[template_child]
        pub device_selector: TemplateChild<DeviceSelectorWidget>,

        pub clock: Clock,

        /// The cover's main colors, painted behind the bar.
        pub palette: RefCell<Vec<gdk::RGBA>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PlaybackWidget {
        const NAME: &'static str = "PlaybackWidget";
        type Type = super::PlaybackWidget;
        type ParentType = gtk::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for PlaybackWidget {
        fn constructed(&self) {
            self.parent_constructed();
            self.now_playing.set_info_visible(true);
            display_add_css_provider(resource!("/components/playback.css"));

            // Times sit on both ends of the wavy progress, always shown.
            self.track_position.set_visible(true);
            self.track_duration.set_visible(true);

            let wave = self.seek_wave.clone();
            self.seek_bar.connect_value_changed(move |bar| {
                let upper = bar.adjustment().upper();
                wave.set_fraction(if upper > 0.0 { bar.value() / upper } else { 0.0 });
            });
        }
    }

    impl WidgetImpl for PlaybackWidget {
        // Like ii's media controls, colored by the cover: its main colors as
        // a soft mesh behind the bar, tinted with the panel color.
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let palette = self.palette.borrow();
            if !palette.is_empty() {
                // The snapshot origin is the content box: padding sits outside
                // it, so the whole card is the border box, not width×height.
                let bounds = widget.compute_bounds(&*widget).unwrap_or_else(|| {
                    graphene::Rect::new(0.0, 0.0, widget.width() as f32, widget.height() as f32)
                });
                snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(bounds, BAR_RADIUS));
                append_palette_mesh(snapshot, &bounds, &palette);
                #[allow(deprecated)]
                let tint = widget
                    .style_context()
                    .lookup_color("m3_surface_container_low")
                    .unwrap_or(gdk::RGBA::BLACK);
                snapshot.append_color(&tint.with_alpha(BACKDROP_TINT), &bounds);
                snapshot.pop();
            }
            self.parent_snapshot(snapshot);
        }
    }
    impl BoxImpl for PlaybackWidget {}
}

glib::wrapper! {
    pub struct PlaybackWidget(ObjectSubclass<imp::PlaybackWidget>) @extends gtk::Widget, gtk::Box,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl PlaybackWidget {
    pub fn device_selector(&self) -> DeviceSelectorWidget {
        self.imp().device_selector.clone()
    }

    pub fn set_title_and_artist(&self, title: &str, artist: &str) {
        let widget = self.imp();
        widget.now_playing.set_visible(true);
        widget.now_playing.set_title_and_artist(title, artist);
        widget.now_playing_button.set_visible(true);
    }

    pub fn reset_info(&self) {
        let widget = self.imp();
        widget.now_playing.set_visible(false);
        widget.now_playing.reset_info();
        widget.palette.replace(vec![]);
        self.queue_draw();
        widget.now_playing_button.set_visible(false);
        self.set_song_duration(None);
    }

    fn set_artwork(&self, texture: &gdk::Texture) {
        let widget = self.imp();
        widget.palette.replace(cover_palette(texture, PALETTE_SIZE));
        self.queue_draw();
        widget.now_playing.set_artwork(texture);
    }

    pub fn set_artwork_from_url(&self, url: String, api_service: Arc<ApiService>) {
        if is_resource_url(&url) {
            self.imp().now_playing.set_missing_artwork();
            return;
        }
        let weak_self = self.downgrade();
        let tag = load::transport();
        let size = decode_px(ARTWORK_SIZE);
        glib::MainContext::default().spawn_local(async move {
            let result = api_service.load_image(&url, size, size, tag).await;
            if let (Some(ref _self), Some(ref texture)) = (weak_self.upgrade(), result) {
                _self.set_artwork(texture);
            }
        });
    }

    pub fn set_song_duration(&self, duration: Option<f64>) {
        let widget = self.imp();
        let class = "seek-bar--active";
        if let Some(duration) = duration {
            self.add_css_class(class);
            widget.seek_bar.set_range(0.0, duration);
            widget.seek_bar.set_value(0.0);
            self.update_track_time(0.0, duration);
        } else {
            self.remove_css_class(class);
            widget.seek_bar.set_range(0.0, 0.0);
            widget.seek_wave.set_fraction(0.0);
        }
    }

    pub fn set_seek_position(&self, pos: f64) {
        let widget = self.imp();
        widget.seek_bar.set_value(pos);
        let duration = widget.seek_bar.adjustment().upper();
        self.update_track_time(pos, duration);
    }

    fn update_track_time(&self, pos: f64, duration: f64) {
        let widget = self.imp();
        widget.track_position.set_text(&format_duration(pos));
        widget.track_duration.set_text(&format_duration(duration));
    }

    pub fn increment_seek_position(&self) {
        let value = self.imp().seek_bar.value() + 1_000.0;
        self.set_seek_position(value);
    }

    /// Start the local clock that advances the seekbar once per second.
    pub fn resume_seek_position(&self) {
        let widget = self.imp();
        widget.clock.start(clone!(
            #[weak(rename_to = _self)]
            self,
            move || _self.increment_seek_position()
        ));
    }

    /// Stop advancing the seekbar locally, freezing it at its current position.
    /// Used when playback is paused, without altering anything else.
    pub fn freeze_seek_position(&self) {
        self.imp().clock.stop();
    }

    pub fn connect_now_playing_clicked<F>(&self, f: F)
    where
        F: Fn() + Clone + 'static,
    {
        let widget = self.imp();
        let f_info = f.clone();
        widget.now_playing.connect_clicked(move |_| f_info());
        let f_button = f.clone();
        widget
            .now_playing_button
            .connect_clicked(move |_| f_button());
    }

    pub fn connect_seek<Seek>(&self, seek: Seek)
    where
        Seek: Fn(u32) + Clone + 'static,
    {
        let debouncer = Debouncer::new();
        let widget = self.imp();
        widget.seek_bar.set_increments(5_000.0, 10_000.0);
        widget.seek_bar.connect_change_value(clone!(
            #[weak(rename_to = _self)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _, requested| {
                let duration = _self.imp().seek_bar.adjustment().upper();
                _self.update_track_time(requested, duration);
                let seek = seek.clone();
                debouncer.debounce(200, move || seek(requested as u32));
                glib::Propagation::Proceed
            }
        ));
    }

    pub fn set_playing(&self, is_playing: bool) {
        let widget = self.imp();
        widget.controls.set_playing(is_playing);
        widget.seek_wave.set_playing(is_playing);
        if is_playing {
            self.resume_seek_position();
        } else {
            self.freeze_seek_position();
        }
    }

    pub fn set_repeat_mode(&self, mode: RepeatMode) {
        let widget = self.imp();
        widget.controls.set_repeat_mode(mode);
    }

    pub fn set_shuffled(&self, shuffled: bool) {
        let widget = self.imp();
        widget.controls.set_shuffled(shuffled);
    }

    pub fn set_seekbar_visible(&self, visible: bool) {
        let widget = self.imp();
        widget.seek_bar.set_visible(visible);
    }

    pub fn set_volume(&self, value: f64) {
        let widget = self.imp();
        widget.volume_slider.set_value(value)
    }

    pub fn connect_play_pause<F>(&self, f: F)
    where
        F: Fn() + Clone + 'static,
    {
        let widget = self.imp();
        widget.controls.connect_play_pause(f);
    }

    pub fn connect_prev<F>(&self, f: F)
    where
        F: Fn() + Clone + 'static,
    {
        let widget = self.imp();
        widget.controls.connect_prev(f);
    }

    pub fn connect_next<F>(&self, f: F)
    where
        F: Fn() + Clone + 'static,
    {
        let widget = self.imp();
        widget.controls.connect_next(f);
    }

    pub fn connect_shuffle<F>(&self, f: F)
    where
        F: Fn() + Clone + 'static,
    {
        let widget = self.imp();
        widget.controls.connect_shuffle(f);
    }

    pub fn connect_repeat<F>(&self, f: F)
    where
        F: Fn() + Clone + 'static,
    {
        let widget = self.imp();
        widget.controls.connect_repeat(f);
    }

    pub fn connect_volume_changed<F>(&self, f: F)
    where
        F: Fn(f64) + Clone + 'static,
    {
        let debouncer = Debouncer::new();
        let widget = self.imp();
        widget.volume_slider.connect_value_changed(move |scale| {
            let value = scale.value();
            let f = f.clone();
            debouncer.debounce(100, move || f(value));
        });
    }
}
