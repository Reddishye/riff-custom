//! A demo provider with an invented catalog, for screenshots: no account, no
//! network. Debug builds only; enabled with `RIFF_DEMO=1` (see
//! `scripts/demo.sh`, which also isolates settings and caches).

pub mod art;
pub mod catalog;
mod lyrics;

use std::sync::Arc;

use async_trait::async_trait;

use crate::error::DomainError;
use crate::models::*;
use crate::providers::MusicProvider;
use crate::remote::ProviderCapabilities;
use crate::service::ApiService;

pub use lyrics::lyrics_for;

/// Whether the app runs on the demo catalog.
pub fn enabled() -> bool {
    std::env::var_os("RIFF_DEMO").is_some_and(|v| v == "1")
}

/// An API service backed by the demo catalog. No disk cache: nothing from a
/// real account can be read back.
pub fn demo_service() -> ApiService {
    ApiService::new(Arc::new(DemoProvider), 64 * 1024 * 1024, 0)
}

fn not_found(resource: &str) -> DomainError {
    DomainError::NotFound {
        resource: resource.to_owned(),
    }
}

struct DemoProvider;

#[async_trait]
impl MusicProvider for DemoProvider {
    async fn get_album(&self, id: &str) -> Result<Album, DomainError> {
        catalog::album_index(id)
            .map(catalog::album)
            .ok_or_else(|| not_found(id))
    }

    async fn get_album_tracks(
        &self,
        id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page<Track>, DomainError> {
        let index = catalog::album_index(id).ok_or_else(|| not_found(id))?;
        Ok(catalog::page(&catalog::album_tracks(index), offset, limit))
    }

    async fn get_saved_albums(&self, offset: usize, limit: usize) -> Result<Page<Album>, DomainError> {
        Ok(catalog::page(&catalog::albums(), offset, limit))
    }

    async fn check_saved_albums(&self, ids: &str) -> Result<Vec<bool>, DomainError> {
        Ok(ids.split(',').map(|_| true).collect())
    }

    async fn save_albums(&self, _ids: &str) -> Result<(), DomainError> {
        Ok(())
    }

    async fn remove_albums(&self, _ids: &str) -> Result<(), DomainError> {
        Ok(())
    }

    async fn get_track(&self, id: &str) -> Result<Track, DomainError> {
        catalog::track_by_id(id).ok_or_else(|| not_found(id))
    }

    async fn get_saved_tracks(&self, offset: usize, limit: usize) -> Result<Page<Track>, DomainError> {
        Ok(catalog::page(&catalog::saved_tracks(), offset, limit))
    }

    async fn check_saved_tracks(&self, ids: Vec<String>) -> Result<Vec<bool>, DomainError> {
        Ok(ids
            .iter()
            .map(|id| catalog::track_by_id(id).and_then(|t| t.saved).unwrap_or(false))
            .collect())
    }

    async fn save_tracks(&self, _ids: Vec<String>) -> Result<(), DomainError> {
        Ok(())
    }

    async fn remove_tracks(&self, _ids: Vec<String>) -> Result<(), DomainError> {
        Ok(())
    }

    async fn get_saved_playlists(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<Page<Playlist>, DomainError> {
        Ok(catalog::page(&catalog::playlists(), offset, limit))
    }

    async fn get_playlist(&self, id: &str) -> Result<Playlist, DomainError> {
        catalog::playlist_index(id)
            .map(catalog::playlist)
            .ok_or_else(|| not_found(id))
    }

    async fn get_playlist_item_uris(
        &self,
        id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<Option<String>>, usize), DomainError> {
        let index = catalog::playlist_index(id).ok_or_else(|| not_found(id))?;
        let tracks = catalog::playlist_tracks(index);
        let uris = tracks
            .iter()
            .skip(offset)
            .take(limit)
            .map(|t| t.rri.uri.clone())
            .collect();
        Ok((uris, tracks.len()))
    }

    async fn get_playlist_tracks(
        &self,
        id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page<Track>, DomainError> {
        let index = catalog::playlist_index(id).ok_or_else(|| not_found(id))?;
        Ok(catalog::page(&catalog::playlist_tracks(index), offset, limit))
    }

    async fn add_to_playlist(
        &self,
        _id: &str,
        _uris: Vec<String>,
        _position: Option<i32>,
    ) -> Result<(), DomainError> {
        Ok(())
    }

    async fn remove_from_playlist(
        &self,
        _id: &str,
        _uris: Vec<String>,
        _snapshot_id: Option<&str>,
    ) -> Result<(), DomainError> {
        Ok(())
    }

    async fn create_playlist(
        &self,
        _user_id: &str,
        _name: &str,
        _public: Option<bool>,
        _collaborative: Option<bool>,
        _description: Option<&str>,
    ) -> Result<Playlist, DomainError> {
        Err(DomainError::Unsupported("creating playlists in the demo"))
    }

    async fn upload_playlist_cover(&self, _id: &str, _jpeg: String) -> Result<(), DomainError> {
        Err(DomainError::Unsupported("playlist covers in the demo"))
    }

    async fn follow_playlist(&self, _id: &str) -> Result<(), DomainError> {
        Ok(())
    }

    async fn unfollow_playlist(&self, _id: &str) -> Result<(), DomainError> {
        Ok(())
    }

    async fn update_playlist_details(
        &self,
        _id: &str,
        _name: Option<&str>,
        _public: Option<bool>,
        _collaborative: Option<bool>,
        _description: Option<&str>,
    ) -> Result<(), DomainError> {
        Ok(())
    }

    async fn set_playlist_public(&self, _id: &str, _public: bool) -> Result<(), DomainError> {
        Ok(())
    }

    async fn get_artist(&self, id: &str) -> Result<Artist, DomainError> {
        let index = catalog::artist_index(id).ok_or_else(|| not_found(id))?;
        Ok(catalog::artists().swap_remove(index))
    }

    async fn get_artist_albums(
        &self,
        id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page<Album>, DomainError> {
        let index = catalog::artist_index(id).ok_or_else(|| not_found(id))?;
        Ok(catalog::page(&catalog::artist_albums(index), offset, limit))
    }

    async fn get_artist_top_tracks(&self, id: &str) -> Result<Vec<Track>, DomainError> {
        let index = catalog::artist_index(id).ok_or_else(|| not_found(id))?;
        Ok(catalog::artist_albums(index)
            .into_iter()
            .flat_map(|a| a.tracks.map(|t| t.items).unwrap_or_default())
            .take(10)
            .collect())
    }

    async fn get_followed_artists(
        &self,
        _after: Option<&str>,
        _limit: usize,
    ) -> Result<(Vec<Artist>, Option<String>), DomainError> {
        Ok((catalog::artists(), None))
    }

    async fn follow_artists(&self, _ids: &str) -> Result<(), DomainError> {
        Ok(())
    }

    async fn unfollow_artists(&self, _ids: &str) -> Result<(), DomainError> {
        Ok(())
    }

    async fn check_following_artists(&self, ids: &str) -> Result<Vec<bool>, DomainError> {
        Ok(ids.split(',').map(|_| true).collect())
    }

    async fn get_current_user(&self) -> Result<User, DomainError> {
        Ok(catalog::user())
    }

    async fn get_user(&self, _id: &str) -> Result<User, DomainError> {
        Ok(catalog::user())
    }

    async fn get_user_playlists(
        &self,
        _id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page<Playlist>, DomainError> {
        Ok(catalog::page(&catalog::playlists(), offset, limit))
    }

    async fn search(
        &self,
        query: &str,
        _offset: usize,
        _limit: usize,
    ) -> Result<SearchResults, DomainError> {
        Ok(catalog::search(query))
    }

    async fn search_scoped(
        &self,
        query: &str,
        kind: SearchType,
        _offset: usize,
        _limit: usize,
    ) -> Result<SearchResults, DomainError> {
        let all = catalog::search(query);
        Ok(match kind {
            SearchType::Track => SearchResults {
                tracks: all.tracks,
                ..Default::default()
            },
            SearchType::Album => SearchResults {
                albums: all.albums,
                ..Default::default()
            },
            SearchType::Artist => SearchResults {
                artists: all.artists,
                ..Default::default()
            },
            SearchType::Playlist => SearchResults {
                playlists: all.playlists,
                ..Default::default()
            },
        })
    }

    async fn get_tracks(&self, ids: &[String]) -> Result<Vec<(String, Track)>, DomainError> {
        Ok(ids
            .iter()
            .filter_map(|id| catalog::track_by_id(id).map(|t| (id.clone(), t)))
            .collect())
    }

    fn capabilities(&self) -> ProviderCapabilities {
        // No Spotify Connect: playback stays in the local queue.
        ProviderCapabilities {
            remote_devices: false,
        }
    }

    fn invalidate_config(&self) {}
}
