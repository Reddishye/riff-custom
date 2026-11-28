use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use super::{lrclib, lyrica, spicy, Lyrics};

const USER_AGENT: &str = "riff lyrics client";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Well inside Spicy Lyrics' 30-day storage cap, and memory only.
const FOUND_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const NOT_FOUND_TTL: Duration = Duration::from_secs(10 * 60);
const CACHE_CAPACITY: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LyricsError {
    #[error("no lyrics found for this track")]
    NotFound,
    #[error("the Spicy Lyrics key was rejected: {0}")]
    Unauthorized(String),
    #[error("rate limited, retry in {0} s")]
    RateLimited(u64),
    #[error("lyrics service error: {0}")]
    Service(String),
    #[error("network error: {0}")]
    Network(String),
}

/// What is known about the track; Lyrica and LRCLIB match on metadata.
#[derive(Clone, Debug)]
pub struct LyricsQuery {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: u32,
}

enum Cached {
    Found(Arc<Lyrics>),
    NotFound,
}

struct CacheEntry {
    at: Instant,
    value: Cached,
}

/// A Spotify track id: 22 base62 characters.
fn is_spotify_id(id: &str) -> bool {
    id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub struct LyricsService {
    http: reqwest::Client,
    spicy_key: RwLock<Option<String>>,
    spicy_blocked_until: Mutex<Option<Instant>>,
    last_spicy_error: Mutex<Option<LyricsError>>,
    /// Base URL of the Lyrica instance; `None` skips it.
    lyrica_url: RwLock<Option<String>>,
    cache: Mutex<HashMap<String, CacheEntry>>,
}

impl LyricsService {
    pub fn new(spicy_key: Option<String>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("Failed to build the lyrics HTTP client");
        Self {
            http,
            spicy_key: RwLock::new(spicy_key.filter(|k| !k.trim().is_empty())),
            spicy_blocked_until: Mutex::new(None),
            last_spicy_error: Mutex::new(None),
            lyrica_url: RwLock::new(None),
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn has_spicy_key(&self) -> bool {
        self.spicy_key.read().unwrap().is_some()
    }

    /// Replaces the key and forgets cached answers fetched without it.
    pub fn set_spicy_key(&self, key: Option<String>) {
        *self.spicy_key.write().unwrap() = key.filter(|k| !k.trim().is_empty());
        *self.spicy_blocked_until.lock().unwrap() = None;
        *self.last_spicy_error.lock().unwrap() = None;
        self.cache.lock().unwrap().clear();
    }

    /// Sets the Lyrica instance to ask, or `None` to skip Lyrica.
    pub fn set_lyrica_url(&self, url: Option<String>) {
        let url = url
            .map(|u| u.trim().trim_end_matches('/').to_owned())
            .filter(|u| u.starts_with("http://") || u.starts_with("https://"));
        *self.lyrica_url.write().unwrap() = url;
        self.cache.lock().unwrap().clear();
    }

    /// Whether a Lyrica instance answers its health check.
    pub async fn lyrica_healthy(&self, base_url: &str) -> bool {
        let url = format!("{}/health", base_url.trim_end_matches('/'));
        match self.http.get(url).timeout(Duration::from_secs(5)).send().await {
            Ok(response) => response.status().is_success(),
            Err(_) => false,
        }
    }

    /// The last Spicy Lyrics failure other than a miss, cleared on success.
    /// Shown to the user even when LRCLIB answered in its place.
    pub fn last_spicy_error(&self) -> Option<LyricsError> {
        self.last_spicy_error.lock().unwrap().clone()
    }

    fn cached(&self, track_id: &str) -> Option<Result<Arc<Lyrics>, LyricsError>> {
        let cache = self.cache.lock().unwrap();
        let entry = cache.get(track_id)?;
        match &entry.value {
            Cached::Found(lyrics) if entry.at.elapsed() < FOUND_TTL => Some(Ok(lyrics.clone())),
            Cached::NotFound if entry.at.elapsed() < NOT_FOUND_TTL => {
                Some(Err(LyricsError::NotFound))
            }
            _ => None,
        }
    }

    fn remember(&self, track_id: &str, value: Cached) {
        let mut cache = self.cache.lock().unwrap();
        if cache.len() >= CACHE_CAPACITY && !cache.contains_key(track_id) {
            if let Some(oldest) = cache
                .iter()
                .min_by_key(|(_, entry)| entry.at)
                .map(|(key, _)| key.clone())
            {
                cache.remove(&oldest);
            }
        }
        cache.insert(
            track_id.to_owned(),
            CacheEntry {
                at: Instant::now(),
                value,
            },
        );
    }

    pub async fn fetch(&self, query: &LyricsQuery) -> Result<Arc<Lyrics>, LyricsError> {
        // The demo catalog's songs never reach a lyrics service.
        #[cfg(debug_assertions)]
        if query.track_id.starts_with(crate::demo::catalog::PREFIX) {
            return crate::demo::lyrics_for(&query.track_id)
                .map(Arc::new)
                .ok_or(LyricsError::NotFound);
        }

        if let Some(cached) = self.cached(&query.track_id) {
            return cached;
        }

        let key = self.spicy_key.read().unwrap().clone();
        // Local files and podcast episodes have no Spotify track id.
        let spicy_result = match key {
            Some(key) if is_spotify_id(&query.track_id) && !self.spicy_blocked() => {
                let result = self.fetch_spicy(&key, query).await;
                *self.last_spicy_error.lock().unwrap() = match &result {
                    Err(e) if *e != LyricsError::NotFound => Some(e.clone()),
                    _ => None,
                };
                Some(result)
            }
            _ => None,
        };

        let result = match spicy_result {
            Some(Ok(lyrics)) => Ok(lyrics),
            other => {
                if let Some(Err(e)) = &other {
                    if *e != LyricsError::NotFound {
                        warn!("Spicy Lyrics failed, falling back to LRCLIB: {e}");
                    }
                }
                let lyrica_url = self.lyrica_url.read().unwrap().clone();
                let lyrica_result = match lyrica_url {
                    Some(url) => Some(self.fetch_lyrica(&url, query).await),
                    None => None,
                };
                match lyrica_result {
                    Some(Ok(lyrics)) => return self.finish(query, Ok(lyrics)),
                    Some(Err(LyricsError::NotFound)) | None => {}
                    Some(Err(e)) => warn!("Lyrica failed, falling back to LRCLIB: {e}"),
                }
                match self.fetch_lrclib(query).await {
                    Ok(lyrics) => Ok(lyrics),
                    // A key problem is more useful to show than LRCLIB's miss.
                    Err(LyricsError::NotFound) => match other {
                        Some(Err(e @ LyricsError::Unauthorized(_))) => Err(e),
                        _ => Err(LyricsError::NotFound),
                    },
                    Err(e) => Err(e),
                }
            }
        };

        self.finish(query, result)
    }

    fn finish(
        &self,
        query: &LyricsQuery,
        result: Result<Arc<Lyrics>, LyricsError>,
    ) -> Result<Arc<Lyrics>, LyricsError> {
        match &result {
            Ok(lyrics) => self.remember(&query.track_id, Cached::Found(lyrics.clone())),
            Err(LyricsError::NotFound) => self.remember(&query.track_id, Cached::NotFound),
            Err(_) => {}
        }
        result
    }

    async fn fetch_lyrica(
        &self,
        base_url: &str,
        query: &LyricsQuery,
    ) -> Result<Arc<Lyrics>, LyricsError> {
        let response = self
            .http
            .get(format!("{base_url}/lyrics/"))
            .query(&[
                ("artist", query.artist.as_str()),
                ("song", query.title.as_str()),
                ("timestamps", "true"),
                ("word", "true"),
            ])
            // Free-tier instances can take a while to wake up.
            .timeout(Duration::from_secs(25))
            .send()
            .await
            .map_err(|e| LyricsError::Network(e.to_string()))?;
        let status = response.status();
        match status.as_u16() {
            404 => return Err(LyricsError::NotFound),
            429 => {
                let secs = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(60);
                return Err(LyricsError::RateLimited(secs));
            }
            _ if !status.is_success() => {
                return Err(LyricsError::Service(format!("Lyrica answered HTTP {status}")))
            }
            _ => {}
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| LyricsError::Network(e.to_string()))?;
        let parsed: lyrica::Response = serde_json::from_slice(&bytes)
            .map_err(|e| LyricsError::Service(format!("unexpected Lyrica response: {e}")))?;
        lyrica::into_lyrics(parsed, query.duration_ms)
            .map(Arc::new)
            .ok_or(LyricsError::NotFound)
    }

    fn spicy_blocked(&self) -> bool {
        let mut blocked = self.spicy_blocked_until.lock().unwrap();
        match *blocked {
            Some(until) if Instant::now() < until => true,
            Some(_) => {
                *blocked = None;
                false
            }
            None => false,
        }
    }

    fn block_spicy_for(&self, secs: u64) {
        *self.spicy_blocked_until.lock().unwrap() =
            Some(Instant::now() + Duration::from_secs(secs.max(1)));
    }

    async fn fetch_spicy(
        &self,
        key: &str,
        query: &LyricsQuery,
    ) -> Result<Arc<Lyrics>, LyricsError> {
        let url = format!("{}{}", spicy::BASE_URL, query.track_id);
        let response = self
            .http
            .get(url)
            .bearer_auth(key)
            .send()
            .await
            .map_err(|e| LyricsError::Network(e.to_string()))?;
        let status = response.status();
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        let bytes = response
            .bytes()
            .await
            .map_err(|e| LyricsError::Network(e.to_string()))?;

        if status.is_success() {
            return spicy::parse(&bytes)
                .map(Arc::new)
                .map_err(|e| LyricsError::Service(format!("unexpected response: {e}")));
        }

        let detail = serde_json::from_slice::<spicy::Envelope<spicy::ErrorBody>>(&bytes)
            .map(|e| format!("{} ({})", e.body.message, e.body.error))
            .unwrap_or_else(|_| format!("HTTP {status}"));
        Err(match status.as_u16() {
            404 => LyricsError::NotFound,
            401 | 403 => LyricsError::Unauthorized(detail),
            429 | 503 => {
                let secs = retry_after.unwrap_or(60);
                self.block_spicy_for(secs);
                if status.as_u16() == 429 {
                    LyricsError::RateLimited(secs)
                } else {
                    LyricsError::Service(detail)
                }
            }
            _ => LyricsError::Service(detail),
        })
    }

    async fn fetch_lrclib(&self, query: &LyricsQuery) -> Result<Arc<Lyrics>, LyricsError> {
        let duration_s = (query.duration_ms + 500) / 1000;
        let mut params = vec![
            ("track_name", query.title.clone()),
            ("artist_name", query.artist.clone()),
            ("duration", duration_s.to_string()),
        ];
        if let Some(album) = &query.album {
            params.push(("album_name", album.clone()));
        }
        let response = self
            .http
            .get(lrclib::GET_URL)
            .query(&params)
            .send()
            .await
            .map_err(|e| LyricsError::Network(e.to_string()))?;
        let status = response.status();
        if status.as_u16() == 404 {
            return Err(LyricsError::NotFound);
        }
        if !status.is_success() {
            return Err(LyricsError::Service(format!("LRCLIB answered HTTP {status}")));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| LyricsError::Network(e.to_string()))?;
        let record: lrclib::Record = serde_json::from_slice(&bytes)
            .map_err(|e| LyricsError::Service(format!("unexpected LRCLIB response: {e}")))?;
        lrclib::into_lyrics(record, query.duration_ms)
            .map(Arc::new)
            .ok_or(LyricsError::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_spotify_ids_reach_the_spicy_url() {
        assert!(is_spotify_id("4cOdK2wGLETKBW3PvgPWqT"));
        assert!(!is_spotify_id("4cOdK2wGLETKBW3PvgPWq"));
        assert!(!is_spotify_id("../../v1/search?q=abcd"));
        assert!(!is_spotify_id("spotify:local:a:b:c:12"));
    }
}
