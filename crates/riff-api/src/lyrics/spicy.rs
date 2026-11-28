//! Spicy Lyrics developer API (`https://developers.spicylyrics.org`).
//!
//! `GET /v1/lyrics/{spotify_track_id}` with `Authorization: Bearer <key>`.
//! Responses are wrapped in `{ Body, Status, Type }`; times are in seconds.

use serde::Deserialize;

use super::{
    insert_interludes, interpolate_words, secs_to_ms, Attribution, Contributor, LineKind,
    LyricLine, Lyrics, Source, Syllable, SyncKind, VocalGroup,
};

pub(crate) const BASE_URL: &str = "https://api.spicylyrics.org/v1/lyrics/";

#[derive(Deserialize)]
pub(crate) struct Envelope<T> {
    #[serde(rename = "Body")]
    pub body: T,
}

#[derive(Deserialize)]
pub(crate) struct ErrorBody {
    pub error: String,
    pub message: String,
}

#[derive(Deserialize)]
#[serde(tag = "Type")]
enum Body {
    Syllable {
        #[serde(flatten)]
        meta: Meta,
        #[serde(rename = "Content")]
        content: Vec<SyllableLine>,
    },
    Line {
        #[serde(flatten)]
        meta: Meta,
        #[serde(rename = "Content")]
        content: Vec<LineLine>,
    },
    Static {
        #[serde(flatten)]
        meta: Meta,
        #[serde(rename = "Lines")]
        lines: Vec<StaticLine>,
    },
}

#[derive(Deserialize)]
struct Meta {
    source: String,
    #[serde(rename = "SongWriters", default)]
    song_writers: Vec<String>,
    #[serde(rename = "UploadAttribution")]
    upload_attribution: Option<UploadAttribution>,
}

#[derive(Deserialize)]
struct UploadAttribution {
    #[serde(rename = "Uploader")]
    uploader: ApiContributor,
    #[serde(rename = "Maker")]
    maker: Option<ApiContributor>,
}

#[derive(Deserialize)]
struct ApiContributor {
    username: String,
    url: String,
}

#[derive(Deserialize)]
struct SyllableLine {
    #[serde(rename = "OppositeAligned", default)]
    opposite_aligned: bool,
    #[serde(rename = "Lead")]
    lead: ApiVocalGroup,
    #[serde(rename = "Background", default)]
    background: Vec<ApiVocalGroup>,
}

#[derive(Deserialize)]
struct ApiVocalGroup {
    #[serde(rename = "Syllables")]
    syllables: Vec<ApiSyllable>,
    #[serde(rename = "StartTime")]
    start_time: Option<f64>,
    #[serde(rename = "EndTime")]
    end_time: Option<f64>,
}

#[derive(Deserialize)]
struct ApiSyllable {
    #[serde(rename = "Text")]
    text: String,
    #[serde(rename = "StartTime", default)]
    start_time: f64,
    #[serde(rename = "EndTime", default)]
    end_time: f64,
    #[serde(rename = "IsPartOfWord", default)]
    is_part_of_word: bool,
}

#[derive(Deserialize)]
struct LineLine {
    #[serde(rename = "OppositeAligned", default)]
    opposite_aligned: bool,
    #[serde(rename = "Text")]
    text: String,
    #[serde(rename = "StartTime", default)]
    start_time: f64,
    #[serde(rename = "EndTime", default)]
    end_time: f64,
}

#[derive(Deserialize)]
struct StaticLine {
    #[serde(rename = "Text")]
    text: String,
}

impl ApiVocalGroup {
    fn into_group(self) -> VocalGroup {
        let syllables: Vec<Syllable> = self
            .syllables
            .into_iter()
            .map(|s| Syllable {
                text: s.text,
                start_ms: secs_to_ms(s.start_time),
                end_ms: secs_to_ms(s.end_time),
                part_of_word: s.is_part_of_word,
            })
            .collect();
        // The group's own bounds are optional; the syllables always have them.
        let start_ms = self
            .start_time
            .map(secs_to_ms)
            .or_else(|| syllables.first().map(|s| s.start_ms))
            .unwrap_or(0);
        let end_ms = self
            .end_time
            .map(secs_to_ms)
            .or_else(|| syllables.last().map(|s| s.end_ms))
            .unwrap_or(start_ms);
        VocalGroup {
            syllables,
            start_ms,
            end_ms,
        }
    }
}

fn attribution(meta: Meta) -> Attribution {
    let source = match meta.source.as_str() {
        "spicy_lyrics" => Source::SpicyLyrics,
        "apple_music" => Source::AppleMusic,
        "spotify" => Source::Spotify,
        _ => Source::Unknown,
    };
    // Contributors are only credited on community syncs; never show an
    // uploader for another source even if one were sent.
    let (uploader, maker) = match (source == Source::SpicyLyrics, meta.upload_attribution) {
        (true, Some(upload)) => (
            Some(Contributor {
                name: upload.uploader.username,
                url: upload.uploader.url,
            }),
            upload.maker.map(|m| Contributor {
                name: m.username,
                url: m.url,
            }),
        ),
        _ => (None, None),
    };
    Attribution {
        source,
        uploader,
        maker,
        songwriters: meta.song_writers,
    }
}

fn sorted(mut lines: Vec<LyricLine>) -> Vec<LyricLine> {
    lines.sort_by_key(|line| line.start_ms);
    lines
}

pub(crate) fn parse(bytes: &[u8]) -> Result<Lyrics, serde_json::Error> {
    let envelope: Envelope<Body> = serde_json::from_slice(bytes)?;
    Ok(match envelope.body {
        Body::Syllable { meta, content } => {
            let lines = content
                .into_iter()
                .filter(|line| !line.lead.syllables.is_empty())
                .map(|line| {
                    let lead = line.lead.into_group();
                    let background: Vec<VocalGroup> = line
                        .background
                        .into_iter()
                        .filter(|g| !g.syllables.is_empty())
                        .map(ApiVocalGroup::into_group)
                        .collect();
                    let end_ms = background
                        .iter()
                        .map(|g| g.end_ms)
                        .fold(lead.end_ms, u32::max);
                    LyricLine {
                        start_ms: lead.start_ms,
                        end_ms,
                        kind: LineKind::Vocal {
                            lead,
                            background,
                            opposite_aligned: line.opposite_aligned,
                        },
                    }
                })
                .collect();
            Lyrics {
                sync: SyncKind::Syllable,
                lines: insert_interludes(sorted(lines)),
                attribution: attribution(meta),
            }
        }
        Body::Line { meta, content } => {
            let lines = content
                .into_iter()
                .filter(|line| !line.text.trim().is_empty())
                .map(|line| {
                    let start_ms = secs_to_ms(line.start_time);
                    let end_ms = secs_to_ms(line.end_time).max(start_ms);
                    LyricLine {
                        start_ms,
                        end_ms,
                        kind: LineKind::Vocal {
                            lead: interpolate_words(&line.text, start_ms, end_ms),
                            background: vec![],
                            opposite_aligned: line.opposite_aligned,
                        },
                    }
                })
                .collect();
            Lyrics {
                sync: SyncKind::Line,
                lines: insert_interludes(sorted(lines)),
                attribution: attribution(meta),
            }
        }
        Body::Static { meta, lines } => Lyrics {
            sync: SyncKind::Static,
            lines: lines
                .into_iter()
                .map(|line| LyricLine {
                    start_ms: 0,
                    end_ms: 0,
                    kind: LineKind::Vocal {
                        lead: interpolate_words(&line.text, 0, 0),
                        background: vec![],
                        opposite_aligned: false,
                    },
                })
                .collect(),
            attribution: attribution(meta),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMUNITY_SYLLABLE: &str = r#"{
      "Body": {
        "Type": "Syllable",
        "SongWriters": ["A Writer"],
        "StartTime": 7.357,
        "EndTime": 12.0,
        "id": "1QV6tiMFM6fSOKOGLMHYYg",
        "ids": {"spotify": "1QV6tiMFM6fSOKOGLMHYYg"},
        "Content": [
          {
            "Type": "Vocal",
            "OppositeAligned": false,
            "Lead": {
              "StartTime": 7.357, "EndTime": 8.5,
              "Syllables": [
                {"Text": "Hel", "StartTime": 7.357, "EndTime": 7.6, "IsPartOfWord": true},
                {"Text": "lo", "StartTime": 7.6, "EndTime": 8.0, "IsPartOfWord": false},
                {"Text": "there", "StartTime": 8.0, "EndTime": 8.5}
              ]
            },
            "Background": [
              {"StartTime": 8.2, "EndTime": 9.1,
               "Syllables": [{"Text": "(ooh)", "StartTime": 8.2, "EndTime": 9.1}]}
            ]
          },
          {
            "Type": "Vocal",
            "OppositeAligned": true,
            "Lead": {
              "Syllables": [
                {"Text": "Duet", "StartTime": 9.5, "EndTime": 10.0}
              ]
            }
          }
        ],
        "UploadAttribution": {
          "Uploader": {"id": "1", "username": "up", "url": "https://spicylyrics.org/uid/1"},
          "Maker": {"id": "2", "username": "mk", "url": "https://spicylyrics.org/uid/2"}
        },
        "source": "spicy_lyrics"
      },
      "Status": 200,
      "Type": "object"
    }"#;

    #[test]
    fn parses_community_syllable_sync() {
        let lyrics = parse(COMMUNITY_SYLLABLE.as_bytes()).unwrap();
        assert_eq!(lyrics.sync, SyncKind::Syllable);
        assert_eq!(lyrics.attribution.source, Source::SpicyLyrics);
        assert_eq!(
            lyrics.attribution.uploader,
            Some(Contributor {
                name: "up".into(),
                url: "https://spicylyrics.org/uid/1".into()
            })
        );
        assert_eq!(lyrics.attribution.maker.as_ref().unwrap().name, "mk");
        assert_eq!(lyrics.attribution.songwriters, vec!["A Writer"]);

        // Intro interlude, then the two vocal lines.
        assert_eq!(lyrics.lines.len(), 3);
        assert_eq!(lyrics.lines[0].kind, LineKind::Interlude);
        assert_eq!((lyrics.lines[0].start_ms, lyrics.lines[0].end_ms), (0, 7357));

        let first = &lyrics.lines[1];
        // The line lasts until its background vocal ends.
        assert_eq!((first.start_ms, first.end_ms), (7357, 9100));
        let LineKind::Vocal {
            lead,
            background,
            opposite_aligned,
        } = &first.kind
        else {
            panic!("expected a vocal line");
        };
        assert!(!opposite_aligned);
        assert_eq!(lead.text(), "Hello there");
        assert_eq!(lead.syllables[0].start_ms, 7357);
        assert_eq!(background.len(), 1);
        assert_eq!(background[0].text(), "(ooh)");

        let LineKind::Vocal {
            lead,
            opposite_aligned,
            ..
        } = &lyrics.lines[2].kind
        else {
            panic!("expected a vocal line");
        };
        assert!(opposite_aligned);
        // Group bounds fall back to the syllables when absent.
        assert_eq!((lead.start_ms, lead.end_ms), (9500, 10000));
    }

    #[test]
    fn commercial_source_never_credits_contributors() {
        let json = r#"{"Body": {"Type": "Line", "source": "spotify", "id": "x",
          "ids": {"spotify": "x"},
          "UploadAttribution": {"Uploader": {"id": "1", "username": "u", "url": "https://e/1"}},
          "Content": [
            {"Type": "Vocal", "Text": "first line", "StartTime": 1.0, "EndTime": 2.0},
            {"Type": "Vocal", "Text": "  ", "StartTime": 2.0, "EndTime": 3.0}
          ]}, "Status": 200, "Type": "object"}"#;
        let lyrics = parse(json.as_bytes()).unwrap();
        assert_eq!(lyrics.sync, SyncKind::Line);
        assert_eq!(lyrics.attribution.source, Source::Spotify);
        assert_eq!(lyrics.attribution.uploader, None);
        assert_eq!(lyrics.attribution.maker, None);
        // Blank lines are dropped; the 1 s intro is too short for an interlude.
        assert_eq!(lyrics.lines.len(), 1);
    }

    #[test]
    fn unknown_source_is_reported_as_unknown() {
        let json = r#"{"Body": {"Type": "Static", "source": "something_new", "id": "x",
          "ids": {"spotify": "x"}, "Lines": [{"Text": "a b"}]}, "Status": 200, "Type": "object"}"#;
        let lyrics = parse(json.as_bytes()).unwrap();
        assert_eq!(lyrics.sync, SyncKind::Static);
        assert_eq!(lyrics.attribution.source, Source::Unknown);
        assert_eq!(lyrics.lines.len(), 1);
    }
}
