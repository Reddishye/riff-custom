use super::{LyricLine, Syllable, VocalGroup};

/// The line the view should follow at `position_ms`: the last line that has
/// started. `None` before the first line starts. `lines` must be sorted by
/// start time.
pub fn active_line(lines: &[LyricLine], position_ms: u32) -> Option<usize> {
    let started = lines.partition_point(|line| line.start_ms <= position_ms);
    started.checked_sub(1)
}

fn progress(start_ms: u32, end_ms: u32, position_ms: u32) -> f32 {
    if position_ms <= start_ms {
        return 0.0;
    }
    if position_ms >= end_ms {
        return 1.0;
    }
    (position_ms - start_ms) as f32 / (end_ms - start_ms) as f32
}

/// How much of a syllable has been sung, from 0 to 1.
pub fn syllable_progress(syllable: &Syllable, position_ms: u32) -> f32 {
    progress(syllable.start_ms, syllable.end_ms, position_ms)
}

/// How much of a vocal group has been sung, from 0 to 1.
pub fn group_progress(group: &VocalGroup, position_ms: u32) -> f32 {
    progress(group.start_ms, group.end_ms, position_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::LineKind;

    fn line(start_ms: u32, end_ms: u32) -> LyricLine {
        LyricLine {
            start_ms,
            end_ms,
            kind: LineKind::Interlude,
        }
    }

    #[test]
    fn active_line_is_last_started() {
        let lines = [line(1000, 2000), line(2000, 3000), line(5000, 6000)];
        assert_eq!(active_line(&lines, 0), None);
        assert_eq!(active_line(&lines, 999), None);
        assert_eq!(active_line(&lines, 1000), Some(0));
        assert_eq!(active_line(&lines, 2500), Some(1));
        // Between lines the previous one stays the anchor.
        assert_eq!(active_line(&lines, 4000), Some(1));
        assert_eq!(active_line(&lines, 99_000), Some(2));
        assert_eq!(active_line(&[], 1000), None);
    }

    #[test]
    fn syllable_progress_is_clamped_and_linear() {
        let s = Syllable {
            text: "la".into(),
            start_ms: 1000,
            end_ms: 1400,
            part_of_word: false,
        };
        assert_eq!(syllable_progress(&s, 500), 0.0);
        assert_eq!(syllable_progress(&s, 1100), 0.25);
        assert_eq!(syllable_progress(&s, 1400), 1.0);
        assert_eq!(syllable_progress(&s, 9000), 1.0);
    }

    #[test]
    fn zero_length_syllable_completes_at_its_start() {
        let s = Syllable {
            text: "x".into(),
            start_ms: 1000,
            end_ms: 1000,
            part_of_word: false,
        };
        assert_eq!(syllable_progress(&s, 999), 0.0);
        assert_eq!(syllable_progress(&s, 1000), 0.0);
        assert_eq!(syllable_progress(&s, 1001), 1.0);
    }
}
