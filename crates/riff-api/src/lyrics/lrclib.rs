//! LRCLIB (`https://lrclib.net`), an open lyrics database used when Spicy
//! Lyrics is not configured or has nothing for the track.
//!
//! `GET /api/get?track_name&artist_name&album_name&duration` returns
//! `syncedLyrics` in LRC format, or only `plainLyrics`.

use serde::Deserialize;

use super::{
    insert_interludes, interpolate_words, Attribution, LineKind, LyricLine, Lyrics, Source,
    Syllable, SyncKind, VocalGroup,
};

pub(crate) const GET_URL: &str = "https://lrclib.net/api/get";

#[derive(Deserialize)]
pub(crate) struct Record {
    #[serde(default)]
    instrumental: bool,
    #[serde(rename = "plainLyrics")]
    plain_lyrics: Option<String>,
    #[serde(rename = "syncedLyrics")]
    synced_lyrics: Option<String>,
}

fn attribution() -> Attribution {
    Attribution {
        source: Source::LrcLib,
        uploader: None,
        maker: None,
        songwriters: vec![],
    }
}

/// `None` when the record has no lyrics at all (e.g. an instrumental).
pub(crate) fn into_lyrics(record: Record, duration_ms: u32) -> Option<Lyrics> {
    if record.instrumental {
        return None;
    }
    if let Some(synced) = record.synced_lyrics.filter(|s| !s.trim().is_empty()) {
        let lines = parse_lrc(&synced, duration_ms);
        if !lines.is_empty() {
            return Some(Lyrics {
                sync: SyncKind::Line,
                lines: insert_interludes(lines),
                attribution: attribution(),
            });
        }
    }
    let plain = record.plain_lyrics.filter(|s| !s.trim().is_empty())?;
    Some(Lyrics {
        sync: SyncKind::Static,
        lines: plain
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
        attribution: attribution(),
    })
}

/// Parses `mm:ss.xx` / `mm:ss.xxx` / `mm:ss` into milliseconds.
fn parse_timestamp(tag: &str) -> Option<u32> {
    let (minutes, rest) = tag.split_once(':')?;
    let minutes: u32 = minutes.trim().parse().ok()?;
    let (seconds, fraction) = match rest.split_once('.') {
        Some((s, f)) => (s, f),
        None => (rest, ""),
    };
    let seconds: u32 = seconds.trim().parse().ok()?;
    if seconds >= 60 {
        return None;
    }
    let fraction_ms = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<u32>().ok()? * 100,
        2 => fraction.parse::<u32>().ok()? * 10,
        _ => fraction[..3].parse::<u32>().ok()?,
    };
    Some(minutes * 60_000 + seconds * 1000 + fraction_ms)
}

/// Splits leading `[mm:ss.xx]` tags off an LRC line. Metadata tags such as
/// `[ar:Artist]` yield no timestamps.
fn split_tags(line: &str) -> (Vec<u32>, &str) {
    let mut times = vec![];
    let mut rest = line.trim_start();
    while let Some(after) = rest.strip_prefix('[') {
        let Some(close) = after.find(']') else { break };
        match parse_timestamp(&after[..close]) {
            Some(ms) => times.push(ms),
            None => return (vec![], ""),
        }
        rest = &after[close + 1..];
    }
    (times, rest)
}

/// Parses enhanced-LRC word tags (`<mm:ss.xx>word <mm:ss.xx>word`) into a
/// timed group. `None` if the text has no word tags.
fn parse_word_tags(text: &str, line_start: u32, line_end: u32) -> Option<VocalGroup> {
    if !text.contains('<') {
        return None;
    }
    let mut marks: Vec<(u32, String)> = vec![];
    let mut rest = text;
    let mut current_time = line_start;
    let mut current_text = String::new();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('<') {
            if let Some(close) = after.find('>') {
                if let Some(ms) = parse_timestamp(&after[..close]) {
                    if !current_text.trim().is_empty() {
                        marks.push((current_time, std::mem::take(&mut current_text)));
                    }
                    current_text.clear();
                    current_time = ms;
                    rest = &after[close + 1..];
                    continue;
                }
            }
        }
        let ch = rest.chars().next()?;
        current_text.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    if !current_text.trim().is_empty() {
        marks.push((current_time, current_text));
    }
    if marks.is_empty() {
        return None;
    }
    let mut syllables = Vec::with_capacity(marks.len());
    for (i, (start, raw)) in marks.iter().enumerate() {
        let end = marks.get(i + 1).map_or(line_end, |(next, _)| *next).max(*start);
        syllables.push(Syllable {
            text: raw.trim().to_owned(),
            start_ms: *start,
            end_ms: end,
            // A word tag mid-word has no whitespace before the next tag.
            part_of_word: !raw.ends_with(char::is_whitespace) && i + 1 < marks.len(),
        });
    }
    Some(VocalGroup {
        start_ms: syllables[0].start_ms,
        end_ms: line_end,
        syllables,
    })
}

/// Lines end where the next one starts; the last one at the track's end, or
/// five seconds later when the duration is unknown.
pub(crate) fn parse_lrc(lrc: &str, duration_ms: u32) -> Vec<LyricLine> {
    let mut timed: Vec<(u32, &str)> = vec![];
    for raw in lrc.lines() {
        let (times, text) = split_tags(raw);
        for time in times {
            timed.push((time, text.trim()));
        }
    }
    timed.sort_by_key(|(time, _)| *time);

    let mut lines = vec![];
    for (i, (start_ms, text)) in timed.iter().enumerate() {
        if text.is_empty() {
            // An empty timed line marks the end of the previous one.
            continue;
        }
        let end_ms = timed
            .get(i + 1)
            .map(|(next, _)| *next)
            .unwrap_or(if duration_ms > *start_ms {
                duration_ms
            } else {
                start_ms + 5000
            })
            .max(*start_ms);
        let lead = parse_word_tags(text, *start_ms, end_ms)
            .unwrap_or_else(|| interpolate_words(text, *start_ms, end_ms));
        lines.push(LyricLine {
            start_ms: *start_ms,
            end_ms,
            kind: LineKind::Vocal {
                lead,
                background: vec![],
                opposite_aligned: false,
            },
        });
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(lines: &[LyricLine]) -> Vec<(u32, u32, String)> {
        lines
            .iter()
            .map(|l| match &l.kind {
                LineKind::Vocal { lead, .. } => (l.start_ms, l.end_ms, lead.text()),
                LineKind::Interlude => (l.start_ms, l.end_ms, "…".into()),
            })
            .collect()
    }

    #[test]
    fn timestamps_accept_common_precisions() {
        assert_eq!(parse_timestamp("00:17.12"), Some(17_120));
        assert_eq!(parse_timestamp("01:02.5"), Some(62_500));
        assert_eq!(parse_timestamp("1:02.345"), Some(62_345));
        assert_eq!(parse_timestamp("03:00"), Some(180_000));
        assert_eq!(parse_timestamp("00:61.00"), None);
        assert_eq!(parse_timestamp("ar:Someone"), None);
    }

    #[test]
    fn lrc_lines_end_at_next_line_and_skip_metadata() {
        let lrc = "[ar:Someone]\n[00:17.12] I feel your breath\n[00:20.41] A soft caress\n[00:25.00]\n[00:30.00] Last";
        assert_eq!(
            texts(&parse_lrc(lrc, 40_000)),
            vec![
                (17_120, 20_410, "I feel your breath".into()),
                (20_410, 25_000, "A soft caress".into()),
                (30_000, 40_000, "Last".into()),
            ]
        );
    }

    #[test]
    fn repeated_timestamps_expand_and_sort() {
        let lrc = "[00:10.00][00:30.00]Chorus\n[00:20.00]Verse";
        let got: Vec<(u32, String)> = texts(&parse_lrc(lrc, 0))
            .into_iter()
            .map(|(s, _, t)| (s, t))
            .collect();
        assert_eq!(
            got,
            vec![(10_000, "Chorus".into()), (20_000, "Verse".into()), (30_000, "Chorus".into())]
        );
        // Unknown duration: the last line gets five seconds.
        assert_eq!(parse_lrc(lrc, 0).last().unwrap().end_ms, 35_000);
    }

    #[test]
    fn enhanced_word_tags_become_syllables() {
        let lines = parse_lrc("[00:01.00]<00:01.00>Hel<00:01.50>lo <00:02.00>world", 3000);
        let LineKind::Vocal { lead, .. } = &lines[0].kind else {
            panic!()
        };
        let got: Vec<(&str, u32, u32, bool)> = lead
            .syllables
            .iter()
            .map(|s| (s.text.as_str(), s.start_ms, s.end_ms, s.part_of_word))
            .collect();
        assert_eq!(
            got,
            vec![
                ("Hel", 1000, 1500, true),
                ("lo", 1500, 2000, false),
                ("world", 2000, 3000, false),
            ]
        );
        assert_eq!(lead.text(), "Hello world");
    }

    #[test]
    fn plain_lyrics_are_static_and_instrumentals_are_none() {
        let record = Record {
            instrumental: false,
            plain_lyrics: Some("one\n\ntwo".into()),
            synced_lyrics: None,
        };
        let lyrics = into_lyrics(record, 0).unwrap();
        assert_eq!(lyrics.sync, SyncKind::Static);
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.attribution.source, Source::LrcLib);

        let instrumental = Record {
            instrumental: true,
            plain_lyrics: None,
            synced_lyrics: None,
        };
        assert!(into_lyrics(instrumental, 0).is_none());
    }
}
