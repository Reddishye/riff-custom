#[macro_export]
macro_rules! resource {
    ($resource:expr) => {
        concat!("/dev/diegovsky/Riff", $resource)
    };
}

use gettextrs::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;

use crate::app::models::Track;
use crate::app::state::Action;
use crate::app::state::{LibraryAction, PlaylistFields, SessionAction};
use crate::app::{AppAction, AppEvent, AppModel, Dispatcher};
use riff_api::{ApiService, DomainError, Load, LoadPriority};
use riff_core::{library, load};

mod pages;
pub use pages::*;

mod widgets;
pub use widgets::*;

mod shell;
pub use shell::*;

mod player_notifier;
pub use player_notifier::PlayerNotifier;

mod screen;
pub use screen::ScreenModel;

mod queue_loader;
pub use queue_loader::queue_source_tracks;

mod constants;
pub use constants::*;

pub mod utils;

pub mod labels;

pub mod clipboard_link;
pub use clipboard_link::{copy_link_to_clipboard, is_app_copied_link};

pub fn expose_custom_widgets() {
    shell::playback::expose_widgets();
    shell::lyrics::expose_widgets();
    widgets::selection::expose_widgets();
    widgets::drawer::expose_widgets();
    shell::headerbar::expose_widgets();
    shell::device_selector::expose_widgets();
    widgets::details_page::expose_widgets();
    widgets::segmented_button::expose_widgets();
    shell::window::expose_widgets();
    shell::utility_panel::expose_widgets();
    shell::layout::expose_widgets();
}

/// Run an api call that needs no scheduling tag (a mutation).
pub fn dispatch_api_call<F, C>(dispatcher: &Dispatcher, call: C)
where
    C: 'static + Send + Clone + FnOnce() -> F,
    F: Send + Future<Output = Result<AppAction, DomainError>>,
{
    dispatch_api_call_many(dispatcher, move || async { call().await.map(|a| vec![a]) })
}

/// As [`dispatch_api_call`], for several actions.
pub fn dispatch_api_call_many<F, C>(dispatcher: &Dispatcher, call: C)
where
    C: 'static + Send + Clone + FnOnce() -> F,
    F: 'static + Send + Future<Output = Result<Vec<AppAction>, DomainError>>,
{
    spawn_api_call(dispatcher, call)
}

pub fn add_tracks_to_playlist(
    app_model: &AppModel,
    dispatcher: &Dispatcher,
    id: String,
    tracks: Vec<Track>,
    then: Option<AppAction>,
) {
    let api = app_model.api();
    let state = app_model.get_state();
    let lacks_cover = state.library.playlist_lacks_cover(&id);
    let title = state
        .library
        .playlist(&id)
        .map(|p| p.title.clone())
        .unwrap_or_default();
    drop(state);
    let cover_dispatcher = dispatcher.clone();
    let tag = load::visible();
    dispatch_api_call_many(dispatcher, move || async move {
        let added = library::add_tracks_to_playlist(&api, &id, tracks, tag).await?;
        let mut actions: Vec<AppAction> = then.into_iter().collect();
        if added.tracks.is_empty() {
            actions.push(AppAction::ShowNotification(
                labels::already_in_playlist_label(&title),
            ));
            return Ok(actions);
        }
        if lacks_cover {
            refresh_playlist_cover(&cover_dispatcher, api, id.clone(), true);
        }
        actions.push(
            LibraryAction::PlaylistEdited(id, PlaylistFields::INFO | PlaylistFields::TRACKS).into(),
        );
        actions.push(AppAction::ShowNotification(if added.skipped == 0 {
            labels::added_to_playlist_label(&title)
        } else {
            labels::added_to_playlist_skipping_label(&title, added.skipped)
        }));
        Ok(actions)
    })
}

pub fn upload_playlist_cover(
    dispatcher: &Dispatcher,
    api: Arc<ApiService>,
    id: String,
    cover: Vec<u8>,
) {
    let tag = load::visible();
    dispatch_api_call_many(dispatcher, move || async move {
        match library::upload_playlist_cover(&api, id.clone(), cover, tag).await {
            Ok(art) => Ok(art.into_iter().map(AppAction::from).collect()),
            Err(e) => {
                error!("could not upload the cover of playlist {id}: {e}");
                Ok(vec![AppAction::ShowNotification(gettext(
                    // translators: This notification is shown when uploading the cover of a playlist failed.
                    "The playlist's cover could not be uploaded.",
                ))])
            }
        }
    })
}

pub fn refresh_playlist_cover(
    dispatcher: &Dispatcher,
    api: Arc<ApiService>,
    id: String,
    poll: bool,
) {
    dispatch_api_call_many(dispatcher, move || async move {
        let cover = library::refreshed_playlist_cover(&api, &id, poll).await;
        Ok(cover
            .map(|art| AppAction::Core(LibraryAction::SetPlaylistArt(id, art).into()))
            .into_iter()
            .collect())
    })
}

/// Run an api read for the current page, tagged [`LoadPriority::Visible`].
///
/// Built here rather than inside the closure, so a read issued just before a
/// navigation cannot pick up the new epoch and compete with the page the user
/// moved to.
pub fn dispatch_api_read<F, C>(dispatcher: &Dispatcher, call: C)
where
    C: 'static + Send + Clone + FnOnce(Load) -> F,
    F: Send + Future<Output = Result<AppAction, DomainError>>,
{
    dispatch_api_read_many(dispatcher, move |load| async move {
        call(load).await.map(|a| vec![a])
    })
}

/// As [`dispatch_api_read`], for several actions.
pub fn dispatch_api_read_many<F, C>(dispatcher: &Dispatcher, call: C)
where
    C: 'static + Send + Clone + FnOnce(Load) -> F,
    F: 'static + Send + Future<Output = Result<Vec<AppAction>, DomainError>>,
{
    let load = load::at(LoadPriority::Visible);
    spawn_api_call(dispatcher, move || call(load))
}

fn spawn_api_call<F, C>(dispatcher: &Dispatcher, call: C)
where
    C: 'static + Send + Clone + FnOnce() -> F,
    F: 'static + Send + Future<Output = Result<Vec<AppAction>, DomainError>>,
{
    let dispatcher = dispatcher.clone();
    tokio::spawn(async move {
        dispatcher.dispatch_many(resolve_api_call(call).await.0);
    });
}

pub fn error_actions(err: DomainError) -> Vec<AppAction> {
    match err {
        DomainError::NoToken | DomainError::Shed => vec![],
        DomainError::RateLimited { .. } => {
            error!("Spotify API error: rate limited");
            vec![AppAction::ShowNotification(gettext(
                // translators: This notification is shown when Spotify throttles requests.
                "Rate limited by Spotify. Please wait a moment and try again.",
            ))]
        }
        err => {
            #[cfg(debug_assertions)]
            if riff_api::is_simulate_offline() {
                return vec![];
            }
            error!("Spotify API error: {}", err);
            vec![AppAction::ShowNotification(gettext(
                // translators: This notification is the default message for unhandled errors. Logs refer to console output.
                "An error occured. Check logs for details!",
            ))]
        }
    }
}

/// Resolves an api call to the actions it produces, alongside whether the
/// underlying call ultimately succeeded (after any internal auth retry).
async fn resolve_api_call<F, C>(call: C) -> (Vec<AppAction>, bool)
where
    C: Clone + FnOnce() -> F,
    F: Future<Output = Result<Vec<AppAction>, DomainError>>,
{
    let first_call = call.clone();
    match first_call().await {
        Ok(actions) => (actions, true),
        Err(DomainError::AuthExpired) => match call().await {
            Ok(actions) => (actions, true),
            Err(_) => (
                vec![AppAction::Core(Action::Session(
                    SessionAction::TokenRejected,
                ))],
                false,
            ),
        },
        Err(err) => (error_actions(err), false),
    }
}

thread_local!(static CSS_ADDED: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new()));

pub fn display_add_css_provider(resource: &'static str) {
    CSS_ADDED.with(|set| {
        if set.borrow().contains(resource) {
            return;
        }

        set.borrow_mut().insert(resource);

        let provider = gtk::CssProvider::new();
        provider.load_from_resource(resource);

        gtk::style_context_add_provider_for_display(
            &gdk::Display::default().unwrap(),
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    });
}

pub trait EventListener {
    fn on_event(&mut self, _: &AppEvent) {}
}

pub trait Component {
    fn get_root_widget(&self) -> &gtk::Widget;

    fn get_children(&mut self) -> Option<&mut Vec<Box<dyn EventListener>>> {
        None
    }

    fn broadcast_event(&mut self, event: &AppEvent) {
        if let Some(children) = self.get_children() {
            for child in children.iter_mut() {
                child.on_event(event);
            }
        }
    }
}

pub trait ListenerComponent: Component + EventListener {}
impl<T> ListenerComponent for T where T: Component + EventListener {}
