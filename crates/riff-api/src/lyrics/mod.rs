//! Time-synced lyrics.
//!
//! Sources, in order: the Spicy Lyrics developer API when a key is configured
//! (syllable-level syncs, falling back to Apple Music and Spotify on its side),
//! then a Lyrica instance (an aggregator of several catalogues), then LRCLIB.
//!
//! Every source is normalised into [`Lyrics`]: times are milliseconds from the
//! start of the track, and line-synced lyrics are split into words with
//! interpolated timings so a single renderer handles every kind.

mod lrclib;
mod lyrica;
mod service;
mod spicy;
mod timeline;

pub use lyrica::PUBLIC_URL as LYRICA_PUBLIC_URL;
pub use service::{LyricsError, LyricsQuery, LyricsService};
pub use timeline::{active_line, group_progress, syllable_progress};

/// How precise the timings of a sync are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncKind {
    /// Each syllable has its own timing.
    Syllable,
    /// Each line has a timing; word timings are interpolated.
    Line,
    /// No timings at all.
    Static,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Syllable {
    pub text: String,
    pub start_ms: u32,
    pub end_ms: u32,
    /// The next syllable continues the same word: no space between them.
    pub part_of_word: bool,
}

/// A timed run of syllables: the lead vocal of a line, or one background
/// phrase sung over it.
#[derive(Clone, Debug, PartialEq)]
pub struct VocalGroup {
    pub syllables: Vec<Syllable>,
    pub start_ms: u32,
    pub end_ms: u32,
}

impl VocalGroup {
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (i, s) in self.syllables.iter().enumerate() {
            out.push_str(&s.text);
            let last = i + 1 == self.syllables.len();
            if !last && !s.part_of_word {
                out.push(' ');
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LineKind {
    Vocal {
        lead: VocalGroup,
        background: Vec<VocalGroup>,
        /// Sung by a secondary singer: rendered on the opposite side.
        opposite_aligned: bool,
    },
    /// An instrumental gap long enough to show a breathing indicator.
    Interlude,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LyricLine {
    pub start_ms: u32,
    pub end_ms: u32,
    pub kind: LineKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    SpicyLyrics,
    AppleMusic,
    Spotify,
    LrcLib,
    /// Lyrica, with the catalogue it found the lyrics in.
    Lyrica(String),
    /// Invented lyrics of the demo catalog (debug builds).
    Demo,
    Unknown,
}

impl Source {
    /// The provider name that must be displayed with the lyrics.
    pub fn display_name(&self) -> String {
        match self {
            Source::SpicyLyrics => "Spicy Lyrics".into(),
            Source::AppleMusic => "Apple Music".into(),
            Source::Spotify => "Spotify".into(),
            Source::LrcLib => "LRCLIB".into(),
            Source::Lyrica(upstream) if !upstream.is_empty() => format!("Lyrica ({upstream})"),
            Source::Lyrica(_) => "Lyrica".into(),
            Source::Demo => "Demo lyrics".into(),
            Source::Unknown => "Unknown source".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contributor {
    pub name: String,
    pub url: String,
}

/// What has to be shown alongside the lyrics.
///
/// Spicy Lyrics' terms require the provider always, and the uploader and
/// maker (linked) when the sync is a community one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribution {
    pub source: Source,
    pub uploader: Option<Contributor>,
    pub maker: Option<Contributor>,
    pub songwriters: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lyrics {
    pub sync: SyncKind,
    pub lines: Vec<LyricLine>,
    pub attribution: Attribution,
}

/// Seconds (as sent by the APIs) to whole milliseconds.
pub(crate) fn secs_to_ms(secs: f64) -> u32 {
    if !secs.is_finite() || secs <= 0.0 {
        return 0;
    }
    (secs * 1000.0).round().min(u32::MAX as f64) as u32
}

/// Splits a line-synced line into words whose timings are spread over the
/// line in proportion to their length, so it can be filled word by word.
pub(crate) fn interpolate_words(text: &str, start_ms: u32, end_ms: u32) -> VocalGroup {
    let words: Vec<&str> = text.split_whitespace().collect();
    let total_chars: usize = words.iter().map(|w| w.chars().count()).sum();
    let span = end_ms.saturating_sub(start_ms) as u64;
    let mut syllables = Vec::with_capacity(words.len());
    let mut consumed = 0usize;
    for word in words {
        let len = word.chars().count();
        let s = start_ms as u64 + span * consumed as u64 / total_chars.max(1) as u64;
        consumed += len;
        let e = start_ms as u64 + span * consumed as u64 / total_chars.max(1) as u64;
        syllables.push(Syllable {
            text: word.to_owned(),
            start_ms: s as u32,
            end_ms: e as u32,
            part_of_word: false,
        });
    }
    VocalGroup {
        syllables,
        start_ms,
        end_ms,
    }
}

/// Gaps without vocals at least this long get an interlude line.
pub const INTERLUDE_MIN_GAP_MS: u32 = 4000;

/// Inserts [`LineKind::Interlude`] lines into instrumental gaps, including
/// the intro before the first line. Static lyrics are left untouched.
pub(crate) fn insert_interludes(lines: Vec<LyricLine>) -> Vec<LyricLine> {
    let mut out = Vec::with_capacity(lines.len() + 4);
    let mut previous_end = 0u32;
    for line in lines {
        if line.start_ms.saturating_sub(previous_end) >= INTERLUDE_MIN_GAP_MS {
            out.push(LyricLine {
                start_ms: previous_end,
                end_ms: line.start_ms,
                kind: LineKind::Interlude,
            });
        }
        previous_end = previous_end.max(line.end_ms);
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocal(start_ms: u32, end_ms: u32) -> LyricLine {
        LyricLine {
            start_ms,
            end_ms,
            kind: LineKind::Vocal {
                lead: interpolate_words("la la", start_ms, end_ms),
                background: vec![],
                opposite_aligned: false,
            },
        }
    }

    #[test]
    fn seconds_round_to_milliseconds() {
        assert_eq!(secs_to_ms(7.357), 7357);
        assert_eq!(secs_to_ms(0.0004), 0);
        assert_eq!(secs_to_ms(-1.0), 0);
        assert_eq!(secs_to_ms(f64::NAN), 0);
    }

    #[test]
    fn interpolated_words_split_time_by_length() {
        let group = interpolate_words("ab abcdef  g", 1000, 1900);
        let spans: Vec<(u32, u32)> = group
            .syllables
            .iter()
            .map(|s| (s.start_ms, s.end_ms))
            .collect();
        // 2 + 6 + 1 = 9 chars over 900 ms
        assert_eq!(spans, vec![(1000, 1200), (1200, 1800), (1800, 1900)]);
        assert_eq!(group.text(), "ab abcdef g");
    }

    #[test]
    fn group_text_joins_syllables_of_one_word() {
        let group = VocalGroup {
            start_ms: 0,
            end_ms: 3,
            syllables: vec![
                Syllable {
                    text: "Hel".into(),
                    start_ms: 0,
                    end_ms: 1,
                    part_of_word: true,
                },
                Syllable {
                    text: "lo".into(),
                    start_ms: 1,
                    end_ms: 2,
                    part_of_word: false,
                },
                Syllable {
                    text: "world".into(),
                    start_ms: 2,
                    end_ms: 3,
                    part_of_word: false,
                },
            ],
        };
        assert_eq!(group.text(), "Hello world");
    }

    #[test]
    fn interludes_fill_long_gaps_only() {
        let lines = insert_interludes(vec![vocal(5000, 8000), vocal(9000, 10000), vocal(20000, 21000)]);
        let kinds: Vec<(u32, u32, bool)> = lines
            .iter()
            .map(|l| (l.start_ms, l.end_ms, l.kind == LineKind::Interlude))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (0, 5000, true),
                (5000, 8000, false),
                (9000, 10000, false),
                (10000, 20000, true),
                (20000, 21000, false),
            ]
        );
    }

    #[test]
    fn short_intro_gets_no_interlude() {
        let lines = insert_interludes(vec![vocal(3999, 5000)]);
        assert_eq!(lines.len(), 1);
    }
}
