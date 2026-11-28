//! The demo mode (`RIFF_DEMO=1`, debug builds only): an invented catalog and
//! a song "playing", for screenshots. No account is used: the saved login is
//! never restored, and no request leaves the machine (see riff_api::demo).

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use riff_api::demo::catalog::{self, PLAYING_ALBUM, PLAYING_TRACK};
use riff_api::remote::RemoteContext;
use riff_core::remote::{CurrentDevice, PlaybackView, Playing, UpNext};

use crate::app::components::EventListener;
use crate::app::state::{Event, PlaybackAction, SessionStatus};
use crate::app::{AppEvent, AppModel, Dispatcher};

/// Mid-way through a line with a background vocal, for the lyrics shot.
const POSITION_MS: u32 = 29_400;

pub fn enabled() -> bool {
    riff_api::demo::enabled()
}

fn playing_view() -> PlaybackView {
    let album = catalog::album(PLAYING_ALBUM);
    let tracks = catalog::album_tracks(PLAYING_ALBUM);
    let current = tracks[PLAYING_TRACK].clone();
    PlaybackView {
        online: true,
        current: CurrentDevice::ThisDevice,
        others: vec![],
        this_device_listed: true,
        playback: Some(Playing {
            track_id: Some(current.rri.id.clone()),
            duration_ms: Some(current.duration_ms),
            track: Some(current),
            context: Some(RemoteContext::Album(album.rri.id)),
            is_playing: true,
            position_ms: POSITION_MS,
            shuffle: false,
            repeat: Default::default(),
            next: tracks
                .into_iter()
                .skip(PLAYING_TRACK + 1)
                .map(|track| UpNext {
                    track_id: track.rri.id.clone(),
                    queued: false,
                    track: Some(track),
                })
                .collect(),
            volume_percent: Some(70),
            queue_revision: "demo".into(),
        }),
    }
}

/// Puts the demo song on once "logged in", and back if anything clears it.
pub struct DemoDriver {
    app_model: Rc<AppModel>,
    dispatcher: Dispatcher,
    shown: Rc<Cell<bool>>,
}

impl DemoDriver {
    pub fn new(app_model: Rc<AppModel>, dispatcher: Dispatcher) -> Self {
        Self {
            app_model,
            dispatcher,
            shown: Rc::default(),
        }
    }

    fn show_soon(&self) {
        let dispatcher = self.dispatcher.clone();
        let shown = Rc::clone(&self.shown);
        // After the login settles and the local queue has started.
        glib::timeout_add_local_once(Duration::from_millis(800), move || {
            shown.set(true);
            dispatcher.dispatch(PlaybackAction::Show(Box::new(playing_view())).into());
        });
    }
}

impl EventListener for DemoDriver {
    fn on_event(&mut self, event: &AppEvent) {
        if let AppEvent::Core(Event::Session(session)) = event {
            if session.status == SessionStatus::LoggedIn && !self.shown.get() {
                self.show_soon();
            }
        }
        if event.playback().is_some()
            && self.shown.get()
            && self.app_model.get_state().playback.current_song().is_none()
        {
            self.shown.set(false);
            self.show_soon();
        }
    }
}
