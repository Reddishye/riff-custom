//! The demo catalog: invented artists, albums, tracks and playlists, with
//! procedural covers (`demo:` image URLs, see `art.rs`). Nothing here
//! exists on any streaming service.

use crate::models::*;

pub const USER_ID: &str = "demo";
pub const PREFIX: &str = "demo";

const ARTISTS: &[&str] = &[
    "Nova Lumen",
    "Coral Static",
    "Ivy Meridian",
    "Los Faros Azules",
    "Kairo Bloom",
    "Velvet Atlas",
    "Marea Baja",
    "Ondine & the Tides",
];

/// (title, artist index, year)
const ALBUMS: &[(&str, usize, i32)] = &[
    ("Neon Tides", 0, 2026),
    ("Paper Moons", 1, 2025),
    ("Golden Hour Radio", 2, 2026),
    ("Sal y Neón", 3, 2024),
    ("Afterglow", 4, 2026),
    ("Midnight Orchard", 5, 2025),
    ("Glass Gardens", 6, 2023),
    ("Low Tide FM", 7, 2026),
    ("Static Bloom", 1, 2024),
    ("Cielo Eléctrico", 3, 2026),
    ("Satellite Hearts", 0, 2025),
    ("Northern Lights Club", 5, 2026),
];

const TRACK_WORDS_A: &[&str] = &[
    "Afterglow", "Paper", "Electric", "Velvet", "Silver", "Midnight", "Golden", "Ocean",
    "Neon", "Satellite", "Lunar", "Glass",
];
const TRACK_WORDS_B: &[&str] = &[
    "Avenue", "Hearts", "Waves", "Signals", "Gardens", "Skies", "Lights", "Rooms", "Echoes",
    "Rivers", "Summer", "Static",
];
const TRACKS_PER_ALBUM: usize = 9;

/// (title, description)
const PLAYLISTS: &[(&str, &str)] = &[
    ("Late Night Drive", "Synths and city lights"),
    ("Focus Flow", "Quiet music to work to"),
    ("Sunday Coffee", "Slow mornings"),
    ("Gym Mode", "No skips"),
    ("Indie Mornings", "Fresh guitars"),
    ("Rainy Day Lo-fi", "Beats for grey skies"),
    ("Road Trip 2026", "Windows down"),
    ("Electrónica Chill", "Calma y bajos"),
];

/// The album and track that play in the demo.
pub const PLAYING_ALBUM: usize = 0;
pub const PLAYING_TRACK: usize = 2;

fn rri(kind: &str, index: usize) -> ResourceId {
    let id = format!("{PREFIX}-{kind}-{index}");
    ResourceId::with_uri(Provider::Spotify, id.clone(), format!("spotify:{kind}:{id}"))
}

fn image(kind: &str, seed: usize) -> ImageSet {
    ImageSet {
        images: [64, 300, 640]
            .into_iter()
            .map(|size| Image {
                url: format!("demo:{kind}/{seed}/{size}"),
                width: Some(size),
                height: Some(size),
            })
            .collect(),
        template: None,
    }
}

pub fn user() -> User {
    User {
        rri: ResourceId::new(Provider::Spotify, USER_ID),
        display_name: "Demo".into(),
        art: image("artist", 99),
        follower_count: Some(42),
        product: Some("premium".into()),
        country: Some("ES".into()),
        explicit_filter: None,
        url: None,
    }
}

fn user_ref() -> UserRef {
    UserRef {
        rri: ResourceId::new(Provider::Spotify, USER_ID),
        display_name: "Demo".into(),
    }
}

pub fn artist_ref(index: usize) -> ArtistRef {
    ArtistRef {
        rri: rri("artist", index),
        name: ARTISTS[index].into(),
    }
}

pub fn artists() -> Vec<Artist> {
    (0..ARTISTS.len())
        .map(|i| Artist {
            rri: rri("artist", i),
            name: ARTISTS[i].into(),
            art: image("artist", i),
            genres: vec!["indie".into(), "electronic".into()],
            popularity: Some(60 + i as u32),
            follower_count: Some(120_000 + 31_337 * i as u64),
            bio: None,
            following: Some(true),
            url: None,
        })
        .collect()
}

fn track_title(album: usize, number: usize) -> String {
    if album == PLAYING_ALBUM && number == PLAYING_TRACK {
        return "Afterglow Avenue".into();
    }
    let a = TRACK_WORDS_A[(album * 5 + number * 7) % TRACK_WORDS_A.len()];
    let b = TRACK_WORDS_B[(album * 3 + number * 5 + 1) % TRACK_WORDS_B.len()];
    format!("{a} {b}")
}

pub fn track(album: usize, number: usize) -> Track {
    let (title, artist, _) = ALBUMS[album];
    let mut artists = vec![artist_ref(artist)];
    if number % 4 == 3 {
        artists.push(artist_ref((artist + 3) % ARTISTS.len()));
    }
    Track {
        rri: rri("track", album * 100 + number),
        title: track_title(album, number),
        artists,
        album: Some(AlbumRef {
            rri: rri("album", album),
            name: title.into(),
        }),
        duration_ms: if album == PLAYING_ALBUM && number == PLAYING_TRACK {
            204_000
        } else {
            150_000 + ((album * 37 + number * 53) % 90) as u32 * 1000
        },
        track_number: Some(number as u32 + 1),
        disc_number: Some(1),
        content_rating: ContentRating::None,
        isrc: None,
        art: image("cover", album),
        playable: true,
        popularity: Some(50),
        saved: Some(number.is_multiple_of(3)),
        preview_url: None,
        url: None,
    }
}

pub fn album_tracks(album: usize) -> Vec<Track> {
    (0..TRACKS_PER_ALBUM).map(|n| track(album, n)).collect()
}

pub fn album(index: usize) -> Album {
    let (title, artist, year) = ALBUMS[index];
    let tracks = album_tracks(index);
    Album {
        rri: rri("album", index),
        title: title.into(),
        artists: vec![artist_ref(artist)],
        art: image("cover", index),
        album_type: AlbumType::Album,
        release_date: Some(ReleaseDate {
            year,
            month: Some(((index % 12) + 1) as u8),
            day: Some(((index * 7) % 28 + 1) as u8),
        }),
        total_tracks: Some(tracks.len() as u32),
        label: Some("Demo Records".into()),
        copyright: Some(format!("© {year} Demo Records")),
        upc: None,
        genres: vec![],
        popularity: Some(55),
        content_rating: ContentRating::None,
        saved: Some(true),
        tracks: Some(Page::offset_paged(tracks.clone(), 0, tracks.len())),
        url: None,
    }
}

pub fn albums() -> Vec<Album> {
    (0..ALBUMS.len()).map(album).collect()
}

pub fn album_index(id: &str) -> Option<usize> {
    index_of(id, "album").filter(|i| *i < ALBUMS.len())
}

pub fn artist_index(id: &str) -> Option<usize> {
    index_of(id, "artist").filter(|i| *i < ARTISTS.len())
}

pub fn playlist_index(id: &str) -> Option<usize> {
    index_of(id, "playlist").filter(|i| *i < PLAYLISTS.len())
}

pub fn track_by_id(id: &str) -> Option<Track> {
    let n = index_of(id, "track")?;
    let (album, number) = (n / 100, n % 100);
    (album < ALBUMS.len() && number < TRACKS_PER_ALBUM).then(|| track(album, number))
}

fn index_of(id: &str, kind: &str) -> Option<usize> {
    id.strip_prefix(&format!("{PREFIX}-{kind}-"))?.parse().ok()
}

pub fn playlist_tracks(index: usize) -> Vec<Track> {
    // A mix across albums, different for each playlist.
    (0..14)
        .map(|i| {
            let album = (index * 5 + i * 7) % ALBUMS.len();
            let number = (index + i * 3) % TRACKS_PER_ALBUM;
            track(album, number)
        })
        .collect()
}

pub fn playlist(index: usize) -> Playlist {
    let (title, description) = PLAYLISTS[index];
    let tracks = playlist_tracks(index);
    Playlist {
        rri: rri("playlist", index),
        title: title.into(),
        description: Some(description.into()),
        owner: Some(user_ref()),
        art: image("playlist", index),
        total_tracks: Some(tracks.len() as u32),
        collaborative: Some(false),
        public: Some(true),
        version: Some("1".into()),
        tracks: None,
        following: Some(true),
        url: None,
    }
}

pub fn playlists() -> Vec<Playlist> {
    (0..PLAYLISTS.len()).map(playlist).collect()
}

pub fn artist_albums(artist: usize) -> Vec<Album> {
    albums()
        .into_iter()
        .filter(|a| a.artists.first().map(|r| r.rri.id.clone()) == Some(rri("artist", artist).id))
        .collect()
}

pub fn saved_tracks() -> Vec<Track> {
    (0..ALBUMS.len())
        .flat_map(|album| (0..TRACKS_PER_ALBUM).step_by(3).map(move |n| track(album, n)))
        .collect()
}

fn matches(text: &str, query: &str) -> bool {
    text.to_lowercase().contains(query)
}

/// Results for `query`; the whole catalog when nothing matches, so any
/// search shows something.
pub fn search(query: &str) -> SearchResults {
    let query = query.trim().to_lowercase();
    let all_tracks: Vec<Track> = (0..ALBUMS.len()).flat_map(album_tracks).collect();
    let artists: Vec<Artist> = artists()
        .into_iter()
        .filter(|a| matches(&a.name, &query))
        .collect();
    let artist_ids: Vec<String> = artists.iter().map(|a| a.rri.id.clone()).collect();
    let by_artist = |refs: &[ArtistRef]| refs.iter().any(|r| artist_ids.contains(&r.rri.id));
    let tracks: Vec<Track> = all_tracks
        .into_iter()
        .filter(|t| matches(&t.title, &query) || by_artist(&t.artists))
        .take(20)
        .collect();
    let albums: Vec<Album> = albums()
        .into_iter()
        .filter(|a| matches(&a.title, &query) || by_artist(&a.artists))
        .collect();
    let playlists: Vec<Playlist> = playlists()
        .into_iter()
        .filter(|p| matches(&p.title, &query))
        .collect();
    if tracks.is_empty() && albums.is_empty() && artists.is_empty() && playlists.is_empty() {
        return search("");
    }
    SearchResults {
        tracks: page(&tracks, 0, tracks.len()),
        albums: page(&albums, 0, albums.len()),
        artists: page(&artists, 0, artists.len()),
        playlists: page(&playlists, 0, playlists.len()),
    }
}

pub fn page<T: Clone>(items: &[T], offset: usize, limit: usize) -> Page<T> {
    let slice: Vec<T> = items.iter().skip(offset).take(limit).cloned().collect();
    Page::offset_paged(slice, offset, items.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_and_resolve() {
        let mut ids = HashSet::new();
        for album in albums() {
            assert!(ids.insert(album.rri.id.clone()));
            assert_eq!(album_index(&album.rri.id).map(super::album), Some(album.clone()));
            for track in album.tracks.unwrap().items {
                assert!(ids.insert(track.rri.id.clone()), "{}", track.rri.id);
                assert_eq!(track_by_id(&track.rri.id), Some(track.clone()));
                let album_id = &track.album.as_ref().unwrap().rri.id;
                assert!(album_index(album_id).is_some());
            }
        }
        for playlist in playlists() {
            assert!(ids.insert(playlist.rri.id.clone()));
        }
        for artist in artists() {
            assert!(ids.insert(artist.rri.id.clone()));
            assert!(!artist_albums(artist_index(&artist.rri.id).unwrap()).is_empty());
        }
    }

    #[test]
    fn search_matches_or_falls_back_to_everything() {
        let nova = search("nova");
        assert_eq!(nova.artists.items.len(), 1);
        assert!(!nova.tracks.items.is_empty());
        assert!(nova.albums.items.iter().all(|a| a.artists[0].name == "Nova Lumen"));
        let anything = search("zzz");
        assert_eq!(anything.artists.items.len(), ARTISTS.len());
    }
}
