use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;

use riff_core::load;

use super::NowPlayingCard;
use crate::app::components::EventListener;
use crate::app::models::TrackExt;
use crate::app::state::{HomePage, NavigationAction, PlaybackFields, Route};
use crate::app::{AppEvent, AppModel, Dispatcher, SongsSource};

const ART_SIZE: i32 = 128;

pub struct NowPlayingCardComponent {
    card: NowPlayingCard,
    app_model: Rc<AppModel>,
    /// The song and context shown, to tell real changes from repeats.
    track_id: RefCell<Option<String>>,
    context: Rc<RefCell<Option<SongsSource>>>,
}

fn context_kind(source: &SongsSource) -> Option<String> {
    match source {
        SongsSource::Playlist(_) => Some(gettext("Playlist")),
        SongsSource::Album(_) => Some(gettext("Album")),
        SongsSource::Artist(_) => Some(gettext("Artist")),
        SongsSource::SavedTracks => Some(gettext("Saved Tracks")),
        // Played from search results: no album or playlist to show.
        SongsSource::Search(_) => None,
    }
}

impl NowPlayingCardComponent {
    pub fn new(app_model: Rc<AppModel>, dispatcher: Dispatcher) -> Self {
        let card = NowPlayingCard::default();
        card.connect_clicked(move |_| {
            dispatcher.dispatch(NavigationAction::Go(Route::Home(HomePage::NowPlaying)).into());
        });
        let this = Self {
            card,
            app_model,
            track_id: RefCell::default(),
            context: Rc::default(),
        };
        this.update_track(false);
        this.update_context();
        this.update_playing();
        this
    }

    pub fn widget(&self) -> &NowPlayingCard {
        &self.card
    }

    fn update_playing(&self) {
        self.card
            .set_playing(self.app_model.get_state().playback.is_playing());
    }

    fn update_track(&self, announce: bool) {
        let song = self.app_model.get_state().playback.current_song();
        let Some(song) = song else {
            self.track_id.replace(None);
            self.context.replace(None);
            self.card.set_idle();
            return;
        };
        let changed = self.track_id.borrow().as_deref() != Some(song.rri.id.as_str());
        if !changed {
            return;
        }
        let was_playing_something = self.track_id.replace(Some(song.rri.id.clone())).is_some();
        self.card.set_song(&song.title, &song.artists_name());
        self.card.set_song_art(None);

        if let Some(url) = song.art.best_for_width(ART_SIZE as u32) {
            let api = self.app_model.api();
            let url = url.to_owned();
            let card = self.card.downgrade();
            let context = Rc::clone(&self.context);
            let track_id = song.rri.id.clone();
            let app_model = Rc::clone(&self.app_model);
            glib::spawn_future_local(async move {
                let texture = api.load_image(&url, ART_SIZE, ART_SIZE, load::visible()).await;
                let Some(card) = card.upgrade() else { return };
                let current = app_model.get_state().playback.current_song_id();
                if current.as_deref() != Some(track_id.as_str()) {
                    return;
                }
                card.set_song_art(texture.as_ref());
                // An album's cover is the song's.
                if matches!(*context.borrow(), Some(SongsSource::Album(_))) {
                    card.set_context_art(texture.as_ref());
                }
            });
        }
        if announce && was_playing_something {
            self.card.announce_song();
        } else {
            self.card.announce_song_quietly();
        }
    }

    fn update_context(&self) {
        let (source, name, song) = {
            let state = self.app_model.get_state();
            (
                state.playback.current_source(),
                state.playback.current_context_name(),
                state.playback.current_song(),
            )
        };
        let Some(song) = song else { return };
        let kind = source.as_ref().and_then(context_kind);
        let (Some(source), Some(kind)) = (source, kind) else {
            self.context.replace(None);
            self.card.set_context(None);
            return;
        };

        let fallback_name = match &source {
            SongsSource::Album(_) => song.album.as_ref().map(|a| a.name.clone()),
            SongsSource::Playlist(id) => self
                .app_model
                .get_state()
                .library
                .playlist(id)
                .map(|p| p.title.clone()),
            _ => None,
        };
        let title = name.or(fallback_name).unwrap_or_else(|| kind.clone());
        self.card.set_context(Some((&kind, &title)));

        let same_source = self.context.borrow().as_ref() == Some(&source);
        if same_source {
            return;
        }
        self.context.replace(Some(source.clone()));
        self.card.set_context_art(None);
        self.load_context_art(source);
    }

    fn load_context_art(&self, source: SongsSource) {
        let api = self.app_model.api();
        let library_url = match &source {
            SongsSource::Playlist(id) => self
                .app_model
                .get_state()
                .library
                .playlist(id)
                .and_then(|p| p.art.best_for_width(ART_SIZE as u32).map(str::to_owned)),
            _ => None,
        };
        let card = self.card.downgrade();
        let context = Rc::clone(&self.context);
        let app_model = Rc::clone(&self.app_model);
        glib::spawn_future_local(async move {
            let url = match &source {
                // The song's cover, set with it.
                SongsSource::Album(_) => {
                    let song = app_model.get_state().playback.current_song();
                    song.and_then(|s| s.art.best_for_width(ART_SIZE as u32).map(str::to_owned))
                }
                SongsSource::Playlist(id) => match library_url {
                    Some(url) => Some(url),
                    None => api
                        .get_playlist(id, load::visible())
                        .await
                        .ok()
                        .and_then(|p| p.art.best_for_width(ART_SIZE as u32).map(str::to_owned)),
                },
                SongsSource::Artist(id) => api
                    .get_artist(id, load::visible())
                    .await
                    .ok()
                    .and_then(|a| a.art.best_for_width(ART_SIZE as u32).map(str::to_owned)),
                SongsSource::SavedTracks | SongsSource::Search(_) => None,
            };
            let texture = match url {
                Some(url) => api.load_image(&url, ART_SIZE, ART_SIZE, load::visible()).await,
                None => None,
            };
            let Some(card) = card.upgrade() else { return };
            if context.borrow().as_ref() == Some(&source) {
                card.set_context_art(texture.as_ref());
            }
        });
    }
}

impl EventListener for NowPlayingCardComponent {
    fn on_event(&mut self, event: &AppEvent) {
        if let Some(playback) = event.playback() {
            if playback.changed.contains(PlaybackFields::TRACK) {
                self.update_track(true);
            }
            if playback
                .changed
                .intersects(PlaybackFields::TRACK | PlaybackFields::CONTEXT)
            {
                self.update_context();
            }
            if playback
                .changed
                .intersects(PlaybackFields::STATUS | PlaybackFields::TRACK)
            {
                self.update_playing();
            }
        }
        // The context's name arrives later, with the queue.
        if event.queue_changed() {
            self.update_context();
        }
    }
}
