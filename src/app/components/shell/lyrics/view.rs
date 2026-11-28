use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gettextrs::gettext;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene};
use libadwaita::prelude::*;
use libadwaita::subclass::prelude::*;

use riff_api::lyrics::{active_line, Attribution, Lyrics, Source, SyncKind};

use super::background::LyricsBackground;
use crate::app::components::display_add_css_provider;
use super::line::LyricsLine;

/// Where the active line settles, as a fraction of the visible height.
const FOLLOW_ANCHOR: f64 = 0.30;
/// Auto-scroll pauses this long after the user scrolls by hand.
const USER_SCROLL_GRACE: Duration = Duration::from_millis(2500);
const SPICY_DASHBOARD_URL: &str = "https://developers.spicylyrics.org/dashboard/applications";

type Callback<T> = RefCell<Option<Rc<dyn Fn(T)>>>;

#[derive(Clone, Copy, Default)]
pub struct PlaybackClock {
    position_ms: u32,
    since: Option<Instant>,
}

impl PlaybackClock {
    fn now(&self) -> u32 {
        let elapsed = self.since.map_or(0, |s| s.elapsed().as_millis() as u32);
        self.position_ms.saturating_add(elapsed)
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct LyricsView {
        pub background: LyricsBackground,
        pub stack: gtk::Stack,
        pub scrolled: gtk::ScrolledWindow,
        pub lines_box: gtk::Box,
        /// The scrolled content; the ScrolledWindow wraps it in a Viewport.
        pub content: gtk::Box,
        pub footer: gtk::Box,
        pub status: libadwaita::StatusPage,
        pub art: gtk::Picture,
        pub title: gtk::Label,
        pub artist: gtk::Label,
        pub fullscreen_button: gtk::ToggleButton,
        pub key_row: libadwaita::PasswordEntryRow,
        pub key_status: gtk::Label,
        pub remove_key_button: gtk::Button,
        pub lyrica_mode: gtk::DropDown,
        pub lyrica_url_row: libadwaita::EntryRow,
        pub lyrica_status: gtk::Label,
        pub lyrica_local_button: gtk::Button,
        /// Whether the local button starts (true) or stops the container.
        pub lyrica_local_starts: Cell<bool>,
        pub syncing_lyrica: Cell<bool>,
        pub card: gtk::Overlay,

        pub lines: RefCell<Vec<LyricsLine>>,
        pub lyrics: RefCell<Option<Arc<Lyrics>>>,
        pub active: Cell<Option<usize>>,
        pub clock: Cell<PlaybackClock>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
        pub scroll_animation: RefCell<Option<libadwaita::TimedAnimation>>,
        pub auto_scrolling: Cell<bool>,
        pub user_scrolled_at: Cell<Option<Instant>>,
        pub syncing_fullscreen: Cell<bool>,
        pub needs_recenter: Cell<bool>,

        pub on_seek: Callback<u32>,
        pub on_close: Callback<()>,
        pub on_fullscreen: Callback<bool>,
        pub on_key: Callback<Option<String>>,
        pub on_lyrica_mode: Callback<u32>,
        pub on_lyrica_url: Callback<String>,
        pub on_lyrica_local: Callback<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LyricsView {
        const NAME: &'static str = "LyricsView";
        type Type = super::LyricsView;
        type ParentType = libadwaita::Bin;
    }

    impl ObjectImpl for LyricsView {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().build();
        }
    }

    impl WidgetImpl for LyricsView {
        fn unmap(&self) {
            self.obj().stop_ticking();
            self.parent_unmap();
        }

        fn map(&self) {
            self.parent_map();
            self.obj().sync_ticking();
        }
    }

    impl BinImpl for LyricsView {}
}

glib::wrapper! {
    pub struct LyricsView(ObjectSubclass<imp::LyricsView>)
        @extends libadwaita::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for LyricsView {
    fn default() -> Self {
        glib::Object::builder().build()
    }
}

fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(tooltip));
    button.add_css_class("circular");
    button.add_css_class("osd");
    button
}

impl LyricsView {
    fn build(&self) {
        display_add_css_provider("/dev/diegovsky/Riff/components/lyrics.css");
        let imp = self.imp();
        // The host covers the whole area (nothing behind shows through);
        // the card floats inside it like the other panels.
        self.add_css_class("lyrics-view");

        // Side panel: artwork and track, hidden on narrow windows.
        imp.art.set_content_fit(gtk::ContentFit::Cover);
        imp.art.set_size_request(300, 300);
        imp.art.set_can_shrink(true);
        imp.art.set_overflow(gtk::Overflow::Hidden);
        imp.art.add_css_class("lyrics-art");
        imp.title.add_css_class("lyrics-title");
        imp.title.set_wrap(true);
        imp.title.set_xalign(0.0);
        imp.artist.add_css_class("lyrics-artist");
        imp.artist.set_wrap(true);
        imp.artist.set_xalign(0.0);
        let side = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .valign(gtk::Align::Center)
            .width_request(300)
            .css_classes(["lyrics-side"])
            .build();
        side.append(&imp.art);
        side.append(&imp.title);
        side.append(&imp.artist);

        // Lyrics column.
        imp.lines_box.set_orientation(gtk::Orientation::Vertical);
        imp.lines_box.add_css_class("lyrics-lines");
        imp.footer.set_orientation(gtk::Orientation::Vertical);
        imp.footer.set_spacing(4);
        imp.footer.add_css_class("lyrics-attribution");
        let content = &imp.content;
        content.set_orientation(gtk::Orientation::Vertical);
        content.append(&imp.lines_box);
        content.append(&imp.footer);
        content.add_css_class("lyrics-content");
        imp.scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
        imp.scrolled.set_child(Some(content));
        imp.scrolled.add_css_class("lyrics-scroll");

        let spinner = libadwaita::Spinner::new();
        spinner.set_size_request(48, 48);
        spinner.set_halign(gtk::Align::Center);
        spinner.set_valign(gtk::Align::Center);
        imp.status.add_css_class("lyrics-status");
        imp.stack.set_transition_type(gtk::StackTransitionType::Crossfade);
        imp.stack.set_hexpand(true);
        imp.stack.add_named(&spinner, Some("loading"));
        imp.stack.add_named(&imp.scrolled, Some("lyrics"));
        imp.stack.add_named(&imp.status, Some("message"));

        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(56)
            .css_classes(["lyrics-row"])
            .build();
        row.append(&side);
        row.append(&imp.stack);

        let breakpoint_bin = libadwaita::BreakpointBin::builder()
            .width_request(300)
            .height_request(200)
            .child(&row)
            .build();
        let narrow = libadwaita::Breakpoint::new(
            libadwaita::BreakpointCondition::parse("max-width: 860sp").unwrap(),
        );
        narrow.add_setter(&side, "visible", Some(&false.to_value()));
        breakpoint_bin.add_breakpoint(narrow);

        let toolbar = self.build_toolbar();

        imp.background.set_hexpand(true);
        imp.background.set_vexpand(true);
        let overlay = imp.card.clone();
        overlay.add_css_class("lyrics-card");
        overlay.set_overflow(gtk::Overflow::Hidden);
        overlay.set_child(Some(&imp.background));
        overlay.add_overlay(&breakpoint_bin);
        overlay.add_overlay(&toolbar);
        self.set_child(Some(&overlay));

        // Line positions are only known once laid out: recenter then.
        let weak = self.downgrade();
        imp.scrolled.vadjustment().connect_changed(move |_| {
            if let Some(view) = weak.upgrade() {
                if view.imp().needs_recenter.get() {
                    view.schedule_recenter();
                }
            }
        });

        // Auto-scroll steps aside while the user scrolls by hand.
        let weak = self.downgrade();
        imp.scrolled.vadjustment().connect_value_changed(move |_| {
            if let Some(view) = weak.upgrade() {
                if !view.imp().auto_scrolling.get() {
                    view.imp().user_scrolled_at.set(Some(Instant::now()));
                }
            }
        });
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let weak = self.downgrade();
        scroll.connect_scroll(move |_, _, _| {
            if let Some(view) = weak.upgrade() {
                if let Some(animation) = view.imp().scroll_animation.take() {
                    animation.pause();
                }
                view.imp().user_scrolled_at.set(Some(Instant::now()));
            }
            glib::Propagation::Proceed
        });
        imp.scrolled.add_controller(scroll);

        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_scope(gtk::ShortcutScope::Managed);
        let weak = self.downgrade();
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Escape"),
            Some(gtk::CallbackAction::new(move |_, _| {
                if let Some(view) = weak.upgrade() {
                    view.emit_close();
                }
                glib::Propagation::Stop
            })),
        ));
        self.add_controller(shortcuts);

        self.show_message(
            "audio-x-generic-symbolic",
            &gettext("No Track Playing"),
            None,
        );
    }

    fn build_toolbar(&self) -> gtk::Box {
        let imp = self.imp();
        let toolbar = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .css_classes(["lyrics-toolbar"])
            .build();

        let settings = gtk::MenuButton::builder()
            .icon_name("emblem-system-symbolic")
            .tooltip_text(gettext("Lyrics Source"))
            .css_classes(["circular", "osd"])
            .popover(&self.build_settings_popover())
            .build();

        imp.fullscreen_button.set_icon_name("view-fullscreen-symbolic");
        imp.fullscreen_button
            .set_tooltip_text(Some(&gettext("Fullscreen")));
        imp.fullscreen_button.add_css_class("circular");
        imp.fullscreen_button.add_css_class("osd");
        let weak = self.downgrade();
        imp.fullscreen_button.connect_toggled(move |button| {
            let Some(view) = weak.upgrade() else { return };
            let imp = view.imp();
            button.set_icon_name(if button.is_active() {
                "view-restore-symbolic"
            } else {
                "view-fullscreen-symbolic"
            });
            if imp.syncing_fullscreen.get() {
                return;
            }
            let cb = imp.on_fullscreen.borrow().clone();
            if let Some(cb) = cb {
                cb(button.is_active());
            }
        });

        let close = icon_button("window-close-symbolic", &gettext("Close Lyrics"));
        let weak = self.downgrade();
        close.connect_clicked(move |_| {
            if let Some(view) = weak.upgrade() {
                view.emit_close();
            }
        });

        toolbar.append(&settings);
        toolbar.append(&imp.fullscreen_button);
        toolbar.append(&close);
        toolbar
    }

    fn build_settings_popover(&self) -> gtk::Popover {
        let imp = self.imp();
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .width_request(340)
            .build();

        let heading = gtk::Label::new(Some("Spicy Lyrics"));
        heading.add_css_class("heading");
        heading.set_xalign(0.0);

        let description = gtk::Label::new(None);
        description.set_markup(&format!(
            "{} <a href=\"{SPICY_DASHBOARD_URL}\">{}</a>. {}",
            glib::markup_escape_text(&gettext(
                "Syllable-synced lyrics need a free key from the"
            )),
            glib::markup_escape_text(&gettext("Spicy Lyrics developer platform")),
            glib::markup_escape_text(&gettext("Without one, lyrics come from LRCLIB.")),
        ));
        description.set_wrap(true);
        description.set_xalign(0.0);
        description.add_css_class("dim-label");

        imp.key_row.set_title(&gettext("API Key"));
        imp.key_row.set_show_apply_button(true);
        let weak = self.downgrade();
        imp.key_row.connect_apply(move |row| {
            let Some(view) = weak.upgrade() else { return };
            let key = row.text().trim().to_owned();
            row.set_text("");
            let cb = view.imp().on_key.borrow().clone();
            if let Some(cb) = cb {
                cb(Some(key).filter(|k| !k.is_empty()));
            }
        });
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        list.append(&imp.key_row);

        imp.key_status.set_xalign(0.0);
        imp.key_status.set_wrap(true);
        imp.key_status.add_css_class("caption");
        imp.key_status.add_css_class("dim-label");

        imp.remove_key_button.set_label(&gettext("Remove Key"));
        imp.remove_key_button.add_css_class("destructive-action");
        imp.remove_key_button.set_halign(gtk::Align::End);
        let weak = self.downgrade();
        imp.remove_key_button.connect_clicked(move |_| {
            let Some(view) = weak.upgrade() else { return };
            let cb = view.imp().on_key.borrow().clone();
            if let Some(cb) = cb {
                cb(None);
            }
        });

        body.append(&heading);
        body.append(&description);
        body.append(&list);
        body.append(&imp.key_status);
        body.append(&imp.remove_key_button);
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        self.build_lyrica_section(&body);

        let popover = gtk::Popover::new();
        popover.set_child(Some(&body));
        popover
    }

    fn emit_close(&self) {
        let cb = self.imp().on_close.borrow().clone();
            if let Some(cb) = cb {
            cb(());
        }
    }

    pub fn connect_seek(&self, f: impl Fn(u32) + 'static) {
        self.imp().on_seek.replace(Some(Rc::new(f)));
    }

    pub fn connect_close(&self, f: impl Fn() + 'static) {
        self.imp().on_close.replace(Some(Rc::new(move |_| f())));
    }

    pub fn connect_fullscreen(&self, f: impl Fn(bool) + 'static) {
        self.imp().on_fullscreen.replace(Some(Rc::new(f)));
    }

    pub fn connect_key(&self, f: impl Fn(Option<String>) + 'static) {
        self.imp().on_key.replace(Some(Rc::new(f)));
    }

    fn build_lyrica_section(&self, body: &gtk::Box) {
        let imp = self.imp();
        let heading = gtk::Label::new(Some("Lyrica"));
        heading.add_css_class("heading");
        heading.set_xalign(0.0);

        let description = gtk::Label::new(Some(&gettext(
            "Searches more catalogues when Spicy Lyrics has nothing. The public instance sees which songs you look up.",
        )));
        description.set_wrap(true);
        description.set_xalign(0.0);
        description.add_css_class("dim-label");

        imp.lyrica_mode.set_model(Some(&gtk::StringList::new(&[
            &gettext("Public instance"),
            &gettext("Custom instance"),
            &gettext("Local container"),
            &gettext("Off"),
        ])));
        let weak = self.downgrade();
        imp.lyrica_mode.connect_selected_notify(move |dropdown| {
            let Some(view) = weak.upgrade() else { return };
            if view.imp().syncing_lyrica.get() {
                return;
            }
            let cb = view.imp().on_lyrica_mode.borrow().clone();
            if let Some(cb) = cb {
                cb(dropdown.selected());
            }
        });

        imp.lyrica_url_row.set_title(&gettext("Instance URL"));
        imp.lyrica_url_row.set_show_apply_button(true);
        let weak = self.downgrade();
        imp.lyrica_url_row.connect_apply(move |row| {
            let Some(view) = weak.upgrade() else { return };
            let cb = view.imp().on_lyrica_url.borrow().clone();
            if let Some(cb) = cb {
                cb(row.text().trim().to_owned());
            }
        });
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        list.append(&imp.lyrica_url_row);

        imp.lyrica_status.set_xalign(0.0);
        imp.lyrica_status.set_wrap(true);
        imp.lyrica_status.add_css_class("caption");
        imp.lyrica_status.add_css_class("dim-label");

        imp.lyrica_local_button.set_halign(gtk::Align::End);
        imp.lyrica_local_button.add_css_class("pill");
        let weak = self.downgrade();
        imp.lyrica_local_button.connect_clicked(move |_| {
            let Some(view) = weak.upgrade() else { return };
            let start = view.imp().lyrica_local_starts.get();
            let cb = view.imp().on_lyrica_local.borrow().clone();
            if let Some(cb) = cb {
                cb(start);
            }
        });

        body.append(&heading);
        body.append(&description);
        body.append(&imp.lyrica_mode);
        body.append(&list);
        body.append(&imp.lyrica_status);
        body.append(&imp.lyrica_local_button);
    }

    pub fn connect_lyrica_mode(&self, f: impl Fn(u32) + 'static) {
        self.imp().on_lyrica_mode.replace(Some(Rc::new(f)));
    }

    pub fn connect_lyrica_url(&self, f: impl Fn(String) + 'static) {
        self.imp().on_lyrica_url.replace(Some(Rc::new(f)));
    }

    pub fn connect_lyrica_local(&self, f: impl Fn(bool) + 'static) {
        self.imp().on_lyrica_local.replace(Some(Rc::new(f)));
    }

    /// Shows the Lyrica settings. `local_running` is `Some` in local mode:
    /// whether the container is up (the button then stops it).
    pub fn set_lyrica_state(
        &self,
        mode_index: u32,
        custom: bool,
        url: &str,
        status: &str,
        local_running: Option<bool>,
    ) {
        let imp = self.imp();
        imp.syncing_lyrica.set(true);
        imp.lyrica_mode.set_selected(mode_index);
        imp.syncing_lyrica.set(false);
        imp.lyrica_url_row.set_visible(custom);
        if custom && imp.lyrica_url_row.text() != url {
            imp.lyrica_url_row.set_text(url);
        }
        imp.lyrica_status.set_label(status);
        imp.lyrica_status.set_visible(!status.is_empty());
        match local_running {
            Some(running) => {
                imp.lyrica_local_button.set_visible(true);
                imp.lyrica_local_starts.set(!running);
                imp.lyrica_local_button.set_label(&if running {
                    gettext("Stop Container")
                } else {
                    gettext("Start Container")
                });
            }
            None => imp.lyrica_local_button.set_visible(false),
        }
    }

    /// Plays the open/close animation of the card.
    pub fn animate_card(&self, opening: bool) {
        let card = &self.imp().card;
        card.remove_css_class("lyrics-card--opening");
        card.remove_css_class("lyrics-card--closing");
        card.add_css_class(if opening {
            "lyrics-card--opening"
        } else {
            "lyrics-card--closing"
        });
    }

    pub fn set_key_status(&self, text: &str, can_remove: bool) {
        let imp = self.imp();
        imp.key_status.set_label(text);
        imp.remove_key_button.set_visible(can_remove);
    }

    pub fn set_fullscreen_active(&self, active: bool) {
        let imp = self.imp();
        imp.syncing_fullscreen.set(true);
        imp.fullscreen_button.set_active(active);
        imp.syncing_fullscreen.set(false);
    }

    pub fn set_track(&self, title: &str, artist: &str) {
        let imp = self.imp();
        imp.title.set_label(title);
        imp.artist.set_label(artist);
    }

    pub fn set_artwork(&self, texture: Option<&gdk::Texture>) {
        let imp = self.imp();
        imp.art.set_paintable(texture);
        imp.background.set_texture(texture.cloned());
    }

    fn clear_lines(&self) {
        let imp = self.imp();
        while let Some(child) = imp.lines_box.first_child() {
            imp.lines_box.remove(&child);
        }
        while let Some(child) = imp.footer.first_child() {
            imp.footer.remove(&child);
        }
        imp.lines.borrow_mut().clear();
        imp.lyrics.replace(None);
        imp.active.set(None);
        self.stop_ticking();
    }

    pub fn show_loading(&self) {
        self.clear_lines();
        self.imp().stack.set_visible_child_name("loading");
    }

    pub fn show_message(&self, icon: &str, title: &str, description: Option<&str>) {
        self.clear_lines();
        let imp = self.imp();
        imp.status.set_icon_name(Some(icon));
        imp.status.set_title(title);
        imp.status.set_description(description);
        imp.stack.set_visible_child_name("message");
    }

    pub fn set_lyrics(&self, lyrics: Arc<Lyrics>) {
        self.clear_lines();
        let imp = self.imp();
        let synced = lyrics.sync != SyncKind::Static;
        let mut widgets = Vec::with_capacity(lyrics.lines.len());
        for line in &lyrics.lines {
            let widget = LyricsLine::new(line.clone(), synced);
            if synced && !widget.is_interlude() {
                widget.set_cursor_from_name(Some("pointer"));
                let click = gtk::GestureClick::new();
                let weak = self.downgrade();
                let start_ms = widget.start_ms();
                click.connect_released(move |gesture, _, _, _| {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    if let Some(view) = weak.upgrade() {
                        view.imp().user_scrolled_at.set(None);
                        let cb = view.imp().on_seek.borrow().clone();
            if let Some(cb) = cb {
                            cb(start_ms);
                        }
                    }
                });
                widget.add_controller(click);
            }
            imp.lines_box.append(&widget);
            widgets.push(widget);
        }
        imp.lines.replace(widgets);
        self.fill_attribution(&lyrics.attribution);
        if !synced {
            imp.lines_box.add_css_class("lyrics-lines--static");
        } else {
            imp.lines_box.remove_css_class("lyrics-lines--static");
        }
        imp.lyrics.replace(Some(lyrics));
        imp.user_scrolled_at.set(None);
        imp.scrolled.vadjustment().set_value(0.0);
        imp.stack.set_visible_child_name("lyrics");
        self.update(true);
        self.recenter();
        self.sync_ticking();
    }

    fn fill_attribution(&self, attribution: &Attribution) {
        let footer = &self.imp().footer;
        let label = |markup: String| {
            let label = gtk::Label::new(None);
            label.set_markup(&markup);
            label.set_xalign(0.0);
            label.set_wrap(true);
            footer.append(&label);
        };
        let escape = |s: &str| glib::markup_escape_text(s).to_string();
        let link = |c: &riff_api::lyrics::Contributor| {
            format!(
                "<a href=\"{}\">{}</a>",
                escape(&c.url),
                escape(&c.name)
            )
        };

        label(format!(
            "{} <b>{}</b>",
            escape(&gettext("Lyrics provided by")),
            escape(&attribution.source.display_name())
        ));
        if attribution.source == Source::SpicyLyrics {
            if let Some(uploader) = &attribution.uploader {
                label(format!("{} {}", escape(&gettext("Uploaded by")), link(uploader)));
            }
            if let Some(maker) = &attribution.maker {
                label(format!("{} {}", escape(&gettext("Synced by")), link(maker)));
            }
        }
        if !attribution.songwriters.is_empty() {
            label(format!(
                "{} {}",
                escape(&gettext("Written by")),
                escape(&attribution.songwriters.join(", "))
            ));
        }
    }

    /// The playback position as of now, and whether it is advancing.
    pub fn set_clock(&self, position_ms: u32, playing: bool) {
        let imp = self.imp();
        imp.clock.set(PlaybackClock {
            position_ms,
            since: playing.then(Instant::now),
        });
        for line in imp.lines.borrow().iter() {
            line.jump_to(position_ms);
        }
        self.update(false);
        self.sync_ticking();
    }

    fn is_synced(&self) -> bool {
        self.imp()
            .lyrics
            .borrow()
            .as_ref()
            .is_some_and(|l| l.sync != SyncKind::Static)
    }

    fn sync_ticking(&self) {
        let imp = self.imp();
        let wanted = self.is_mapped() && self.is_synced() && imp.clock.get().since.is_some();
        if !wanted {
            self.stop_ticking();
            return;
        }
        if imp.tick.borrow().is_some() {
            return;
        }
        let id = self.add_tick_callback(|view, _| {
            view.update(false);
            glib::ControlFlow::Continue
        });
        imp.tick.replace(Some(id));
    }

    fn stop_ticking(&self) {
        if let Some(tick) = self.imp().tick.take() {
            tick.remove();
        }
    }

    /// Jumps the view to the active line, e.g. once it is shown. Done on
    /// the next frame, after layout, when line positions are valid.
    pub fn recenter(&self) {
        let imp = self.imp();
        imp.user_scrolled_at.set(None);
        imp.needs_recenter.set(true);
        self.schedule_recenter();
    }

    fn schedule_recenter(&self) {
        self.add_tick_callback(|view, _| {
            if view.imp().needs_recenter.replace(false) {
                view.update(true);
            }
            glib::ControlFlow::Break
        });
    }

    fn update(&self, force_scroll: bool) {
        let imp = self.imp();
        if !self.is_synced() {
            return;
        }
        let position = imp.clock.get().now();
        let active = imp
            .lyrics
            .borrow()
            .as_ref()
            .and_then(|l| active_line(&l.lines, position));

        let lines = imp.lines.borrow();
        if active != imp.active.get() || force_scroll {
            imp.active.set(active);
            for (i, line) in lines.iter().enumerate() {
                line.set_active(Some(i) == active);
                let distance = match active {
                    Some(a) => (i as i64 - a as i64).unsigned_abs() as u32,
                    None => i as u32 + 1,
                };
                line.set_distance(distance);
            }
            if let Some(line) = active.and_then(|a| lines.get(a)) {
                self.follow(line, force_scroll);
            } else if force_scroll {
                self.scroll_to(0.0, false);
            }
        }
        for line in lines.iter() {
            line.set_position(position);
        }
    }

    fn follow(&self, line: &LyricsLine, immediate: bool) {
        let imp = self.imp();
        let recently_scrolled = imp
            .user_scrolled_at
            .get()
            .is_some_and(|at| at.elapsed() < USER_SCROLL_GRACE);
        if recently_scrolled && !immediate {
            return;
        }
        let Some(point) = line.compute_point(&imp.content, &graphene::Point::zero()) else {
            return;
        };
        let page = imp.scrolled.vadjustment().page_size();
        self.scroll_to(point.y() as f64 - page * FOLLOW_ANCHOR, !immediate);
    }

    fn scroll_to(&self, target: f64, animate: bool) {
        let imp = self.imp();
        let adjustment = imp.scrolled.vadjustment();
        let max = (adjustment.upper() - adjustment.page_size()).max(adjustment.lower());
        let target = target.clamp(adjustment.lower(), max);
        if let Some(animation) = imp.scroll_animation.take() {
            animation.pause();
        }
        let weak = self.downgrade();
        let set = move |value: f64| {
            if let Some(view) = weak.upgrade() {
                let imp = view.imp();
                imp.auto_scrolling.set(true);
                imp.scrolled.vadjustment().set_value(value);
                imp.auto_scrolling.set(false);
            }
        };
        if !animate {
            set(target);
            return;
        }
        let animation = libadwaita::TimedAnimation::new(
            &imp.scrolled,
            adjustment.value(),
            target,
            550,
            libadwaita::CallbackAnimationTarget::new(set),
        );
        animation.set_easing(libadwaita::Easing::EaseOutCubic);
        animation.play();
        imp.scroll_animation.replace(Some(animation));
    }
}
