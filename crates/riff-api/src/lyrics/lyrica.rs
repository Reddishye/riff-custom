//! Lyrica (`https://github.com/Wilooper/Lyrica`), a lyrics aggregator that
//! searches LRCLIB, Lrcmux, YouTube Music, NetEase, Musixmatch and others.
//!
//! `GET {base}/lyrics/?artist&song&timestamps=true&word=true` answers
//! `{ status, data: { source, lyrics, duration?, timed_lyrics?: [{ text,
//! start_time, end_time, words?: [{ word, start, end }] }] } }`, times in ms.

use serde::Deserialize;

use super::{
    insert_interludes, interpolate_words, lrclib, Attribution, LineKind, LyricLine, Lyrics, Source,
    Syllable, SyncKind, VocalGroup,
};

/// The project's own instance (the repository's homepage). Best effort: it
/// runs on a free tier and limits each IP to 60 requests a minute.
pub const PUBLIC_URL: &str = "https://test-0k.onrender.com";
/// A match whose length differs more than this is another version.
const MAX_DURATION_DRIFT_MS: u32 = 15_000;

#[derive(Deserialize)]
pub(crate) struct Response {
    status: String,
    data: Option<Data>,
}

#[derive(Deserialize)]
struct Data {
    #[serde(default)]
    source: String,
    lyrics: Option<String>,
    /// Seconds.
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    timed_lyrics: Option<Vec<TimedLine>>,
}

#[derive(Deserialize)]
struct TimedLine {
    text: String,
    start_time: u32,
    end_time: Option<u32>,
    words: Option<Vec<TimedWord>>,
}

#[derive(Deserialize)]
struct TimedWord {
    word: String,
    start: u32,
    end: u32,
}

fn attribution(upstream: String) -> Attribution {
    Attribution {
        source: Source::Lyrica(upstream),
        uploader: None,
        maker: None,
        songwriters: vec![],
    }
}

fn words_group(words: Vec<TimedWord>, line_start: u32, line_end: u32) -> Option<VocalGroup> {
    let syllables: Vec<Syllable> = words
        .into_iter()
        .filter(|w| !w.word.trim().is_empty())
        .map(|w| Syllable {
            text: w.word.trim().to_owned(),
            start_ms: w.start,
            end_ms: w.end.max(w.start),
            part_of_word: false,
        })
        .collect();
    if syllables.is_empty() {
        return None;
    }
    Some(VocalGroup {
        start_ms: line_start.min(syllables[0].start_ms),
        end_ms: line_end,
        syllables,
    })
}

/// `None` when the answer has no usable lyrics or matched another version.
pub(crate) fn into_lyrics(response: Response, duration_ms: u32) -> Option<Lyrics> {
    if response.status != "success" {
        return None;
    }
    let data = response.data?;
    if data.instrumental {
        return None;
    }
    if let Some(found) = data.duration.filter(|d| *d > 0.0) {
        let found_ms = (found * 1000.0) as u32;
        if duration_ms > 0 && found_ms.abs_diff(duration_ms) > MAX_DURATION_DRIFT_MS {
            return None;
        }
    }
    let upstream = data.source;

    if let Some(timed) = data.timed_lyrics.filter(|t| !t.is_empty()) {
        let count = timed.len();
        let starts: Vec<u32> = timed.iter().map(|l| l.start_time).collect();
        let mut lines = vec![];
        for (i, line) in timed.into_iter().enumerate() {
            if line.text.trim().is_empty() {
                continue;
            }
            let next_start = starts.get(i + 1).copied();
            let end_ms = line
                .end_time
                .or(next_start)
                .unwrap_or(if i + 1 == count && duration_ms > line.start_time {
                    duration_ms
                } else {
                    line.start_time + 5000
                })
                .max(line.start_time);
            let lead = line
                .words
                .and_then(|w| words_group(w, line.start_time, end_ms))
                .unwrap_or_else(|| interpolate_words(&line.text, line.start_time, end_ms));
            lines.push(LyricLine {
                start_ms: line.start_time,
                end_ms,
                kind: LineKind::Vocal {
                    lead,
                    background: vec![],
                    opposite_aligned: false,
                },
            });
        }
        lines.sort_by_key(|l| l.start_ms);
        if !lines.is_empty() {
            return Some(Lyrics {
                sync: SyncKind::Line,
                lines: insert_interludes(lines),
                attribution: attribution(upstream),
            });
        }
    }

    // No timings: the text may still be LRC, or plain lyrics.
    let text = data.lyrics.filter(|t| !t.trim().is_empty())?;
    let lines = lrclib::parse_lrc(&text, duration_ms);
    if !lines.is_empty() {
        return Some(Lyrics {
            sync: SyncKind::Line,
            lines: insert_interludes(lines),
            attribution: attribution(upstream),
        });
    }
    Some(Lyrics {
        sync: SyncKind::Static,
        lines: text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| LyricLine {
                start_ms: 0,
                end_ms: 0,
                kind: LineKind::Vocal {
                    lead: interpolate_words(l, 0, 0),
                    background: vec![],
                    opposite_aligned: false,
                },
            })
            .collect(),
        attribution: attribution(upstream),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str, duration_ms: u32) -> Option<Lyrics> {
        into_lyrics(serde_json::from_str(json).unwrap(), duration_ms)
    }

    #[test]
    fn timed_lines_with_words_become_syllables() {
        let lyrics = parse(
            r#"{"status": "success", "data": {"source": "lrclib", "duration": 271.0,
              "lyrics": "[00:36.18] Look at the stars",
              "timed_lyrics": [
                {"id": "lrc_0", "text": "Look at the stars", "start_time": 36189, "end_time": 37719,
                 "words": [{"word": "Look", "start": 36189, "end": 36520},
                           {"word": "at", "start": 36520, "end": 36800},
                           {"word": "the stars", "start": 36800, "end": 37719}]},
                {"id": "lrc_1", "text": "Look how they shine", "start_time": 38000}
              ]}}"#,
            271_000,
        )
        .unwrap();
        assert_eq!(lyrics.sync, SyncKind::Line);
        assert_eq!(lyrics.attribution.source, Source::Lyrica("lrclib".into()));
        // Intro interlude + two lines.
        assert_eq!(lyrics.lines.len(), 3);
        let LineKind::Vocal { lead, .. } = &lyrics.lines[1].kind else {
            panic!()
        };
        assert_eq!(lead.syllables[0].text, "Look");
        assert_eq!((lead.syllables[0].start_ms, lead.syllables[0].end_ms), (36189, 36520));
        assert_eq!(lead.text(), "Look at the stars");
        // The last line has no end: it lasts until the track ends.
        assert_eq!(lyrics.lines[2].end_ms, 271_000);
    }

    #[test]
    fn falls_back_to_lrc_text_and_plain_text() {
        let lrc = parse(
            r#"{"status": "success", "data": {"source": "netease",
              "lyrics": "[00:01.00] one\n[00:02.00] two"}}"#,
            10_000,
        )
        .unwrap();
        assert_eq!(lrc.sync, SyncKind::Line);
        assert_eq!(lrc.lines.len(), 2);

        let plain = parse(
            r#"{"status": "success", "data": {"source": "genius", "lyrics": "one\n\ntwo"}}"#,
            10_000,
        )
        .unwrap();
        assert_eq!(plain.sync, SyncKind::Static);
        assert_eq!(plain.lines.len(), 2);
    }

    #[test]
    fn rejects_errors_instrumentals_and_other_versions() {
        assert!(parse(r#"{"status": "error", "error": {"message": "nope"}}"#, 0).is_none());
        assert!(parse(
            r#"{"status": "success", "data": {"source": "x", "instrumental": true, "lyrics": "a"}}"#,
            0
        )
        .is_none());
        // A 3:10 match for a 4:00 track is a different recording.
        assert!(parse(
            r#"{"status": "success", "data": {"source": "x", "duration": 190.0, "lyrics": "a"}}"#,
            240_000
        )
        .is_none());
    }
}
