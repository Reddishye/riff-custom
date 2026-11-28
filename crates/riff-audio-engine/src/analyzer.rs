//! Spectrum levels for visualizers.
//!
//! [`Analyzer`] runs on the audio thread, inside [`CaptureSink`](crate::CaptureSink):
//! it measures the energy of [`BANDS`] log-spaced frequency bands over
//! overlapping windows and publishes each measurement stamped with the moment
//! it will actually be *heard*. librespot writes ahead of playback (the
//! backend buffers audio), so measuring at write time would run early; the
//! UI asks for [`levels_at`] "now" instead.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::AudioBuffer;

/// Number of frequency bands measured.
pub const BANDS: usize = 24;
const WINDOW: usize = 2048;
const HOP: usize = 1024;
const LOWEST_HZ: f32 = 40.0;
const HIGHEST_HZ: f32 = 12_000.0;
/// Levels map this many decibels below full scale to 0, and 0 dBFS to 1.
const RANGE_DB: f32 = 60.0;
/// A level older than this when asked for means playback stopped elsewhere.
const STALE_AFTER: Duration = Duration::from_millis(250);
/// How far ahead measurements are kept (the backend's buffering).
const MAX_QUEUED: usize = 512;

type Frame = (Instant, [f32; BANDS]);

static FRAMES: Mutex<VecDeque<Frame>> = Mutex::new(VecDeque::new());

/// The band levels (0–1, low to high frequencies) of what is audible at
/// `now`, or `None` if nothing analyzed is playing (paused, stopped, or
/// playing on another device).
pub fn levels_at(now: Instant) -> Option<[f32; BANDS]> {
    let mut frames = FRAMES.lock().ok()?;
    // Drop what has already been heard, keeping the latest heard frame.
    while frames.len() > 1 && frames[1].0 <= now {
        frames.pop_front();
    }
    let (at, levels) = *frames.front()?;
    (at <= now && now.duration_since(at) < STALE_AFTER).then_some(levels)
}

fn publish(frame: Frame) {
    // Never block the audio thread on the UI: skip a frame instead.
    if let Ok(mut frames) = FRAMES.try_lock() {
        if frames.len() >= MAX_QUEUED {
            frames.pop_front();
        }
        frames.push_back(frame);
    }
}

fn clear_published() {
    if let Ok(mut frames) = FRAMES.lock() {
        frames.clear();
    }
}

/// Goertzel coefficients for the band centers, log-spaced.
fn band_coefficients(sample_rate: u32) -> [f32; BANDS] {
    let mut coefficients = [0.0; BANDS];
    let ratio = (HIGHEST_HZ / LOWEST_HZ).powf(1.0 / (BANDS - 1) as f32);
    for (i, coefficient) in coefficients.iter_mut().enumerate() {
        let hz = LOWEST_HZ * ratio.powi(i as i32);
        let bin = (hz * WINDOW as f32 / sample_rate as f32).round();
        *coefficient = 2.0 * (std::f32::consts::TAU * bin / WINDOW as f32).cos();
    }
    coefficients
}

fn hann() -> Vec<f32> {
    (0..WINDOW)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (WINDOW - 1) as f32).cos())
        .collect()
}

/// Levels of one window of mono samples.
fn measure(samples: &[f32], window: &[f32], coefficients: &[f32; BANDS]) -> [f32; BANDS] {
    let mut levels = [0.0; BANDS];
    for (level, &coefficient) in levels.iter_mut().zip(coefficients) {
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for (sample, weight) in samples.iter().zip(window) {
            let s = sample * weight + coefficient * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        let power = (s1 * s1 + s2 * s2 - coefficient * s1 * s2).max(0.0);
        // A full-scale sine yields |X| = N/4 through a Hann window.
        let amplitude = power.sqrt() / (WINDOW as f32 / 4.0);
        let db = 20.0 * amplitude.max(1e-9).log10();
        *level = ((db + RANGE_DB) / RANGE_DB).clamp(0.0, 1.0);
    }
    levels
}

pub struct Analyzer {
    sample_rate: u32,
    coefficients: [f32; BANDS],
    window: Vec<f32>,
    /// Mono samples not yet consumed by a full hop.
    pending: Vec<f32>,
    /// When the first pending sample will be heard.
    pending_starts: Option<Instant>,
    /// When everything written so far will have been heard.
    audible_end: Option<Instant>,
}

impl Analyzer {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            coefficients: band_coefficients(sample_rate),
            window: hann(),
            pending: Vec::with_capacity(WINDOW * 2),
            pending_starts: None,
            audible_end: None,
        }
    }

    /// Forgets everything: playback started, stopped or jumped.
    pub fn reset(&mut self) {
        self.pending.clear();
        self.pending_starts = None;
        self.audible_end = None;
        clear_published();
    }

    fn seconds(&self, samples: usize) -> Duration {
        Duration::from_secs_f64(samples as f64 / self.sample_rate as f64)
    }

    /// Measures a buffer that was just written, `now` being the write time.
    pub fn feed(&mut self, buffer: &AudioBuffer, now: Instant) {
        let channels = buffer.channels.max(1) as usize;
        if buffer.sample_rate != self.sample_rate {
            *self = Self::new(buffer.sample_rate);
        }
        // Written now, heard once everything before it has played.
        let starts = self.audible_end.filter(|end| *end > now).unwrap_or(now);
        let frames = buffer.samples.len() / channels;
        self.audible_end = Some(starts + self.seconds(frames));

        if self.pending.is_empty() {
            self.pending_starts = Some(starts);
        }
        self.pending.extend(
            buffer
                .samples
                .chunks(channels)
                .map(|frame| (frame.iter().sum::<f64>() / channels as f64) as f32),
        );

        while self.pending.len() >= WINDOW {
            let levels = measure(&self.pending[..WINDOW], &self.window, &self.coefficients);
            if let Some(window_starts) = self.pending_starts {
                // Stamped with the middle of the window.
                publish((window_starts + self.seconds(WINDOW / 2), levels));
                self.pending_starts = Some(window_starts + self.seconds(HOP));
            }
            self.pending.drain(..HOP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, amplitude: f32, sample_rate: u32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| amplitude * (std::f32::consts::TAU * hz * i as f32 / sample_rate as f32).sin())
            .collect()
    }

    fn band_hz(band: usize) -> f32 {
        let ratio = (HIGHEST_HZ / LOWEST_HZ).powf(1.0 / (BANDS - 1) as f32);
        LOWEST_HZ * ratio.powi(band as i32)
    }

    #[test]
    fn a_tone_lights_its_own_band() {
        let rate = 44_100;
        let band = 12;
        let samples = sine(band_hz(band), 0.5, rate, WINDOW);
        let levels = measure(&samples, &hann(), &band_coefficients(rate));
        let loudest = (0..BANDS)
            .max_by(|&a, &b| levels[a].total_cmp(&levels[b]))
            .unwrap();
        assert_eq!(loudest, band, "{levels:?}");
        // -6 dBFS is near the top of the 60 dB range.
        assert!(levels[band] > 0.85, "{}", levels[band]);
        // Far bands stay low.
        assert!(levels[0] < 0.5 && levels[BANDS - 1] < 0.5, "{levels:?}");
    }

    #[test]
    fn silence_is_zero() {
        let levels = measure(&vec![0.0; WINDOW], &hann(), &band_coefficients(44_100));
        assert!(levels.iter().all(|l| *l == 0.0));
    }

    #[test]
    fn measurements_are_stamped_when_heard() {
        let mut analyzer = Analyzer::new(44_100);
        let now = Instant::now();
        // Two one-second buffers written at once: the second is heard a
        // second later than the first.
        let second = AudioBuffer::new(vec![0.0; 44_100 * 2], 2, 44_100);
        analyzer.feed(&second, now);
        let first_end = analyzer.audible_end.unwrap();
        analyzer.feed(&second, now);
        let second_end = analyzer.audible_end.unwrap();
        assert_eq!(first_end, now + Duration::from_secs(1));
        assert_eq!(second_end, now + Duration::from_secs(2));
        // Written late (after an underrun), it plays right away.
        let later = now + Duration::from_secs(5);
        analyzer.feed(&second, later);
        assert_eq!(analyzer.audible_end.unwrap(), later + Duration::from_secs(1));
    }
}
