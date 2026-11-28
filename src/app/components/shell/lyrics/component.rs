use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gettextrs::gettext;
use gio::prelude::*;
use gtk::prelude::*;

use riff_api::lyrics::{LyricsError, LyricsQuery, LyricsService};
use riff_auth::SpicyLyricsKeyStore;
use riff_core::load;

use super::lyrica::{self, LyricaMode, LyricaSettings};
use super::LyricsView;
use crate::app::components::EventListener;
use crate::app::models::TrackExt;
use crate::app::state::{PlaybackAction, PlaybackFields};
use crate::app::{AppEvent, AppModel, Dispatcher};

/// Overrides the key stored in the keyring, e.g. for testing a new key.
const KEY_ENV_VAR: &str = "RIFF_SPICY_LYRICS_KEY";
const ARTWORK_SIZE: i32 = 640;

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeySource {
    None,
    Keyring,
    Environment,
}

struct Shared {
    open: bool,
    /// The track whose lyrics are shown or loading.
    loaded_track: Option<String>,
    key_source: KeySource,
    /// Whether opening the lyrics put the window in fullscreen.
    we_fullscreened: bool,
    /// Shown under the Lyrica settings (container progress, errors).
    lyrica_status: String,
    /// In local mode, whether the container answers.
    local_running: bool,
}

pub struct LyricsComponent {
    app_model: Rc<AppModel>,
    view: LyricsView,
    revealer: gtk::Revealer,
    window: libadwaita::ApplicationWindow,
    action: gio::SimpleAction,
    service: Arc<LyricsService>,
    shared: Rc<RefCell<Shared>>,
    lyrica: Rc<LyricaSettings>,
}

impl LyricsComponent {
    pub fn new(
        app_model: Rc<AppModel>,
        dispatcher: Dispatcher,
        window: libadwaita::ApplicationWindow,
        revealer: gtk::Revealer,
        view: LyricsView,
    ) -> Self {
        let env_key = std::env::var(KEY_ENV_VAR)
            .ok()
            .filter(|k| !k.trim().is_empty());
        let shared = Rc::new(RefCell::new(Shared {
            open: false,
            loaded_track: None,
            key_source: if env_key.is_some() {
                KeySource::Environment
            } else {
                KeySource::None
            },
            we_fullscreened: false,
            lyrica_status: String::new(),
            local_running: false,
        }));
        let service = Arc::new(LyricsService::new(env_key));
        let lyrica = Rc::new(LyricaSettings::new());
        service.set_lyrica_url(lyrica.url());

        // A stateful boolean action: the playback bar's toggle button and
        // the <Ctrl>L shortcut both drive it.
        let action = gio::SimpleAction::new_stateful("lyrics", None, &false.to_variant());
        window.add_action(&action);

        let this = Self {
            app_model,
            view,
            revealer,
            window,
            action,
            service,
            shared,
            lyrica,
        };
        this.connect(dispatcher);
        this.connect_lyrica();
        sync_lyrica(&this.view, &this.lyrica, &this.shared);
        if this.lyrica.mode() == LyricaMode::Local {
            start_local(&this.view, &this.lyrica, &this.shared, &this.service);
        }
        this.update_key_status();
        this.load_stored_key();
        this.revealer.set_visible(false);
        this
    }

    fn connect(&self, dispatcher: Dispatcher) {
        let view = self.view.clone();
        let revealer = self.revealer.clone();
        let window = self.window.clone();
        let shared = Rc::clone(&self.shared);
        let model = Rc::clone(&self.app_model);
        let service = Arc::clone(&self.service);
        self.action.connect_change_state(move |action, value| {
            let Some(open) = value.and_then(|v| v.get::<bool>()) else {
                return;
            };
            action.set_state(&open.to_variant());
            shared.borrow_mut().open = open;
            view.animate_card(open);
            if open {
                revealer.set_visible(true);
                revealer.set_reveal_child(true);
                view.set_fullscreen_active(window.is_fullscreen());
                refresh(&model, &service, &view, &shared);
                view.grab_focus();
                view.recenter();
            } else {
                revealer.set_reveal_child(false);
                let mut state = shared.borrow_mut();
                if state.we_fullscreened {
                    state.we_fullscreened = false;
                    window.unfullscreen();
                }
            }
        });

        // Hidden overlays must not swallow clicks meant for the app below.
        self.revealer.connect_child_revealed_notify(|revealer| {
            if !revealer.reveals_child() && !revealer.is_child_revealed() {
                revealer.set_visible(false);
            }
        });

        let action = self.action.clone();
        self.view.connect_close(move || {
            action.change_state(&false.to_variant());
        });

        self.view.connect_seek(move |ms| {
            dispatcher.dispatch(PlaybackAction::Seek(ms).into());
        });

        let window = self.window.clone();
        let shared = Rc::clone(&self.shared);
        self.view.connect_fullscreen(move |fullscreen| {
            shared.borrow_mut().we_fullscreened = fullscreen;
            window.set_fullscreened(fullscreen);
        });
        let view = self.view.clone();
        let shared = Rc::clone(&self.shared);
        self.window.connect_fullscreened_notify(move |window| {
            view.set_fullscreen_active(window.is_fullscreen());
            if !window.is_fullscreen() {
                shared.borrow_mut().we_fullscreened = false;
            }
        });

        let service = Arc::clone(&self.service);
        let shared = Rc::clone(&self.shared);
        let view = self.view.clone();
        let model = Rc::clone(&self.app_model);
        self.view.connect_key(move |key| {
            let service = Arc::clone(&service);
            let shared = Rc::clone(&shared);
            let view = view.clone();
            let model = Rc::clone(&model);
            glib::spawn_future_local(async move {
                let stored = key.clone();
                let result = tokio::spawn(async move {
                    match stored {
                        Some(key) => SpicyLyricsKeyStore::set(&key).await,
                        None => SpicyLyricsKeyStore::clear().await,
                    }
                })
                .await;
                match result {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => error!("Could not store the Spicy Lyrics key: {e}"),
                    Err(e) => error!("Spicy Lyrics key task failed: {e}"),
                }
                let has_key = key.is_some();
                service.set_spicy_key(key);
                {
                    let mut state = shared.borrow_mut();
                    state.key_source = if has_key {
                        KeySource::Keyring
                    } else {
                        KeySource::None
                    };
                    state.loaded_track = None;
                }
                update_key_status(&view, &shared, &service);
                refresh(&model, &service, &view, &shared);
            });
        });
    }

    fn connect_lyrica(&self) {
        let (view, lyrica, shared, service, model) = self.parts();
        self.view.connect_lyrica_mode(move |index| {
            let mode = LyricaMode::from_index(index);
            lyrica.set_mode(mode);
            {
                let mut state = shared.borrow_mut();
                state.lyrica_status.clear();
                state.loaded_track = None;
            }
            service.set_lyrica_url(lyrica.url());
            sync_lyrica(&view, &lyrica, &shared);
            if mode == LyricaMode::Local {
                start_local(&view, &lyrica, &shared, &service);
            }
            refresh(&model, &service, &view, &shared);
        });

        let (view, lyrica, shared, service, model) = self.parts();
        self.view.connect_lyrica_url(move |url| {
            let valid = url.starts_with("http://") || url.starts_with("https://");
            shared.borrow_mut().lyrica_status = if valid {
                String::new()
            } else {
                gettext("The URL must start with http:// or https://")
            };
            if valid {
                lyrica.set_custom_url(&url);
                service.set_lyrica_url(lyrica.url());
                shared.borrow_mut().loaded_track = None;
                refresh(&model, &service, &view, &shared);
            }
            sync_lyrica(&view, &lyrica, &shared);
        });

        let (view, lyrica, shared, service, _) = self.parts();
        self.view.connect_lyrica_local(move |start| {
            if start {
                start_local(&view, &lyrica, &shared, &service);
                return;
            }
            let (view, lyrica, shared) = (view.clone(), Rc::clone(&lyrica), Rc::clone(&shared));
            glib::spawn_future_local(async move {
                let status = match lyrica::stop_local().await {
                    Ok(()) => gettext("Container stopped."),
                    Err(e) => format!("{}: {e}", gettext("Could not stop the container")),
                };
                {
                    let mut state = shared.borrow_mut();
                    state.local_running = false;
                    state.lyrica_status = status;
                }
                sync_lyrica(&view, &lyrica, &shared);
            });
        });
    }

    #[allow(clippy::type_complexity)]
    fn parts(
        &self,
    ) -> (
        LyricsView,
        Rc<LyricaSettings>,
        Rc<RefCell<Shared>>,
        Arc<LyricsService>,
        Rc<AppModel>,
    ) {
        (
            self.view.clone(),
            Rc::clone(&self.lyrica),
            Rc::clone(&self.shared),
            Arc::clone(&self.service),
            Rc::clone(&self.app_model),
        )
    }

    fn update_key_status(&self) {
        update_key_status(&self.view, &self.shared, &self.service);
    }

    fn load_stored_key(&self) {
        if self.shared.borrow().key_source == KeySource::Environment {
            return;
        }
        #[cfg(debug_assertions)]
        if crate::app::demo::enabled() {
            return;
        }
        let service = Arc::clone(&self.service);
        let shared = Rc::clone(&self.shared);
        let view = self.view.clone();
        let model = Rc::clone(&self.app_model);
        glib::spawn_future_local(async move {
            let key = match tokio::spawn(SpicyLyricsKeyStore::get()).await {
                Ok(Ok(key)) => key,
                Ok(Err(e)) => {
                    warn!("Could not read the Spicy Lyrics key from the keyring: {e}");
                    None
                }
                Err(e) => {
                    warn!("Spicy Lyrics key task failed: {e}");
                    None
                }
            };
            let Some(key) = key else { return };
            service.set_spicy_key(Some(key));
            {
                let mut state = shared.borrow_mut();
                state.key_source = KeySource::Keyring;
                state.loaded_track = None;
            }
            update_key_status(&view, &shared, &service);
            refresh(&model, &service, &view, &shared);
        });
    }

    fn sync_clock(&self) {
        let snapshot = self.app_model.get_state().playback.snapshot();
        self.view
            .set_clock(snapshot.position, snapshot.is_playing());
    }
}

fn sync_lyrica(view: &LyricsView, lyrica: &LyricaSettings, shared: &Rc<RefCell<Shared>>) {
    let mode = lyrica.mode();
    let state = shared.borrow();
    let status = if !state.lyrica_status.is_empty() {
        state.lyrica_status.clone()
    } else {
        match mode {
            LyricaMode::Public => gettext("Using the Lyrica project's public instance."),
            LyricaMode::Custom if lyrica.custom_url().is_empty() => {
                gettext("Enter the URL of your Lyrica instance.")
            }
            LyricaMode::Custom => gettext("Using your Lyrica instance."),
            LyricaMode::Local if state.local_running => {
                format!("{} {}", gettext("Local container running at"), lyrica::LOCAL_URL)
            }
            LyricaMode::Local => gettext("The local container is not running."),
            LyricaMode::Off => gettext("Lyrica is off: Spicy Lyrics, then LRCLIB."),
        }
    };
    view.set_lyrica_state(
        mode.index(),
        mode == LyricaMode::Custom,
        &lyrica.custom_url(),
        &status,
        (mode == LyricaMode::Local).then_some(state.local_running),
    );
}

/// Starts the local container and waits until Lyrica answers.
fn start_local(
    view: &LyricsView,
    lyrica: &Rc<LyricaSettings>,
    shared: &Rc<RefCell<Shared>>,
    service: &Arc<LyricsService>,
) {
    shared.borrow_mut().lyrica_status =
        gettext("Starting the container (the first time downloads the image)…");
    sync_lyrica(view, lyrica, shared);
    let (view, lyrica, shared, service) = (
        view.clone(),
        Rc::clone(lyrica),
        Rc::clone(shared),
        Arc::clone(service),
    );
    glib::spawn_future_local(async move {
        let result = match lyrica::start_local().await {
            Ok(()) => {
                // Up to two minutes for the server inside to come up.
                let mut healthy = false;
                for _ in 0..60 {
                    let service = Arc::clone(&service);
                    let up = tokio::spawn(async move {
                        service.lyrica_healthy(lyrica::LOCAL_URL).await
                    })
                    .await
                    .unwrap_or(false);
                    if up {
                        healthy = true;
                        break;
                    }
                    glib::timeout_future(std::time::Duration::from_secs(2)).await;
                }
                if healthy {
                    Ok(())
                } else {
                    Err(gettext("The container started but Lyrica does not answer."))
                }
            }
            Err(e) => Err(format!("{}: {e}", gettext("Could not start the container"))),
        };
        {
            let mut state = shared.borrow_mut();
            state.local_running = result.is_ok();
            state.lyrica_status = result.err().unwrap_or_default();
            state.loaded_track = None;
        }
        sync_lyrica(&view, &lyrica, &shared);
    });
}

fn update_key_status(view: &LyricsView, shared: &Rc<RefCell<Shared>>, service: &LyricsService) {
    let (mut text, removable) = match shared.borrow().key_source {
        KeySource::None => (gettext("No key set: using LRCLIB."), false),
        KeySource::Keyring => (gettext("Key saved in the keyring."), true),
        KeySource::Environment => (
            gettext("Using the key from the RIFF_SPICY_LYRICS_KEY environment variable."),
            false,
        ),
    };
    if let Some(error) = service.last_spicy_error() {
        text = format!("{text}\n{}: {error}", gettext("Last Spicy Lyrics error"));
    }
    view.set_key_status(&text, removable);
}

/// Loads lyrics and artwork for the current track, unless already shown.
fn refresh(
    model: &Rc<AppModel>,
    service: &Arc<LyricsService>,
    view: &LyricsView,
    shared: &Rc<RefCell<Shared>>,
) {
    if !shared.borrow().open {
        return;
    }
    let (song, snapshot) = {
        let state = model.get_state();
        (state.playback.current_song(), state.playback.snapshot())
    };
    let Some(song) = song else {
        shared.borrow_mut().loaded_track = None;
        view.set_track("", "");
        view.set_artwork(None);
        view.show_message("audio-x-generic-symbolic", &gettext("No Track Playing"), None);
        return;
    };
    let track_id = song.rri.id.clone();
    if shared.borrow().loaded_track.as_deref() == Some(track_id.as_str()) {
        view.set_clock(snapshot.position, snapshot.is_playing());
        return;
    }
    shared.borrow_mut().loaded_track = Some(track_id.clone());

    view.set_track(&song.title, &song.artists_name());
    view.set_artwork(None);
    view.show_loading();

    if let Some(url) = song.art.best_for_width(ARTWORK_SIZE as u32) {
        let api = model.api();
        let url = url.to_owned();
        let weak = view.downgrade();
        let shared = Rc::clone(shared);
        let expected = track_id.clone();
        glib::spawn_future_local(async move {
            let texture = api
                .load_image(&url, ARTWORK_SIZE, ARTWORK_SIZE, load::visible())
                .await;
            let current = shared.borrow().loaded_track.as_deref() == Some(expected.as_str());
            if let (Some(view), true) = (weak.upgrade(), current) {
                view.set_artwork(texture.as_ref());
            }
        });
    }

    let query = LyricsQuery {
        track_id: track_id.clone(),
        title: song.title.clone(),
        artist: song
            .artists
            .first()
            .map(|a| a.name.clone())
            .unwrap_or_default(),
        album: song.album.as_ref().map(|a| a.name.clone()),
        duration_ms: song.duration_ms,
    };
    let service = Arc::clone(service);
    let weak = view.downgrade();
    let shared = Rc::clone(shared);
    let model = Rc::clone(model);
    glib::spawn_future_local(async move {
        let fetching = Arc::clone(&service);
        let result = tokio::spawn(async move { fetching.fetch(&query).await }).await;
        let Some(view) = weak.upgrade() else { return };
        update_key_status(&view, &shared, &service);
        if shared.borrow().loaded_track.as_deref() != Some(track_id.as_str()) {
            // The track changed while this was loading.
            return;
        }
        match result {
            Ok(Ok(lyrics)) => {
                view.set_lyrics(lyrics);
                let snapshot = model.get_state().playback.snapshot();
                view.set_clock(snapshot.position, snapshot.is_playing());
            }
            Ok(Err(error)) => {
                // Let a later open retry anything but a definite miss.
                if error != LyricsError::NotFound {
                    shared.borrow_mut().loaded_track = None;
                }
                show_error(&view, &error);
            }
            Err(e) => {
                shared.borrow_mut().loaded_track = None;
                error!("Lyrics task failed: {e}");
                view.show_message(
                    "dialog-error-symbolic",
                    &gettext("Could Not Load Lyrics"),
                    Some(&e.to_string()),
                );
            }
        }
    });
}

fn show_error(view: &LyricsView, error: &LyricsError) {
    match error {
        LyricsError::NotFound => view.show_message(
            "chat-bubble-empty-symbolic",
            &gettext("No Lyrics"),
            Some(&gettext("There are no lyrics for this track yet.")),
        ),
        LyricsError::Unauthorized(detail) => view.show_message(
            "dialog-password-symbolic",
            &gettext("Spicy Lyrics Key Rejected"),
            Some(detail),
        ),
        LyricsError::RateLimited(secs) => view.show_message(
            "preferences-system-time-symbolic",
            &gettext("Too Many Requests"),
            Some(&gettext("Try again in {} seconds.").replace("{}", &secs.to_string())),
        ),
        LyricsError::Service(detail) | LyricsError::Network(detail) => view.show_message(
            "network-error-symbolic",
            &gettext("Could Not Load Lyrics"),
            Some(detail),
        ),
    }
}

impl EventListener for LyricsComponent {
    fn on_event(&mut self, event: &AppEvent) {
        let Some(playback) = event.playback() else {
            return;
        };
        if !self.shared.borrow().open {
            return;
        }
        if playback.changed.contains(PlaybackFields::TRACK) {
            refresh(&self.app_model, &self.service, &self.view, &self.shared);
        }
        if playback
            .changed
            .intersects(PlaybackFields::POSITION | PlaybackFields::STATUS | PlaybackFields::TRACK)
        {
            self.sync_clock();
        }
    }
}
