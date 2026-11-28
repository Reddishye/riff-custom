//! Invented, word-synced lyrics for the demo's playing song.

use super::catalog::{self, PLAYING_ALBUM, PLAYING_TRACK};
use crate::lyrics::{
    insert_interludes, interpolate_words, Attribution, LineKind, LyricLine, Lyrics, Source,
    SyncKind,
};

/// (start s, end s, text, background vocal, sung by the second voice)
const LINES: &[(f64, f64, &str, Option<&str>, bool)] = &[
    (12.0, 16.2, "Streetlights hum a song we used to know", None, false),
    (16.4, 20.4, "Painting gold on every window", None, false),
    (20.6, 24.8, "I keep driving where the river bends", None, false),
    (25.0, 29.0, "Chasing echoes of the summer's end", None, false),
    (29.4, 33.8, "Oh, afterglow, don't let me go", Some("let me go"), false),
    (34.0, 38.2, "Hold the colors of the evening slow", None, false),
    (38.6, 42.8, "Every signal points me back to you", None, true),
    (43.0, 47.4, "Neon tides are pulling me right through", None, true),
    (60.0, 64.2, "Paper moons above the avenue", None, false),
    (64.4, 68.6, "Static fading into something new", None, false),
    (68.8, 73.0, "If the night forgets the way we glowed", None, true),
    (73.2, 77.4, "Meet me where the city lights are low", None, true),
    (77.8, 82.2, "Oh, afterglow, don't let me go", Some("don't let me go"), false),
    (82.4, 86.6, "Hold the colors of the evening slow", None, false),
    (87.0, 90.6, "Afterglow, afterglow", Some("ooh"), false),
    (90.8, 95.6, "Hold me close on Afterglow Avenue", None, false),
];

fn ms(seconds: f64) -> u32 {
    (seconds * 1000.0).round() as u32
}

/// The demo song's lyrics; `None` for any other track.
pub fn lyrics_for(track_id: &str) -> Option<Lyrics> {
    if track_id != catalog::track(PLAYING_ALBUM, PLAYING_TRACK).rri.id {
        return None;
    }
    let lines = LINES
        .iter()
        .map(|&(start, end, text, background, second_voice)| {
            let (start_ms, end_ms) = (ms(start), ms(end));
            let background = background
                .map(|bg| interpolate_words(bg, start_ms + (end_ms - start_ms) / 2, end_ms + 600))
                .into_iter()
                .collect::<Vec<_>>();
            let line_end = background.iter().map(|g| g.end_ms).fold(end_ms, u32::max);
            LyricLine {
                start_ms,
                end_ms: line_end,
                kind: LineKind::Vocal {
                    lead: interpolate_words(text, start_ms, end_ms),
                    background,
                    opposite_aligned: second_voice,
                },
            }
        })
        .collect();
    Some(Lyrics {
        sync: SyncKind::Syllable,
        lines: insert_interludes(lines),
        attribution: Attribution {
            source: Source::Demo,
            uploader: None,
            maker: None,
            songwriters: vec!["Demo Records".into()],
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_playing_song_has_lyrics() {
        let playing = catalog::track(PLAYING_ALBUM, PLAYING_TRACK);
        let lyrics = lyrics_for(&playing.rri.id).unwrap();
        assert_eq!(lyrics.attribution.source, Source::Demo);
        // Intro and the instrumental break become interludes.
        let interludes = lyrics
            .lines
            .iter()
            .filter(|l| l.kind == LineKind::Interlude)
            .count();
        assert_eq!(interludes, 2);
        assert!(lyrics_for(&catalog::track(1, 0).rri.id).is_none());
    }
}
