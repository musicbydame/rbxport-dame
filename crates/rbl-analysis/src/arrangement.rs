//! Musical arrangement detection for DJ hot cues (pads A–H).
//!
//! Reads a track's beat grid and 3-band energy profile (from existing rekordbox
//! ANLZ waveforms like `PWV6`/`PWV7`/`PWV4`/`PWV3` or freshly computed
//! waveforms) and locates up to eight phrase-aligned arrangement landmarks:
//! `Intro`, `Bass`, `Break`, `Build`, `Fake`, `Drop`, `Drop B`, `Break 2`,
//! `Drop 2`, `Drop 2B`, `Bridge`, `Outro`, etc.
//!
//! Every cue is snapped to a downbeat (beat 1 of a bar) so it is immediately
//! mixable on a CDJ.

/// One beat from a beat grid, stripped down to what arrangement detection needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrangementBeat {
    /// 1..=4, where 1 is the downbeat.
    pub beat_number: u16,
    /// Milliseconds from track start.
    pub time_ms: u32,
}

/// One 3-band energy sample across the track, normalized to `0.0..=1.0`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BandFrame {
    pub low: f32,
    pub mid: f32,
    pub high: f32,
}

/// One auto-detected arrangement cue point ready to preview or write to pads A–H.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrangementCue {
    /// Position in milliseconds, snapped to a downbeat.
    pub position_ms: u32,
    /// Human-readable DJ arrangement label (e.g. `"Intro"`, `"Drop"`, `"Fake"`).
    pub label: String,
    /// Rekordbox hot-cue `ColorTableIndex` for visual recognition on CDJs.
    pub color_index: u8,
}

/// Structural hint derived from a saved song-structure tag (e.g. rekordbox `PSSI`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhraseHintKind {
    Intro,
    Up,
    Down,
    Chorus,
    Verse,
    Bridge,
    Outro,
}

impl PhraseHintKind {
    /// Maps a rekordbox `PSSI` phrase label (such as `"CHORUS 1"`, `"DOWN"`,
    /// `"BRIDGE"`, or `"OUTRO 2"`) into a structural hint kind.
    #[must_use]
    pub fn from_rekordbox_label(label: &str) -> Option<Self> {
        let s = label.trim();
        if s.starts_with("OUTRO") {
            Some(Self::Outro)
        } else if s.starts_with("BRIDGE") {
            Some(Self::Bridge)
        } else if s.starts_with("CHORUS") {
            Some(Self::Chorus)
        } else if s.starts_with("DOWN") {
            Some(Self::Down)
        } else if s.starts_with("UP") {
            Some(Self::Up)
        } else if s.starts_with("VERSE") {
            Some(Self::Verse)
        } else if s.starts_with("INTRO") {
            Some(Self::Intro)
        } else {
            None
        }
    }
}

/// One saved phrase boundary (e.g. from rekordbox `PSSI`) used as a hybrid hint
/// alongside audio energy analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrangementPhrase {
    /// Phrase start timestamp in milliseconds on the beat grid.
    pub time_ms: u32,
    pub kind: PhraseHintKind,
}

// Rekordbox desktop hot-cue palette indices (matching `CueColorMenu.tsx`).
const COLOR_INTRO: u8 = 9; // #00E0FF Cyan
const COLOR_BASS: u8 = 56; // #B432FF Purple
const COLOR_BREAK: u8 = 3; // #508CFF Blue
const COLOR_BUILD: u8 = 32; // #C3AF04 Yellow
const COLOR_FAKE: u8 = 49; // #DE44CF Magenta
const COLOR_DROP: u8 = 41; // #E02823 Red
const COLOR_DROP_B: u8 = 38; // #E0641B Orange
const COLOR_BRIDGE: u8 = 15; // #19A08C Teal
const COLOR_OUTRO: u8 = 22; // #28E214 Green

/// Maximum hot cues generated (pads A–H on a CDJ).
const TARGET_CUES: usize = 8;
const PHRASE_HINT_BONUS: f32 = 0.30;

/// Converts a `PWV6` or `PWV7` 3-band byte slice (3 bytes per column: low, mid,
/// high, each `0..=127` or `0..=31`) into normalized [`BandFrame`]s.
#[must_use]
pub fn frames_from_bands(bytes: &[u8]) -> Vec<BandFrame> {
    let max_val = bytes.iter().copied().max().unwrap_or(1).max(1);
    let scale = 1.0 / f32::from(max_val);
    bytes
        .chunks_exact(3)
        .map(|c| BandFrame {
            low: f32::from(c[0]) * scale,
            mid: f32::from(c[1]) * scale,
            high: f32::from(c[2]) * scale,
        })
        .collect()
}

/// Converts a `PWV4` 6-byte colour overview into approximate 3-band frames.
///
/// `PWV4` stores 6 bytes per column; bytes 3..6 carry the RGB heights (red ≈
/// low, green ≈ mid, blue ≈ high).
#[must_use]
pub fn frames_from_pwv4(bytes: &[u8]) -> Vec<BandFrame> {
    let mut frames = Vec::with_capacity(bytes.len() / 6);
    for c in bytes.chunks_exact(6) {
        frames.push(BandFrame {
            low: f32::from(c[3]) / 255.0,
            mid: f32::from(c[4]) / 255.0,
            high: f32::from(c[5]) / 255.0,
        });
    }
    normalize_raw_frames(&mut frames);
    frames
}

/// Converts a `PWV5` 2-byte colour detail waveform into approximate 3-band
/// frames (bits 15..13 red, 12..10 green, 9..7 blue, 6..2 height).
#[must_use]
pub fn frames_from_pwv5(bytes: &[u8]) -> Vec<BandFrame> {
    let mut frames = Vec::with_capacity(bytes.len() / 2);
    for c in bytes.chunks_exact(2) {
        let word = u16::from_be_bytes([c[0], c[1]]);
        let r = f32::from((word >> 13) & 0x7) / 7.0;
        let g = f32::from((word >> 10) & 0x7) / 7.0;
        let b = f32::from((word >> 7) & 0x7) / 7.0;
        let h = f32::from((word >> 2) & 0x1F) / 31.0;
        frames.push(BandFrame {
            low: h * (0.4 + 0.6 * r),
            mid: h * (0.4 + 0.6 * g),
            high: h * (0.4 + 0.6 * b),
        });
    }
    normalize_raw_frames(&mut frames);
    frames
}

/// Converts a mono waveform (`PWV3` or `PWAV`, 1 byte per column, low 5 bits =
/// height) into uniform 3-band frames.
#[must_use]
pub fn frames_from_mono(bytes: &[u8]) -> Vec<BandFrame> {
    bytes
        .iter()
        .map(|&b| {
            let h = f32::from(b & 0x1F) / 31.0;
            BandFrame { low: h, mid: h, high: h }
        })
        .collect()
}

/// Band frames per second measured from audio by [`AudioBands`].
const AUDIO_FRAMES_PER_SEC: u32 = 50;

/// Measures bass, mid and high RMS energy straight from decoded PCM, 50 frames
/// a second, so section changes land on the exact bar the audio changes in.
/// Waveform previews (`PWV6` is 1,200 smoothed columns for the whole track)
/// blur and delay a change by up to a bar.
///
/// Fed in chunks so a long mix is never held in memory whole.
pub struct AudioBands {
    rate: u32,
    hop: usize,
    // Fourth-order Butterworth splits: kick/bass under 150 Hz, highs over 4 kHz.
    low: [crate::waveform::OverviewFilter; 2],
    mid: [crate::waveform::OverviewFilter; 3],
    high: [crate::waveform::OverviewFilter; 2],
    sums: [f64; 3],
    filled: usize,
    samples: u64,
    frames: Vec<BandFrame>,
}

impl AudioBands {
    #[must_use]
    pub fn new(rate: u32) -> Self {
        use crate::waveform::OverviewFilter as F;
        Self {
            rate,
            hop: (rate / AUDIO_FRAMES_PER_SEC).max(1) as usize,
            low: [F::new(rate, 150.0, false), F::new(rate, 150.0, false)],
            mid: [F::new(rate, 150.0, true), F::new(rate, 150.0, true), F::new(rate, 4_000.0, false)],
            high: [F::new(rate, 4_000.0, true), F::new(rate, 4_000.0, true)],
            sums: [0.0; 3],
            filled: 0,
            samples: 0,
            frames: Vec::new(),
        }
    }

    pub fn push(&mut self, samples: &[f32]) {
        for &s in samples {
            let x = f64::from(s);
            let l = self.low.iter_mut().fold(x, |v, f| f.process(v));
            let m = self.mid.iter_mut().fold(x, |v, f| f.process(v));
            let h = self.high.iter_mut().fold(x, |v, f| f.process(v));
            self.sums[0] += l * l;
            self.sums[1] += m * m;
            self.sums[2] += h * h;
            self.filled += 1;
            if self.filled == self.hop {
                self.flush();
            }
        }
        self.samples += samples.len() as u64;
    }

    fn flush(&mut self) {
        let n = self.filled.max(1) as f64;
        let [l, m, h] = self.sums.map(|v| (v / n).sqrt() as f32);
        self.frames.push(BandFrame { low: l, mid: m, high: h });
        self.sums = [0.0; 3];
        self.filled = 0;
    }

    /// The frames and the audio's exact length in milliseconds. The frames
    /// cover exactly that length, as [`detect_arrangement_cues`] assumes.
    #[must_use]
    pub fn finish(mut self) -> (Vec<BandFrame>, u32) {
        if self.filled > 0 {
            self.flush();
        }
        let duration_ms = u32::try_from(self.samples * 1_000 / u64::from(self.rate.max(1))).unwrap_or(u32::MAX);
        normalize_raw_frames(&mut self.frames);
        (self.frames, duration_ms)
    }
}

fn normalize_raw_frames(frames: &mut [BandFrame]) {
    let mut max_v = 0.0_f32;
    for f in frames.iter() {
        max_v = max_v.max(f.low).max(f.mid).max(f.high);
    }
    if max_v > 1e-4 {
        let inv = 1.0 / max_v;
        for f in frames.iter_mut() {
            f.low = (f.low * inv).min(1.0);
            f.mid = (f.mid * inv).min(1.0);
            f.high = (f.high * inv).min(1.0);
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct BarFeature {
    start_ms: u32,
    low: f32,
    mid: f32,
    high: f32,
    total: f32,
}

#[derive(Debug, Clone)]
struct Candidate {
    bar: usize,
    position_ms: u32,
    label: String,
    color_index: u8,
    priority: u8,
    /// True for `Fake` cues that may sit 1–3 bars right before a Drop.
    tight_before_drop: bool,
}

#[derive(Debug, Clone, Copy)]
struct DropRegion {
    start_bar: usize,
    end_bar: usize,
}

#[derive(Debug, Clone, Copy)]
struct BarPhrase {
    bar: usize,
    kind: PhraseHintKind,
}

/// Detects up to 8 arrangement-based DJ cue points for a track from audio energy
/// alone.
///
/// Works even when `beats` or `frames` are empty (synthesizing a grid from
/// `bpm_x100` or spacing cues evenly across `duration_ms` as a graceful
/// fallback), so every playable track receives 8 usable cue points.
#[must_use]
pub fn detect_arrangement_cues(
    frames: &[BandFrame],
    beats: &[ArrangementBeat],
    duration_ms: u32,
    bpm_x100: u32,
) -> Vec<ArrangementCue> {
    detect_arrangement_cues_with_phrases(frames, beats, &[], duration_ms, bpm_x100)
}

/// Hybrid arrangement detector: combines audio energy analysis with optional
/// saved phrase hints (such as rekordbox `PSSI` phrases when available).
///
/// When `phrases` is empty, behaves identically to [`detect_arrangement_cues`].
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn detect_arrangement_cues_with_phrases(
    frames: &[BandFrame],
    beats: &[ArrangementBeat],
    phrases: &[ArrangementPhrase],
    duration_ms: u32,
    bpm_x100: u32,
) -> Vec<ArrangementCue> {
    if duration_ms < 4_000 {
        return Vec::new();
    }

    let mut bar_starts = build_bar_starts(beats, duration_ms, bpm_x100);
    if bar_starts.is_empty() {
        return Vec::new();
    }
    let first_sound = first_sound_ms(frames, duration_ms);
    // rekordbox's grid can start a bar after the audio (tracks bounced from a
    // DAW at 0 ms), so extend it back to cover the first sound.
    if let (Some(sound), [a, b, ..]) = (first_sound, bar_starts.as_slice()) {
        let bar_ms = b - a;
        let mut prepend = Vec::new();
        let mut t = *a;
        while t > sound && t + bar_ms / 16 >= bar_ms {
            t = t.saturating_sub(bar_ms);
            prepend.push(t);
        }
        prepend.reverse();
        bar_starts.splice(0..0, prepend);
    }

    let bars = extract_bar_features(frames, &bar_starts, duration_ms);
    let n = bars.len();
    if n <= TARGET_CUES {
        return fallback_short_track(&bars);
    }

    // The Intro goes on the first downbeat at (or a 16th before) the first sound,
    // so a CDJ cued there starts on the transient, and after any pickup.
    let first_bar = match (first_sound, bar_starts.get(1).zip(bar_starts.first())) {
        (Some(sound), Some((b, a))) => bars.iter().position(|bar| bar.start_ms + (b - a) / 16 >= sound),
        _ => bars.iter().position(|b| b.total >= 0.04),
    }
    .unwrap_or(0)
    .min(n.saturating_sub(1));
    let last_audible = bars
        .iter()
        .rposition(|b| b.total >= 0.08)
        .unwrap_or(n - 1)
        .max(first_bar);

    let bar_phrases = map_phrases_to_bars(phrases, &bar_starts);

    let mut novelty = compute_novelty(&bars);
    for p in &bar_phrases {
        if p.bar < novelty.len() {
            novelty[p.bar] += PHRASE_HINT_BONUS;
        }
    }

    let audio_drops = find_drop_regions(&bars, first_bar, last_audible);
    let drops = refine_drops_with_phrases(&bars, audio_drops, &bar_phrases, first_bar, last_audible);

    let mut candidates: Vec<Candidate> = Vec::new();

    // 1. Intro
    candidates.push(Candidate {
        bar: first_bar,
        position_ms: bars[first_bar].start_ms,
        label: "Intro".into(),
        color_index: COLOR_INTRO,
        priority: 100,
        tight_before_drop: false,
    });

    // 2. Drops, Drop B, Fakeouts, Breaks, Bass, Bridge, Outro
    let first_drop = drops.first().copied();
    let second_drop = drops.get(1).copied();

    if let Some(d1) = first_drop {
        candidates.push(Candidate {
            bar: d1.start_bar,
            position_ms: bars[d1.start_bar].start_ms,
            label: "Drop".into(),
            color_index: COLOR_DROP,
            priority: 98,
            tight_before_drop: false,
        });

        // Fakeout immediately before Drop 1 (1..=6 bars before drop).
        if let Some(fake_bar) = find_fakeout(&bars, first_bar, d1.start_bar) {
            candidates.push(Candidate {
                bar: fake_bar,
                position_ms: bars[fake_bar].start_ms,
                label: "Fake".into(),
                color_index: COLOR_FAKE,
                priority: 80,
                tight_before_drop: true,
            });
        }

        // Break before Drop 1.
        let break1 = find_break_before(&bars, &novelty, first_bar, d1.start_bar);
        if let Some(b1) = break1 {
            candidates.push(Candidate {
                bar: b1,
                position_ms: bars[b1].start_ms,
                label: "Break".into(),
                color_index: COLOR_BREAK,
                priority: 90,
                tight_before_drop: false,
            });
        }

        // Bass entrance in the intro (before Break 1 or Drop 1).
        let bass_limit = break1.unwrap_or(d1.start_bar);
        if let Some(bass_bar) = find_bass_in(&bars, first_bar, bass_limit) {
            candidates.push(Candidate {
                bar: bass_bar,
                position_ms: bars[bass_bar].start_ms,
                label: "Bass".into(),
                color_index: COLOR_BASS,
                priority: 84,
                tight_before_drop: false,
            });
        }

        // Drop B (second phrase half of Drop 1).
        if let Some(db1) = find_drop_b(&bars, &novelty, d1) {
            candidates.push(Candidate {
                bar: db1,
                position_ms: bars[db1].start_ms,
                label: "Drop B".into(),
                color_index: COLOR_DROP_B,
                priority: 82,
                tight_before_drop: false,
            });
        }
    }

    if let Some(d2) = second_drop {
        candidates.push(Candidate {
            bar: d2.start_bar,
            position_ms: bars[d2.start_bar].start_ms,
            label: "Drop 2".into(),
            color_index: COLOR_DROP,
            priority: 96,
            tight_before_drop: false,
        });

        // Break 2 between Drop 1 and Drop 2.
        if let Some(d1) = first_drop {
            let b2 = find_break_between_hybrid(&bars, &novelty, &bar_phrases, d1, d2.start_bar);
            if let Some(b2) = b2 {
                candidates.push(Candidate {
                    bar: b2,
                    position_ms: bars[b2].start_ms,
                    label: "Break 2".into(),
                    color_index: COLOR_BREAK,
                    priority: 93,
                    tight_before_drop: false,
                });
            }
        }

        // Fakeout before Drop 2.
        let search_from = first_drop.map_or(first_bar, |d1| d1.end_bar);
        if let Some(fake2) = find_fakeout(&bars, search_from, d2.start_bar) {
            candidates.push(Candidate {
                bar: fake2,
                position_ms: bars[fake2].start_ms,
                label: "Fake 2".into(),
                color_index: COLOR_FAKE,
                priority: 76,
                tight_before_drop: true,
            });
        }

        // Drop 2B.
        if let Some(db2) = find_drop_b(&bars, &novelty, d2) {
            candidates.push(Candidate {
                bar: db2,
                position_ms: bars[db2].start_ms,
                label: "Drop 2B".into(),
                color_index: COLOR_DROP_B,
                priority: 78,
                tight_before_drop: false,
            });
        }
    }

    // Bridge (right before Outro) and Outro after the last drop.
    let phrase_anchor = first_drop.map_or(first_bar, |d| d.start_bar);
    let (bridge_bar, outro_bar) = find_bridge_and_outro(
        &bars,
        &novelty,
        &bar_phrases,
        first_bar,
        last_audible,
        second_drop.or(first_drop),
        phrase_anchor,
    );
    if let Some(br) = bridge_bar {
        candidates.push(Candidate {
            bar: br,
            position_ms: bars[br].start_ms,
            label: "Bridge".into(),
            color_index: COLOR_BRIDGE,
            priority: 91,
            tight_before_drop: false,
        });
    }
    if let Some(outro) = outro_bar {
        candidates.push(Candidate {
            bar: outro,
            position_ms: bars[outro].start_ms,
            label: "Outro".into(),
            color_index: COLOR_OUTRO,
            priority: 95,
            tight_before_drop: false,
        });
    }

    // Producers cut the low end for the last 1-2 bars of a phrase before a
    // break, bridge, or outro (from a drop, or from the intro into the first break).
    // A 1-bar cut snaps to the next 4-bar line, a 2-bar cut to the next 8-bar line.
    // The section starts on the phrase line after that cut, so move the cue
    // there, counted in 4-bar steps from the first drop.
    if let Some(d1) = first_drop {
        let phrase = d1.start_bar % 4;
        for c in &mut candidates {
            if !(c.label.starts_with("Break") || c.label == "Bridge" || c.label == "Outro") {
                continue;
            }
            let ahead = (phrase + 4 - c.bar % 4) % 4;
            let on_saved_phrase = bar_phrases.iter().any(|p| p.bar == c.bar);
            // A 2-bar cut only ends a full 8-bar phrase; skip the 2-bar shift
            // when the cue already sits on a saved PSSI phrase boundary (handles
            // tracks with an odd-length mid-track phrase shift).
            let full_phrase = ahead == 1
                || (!on_saved_phrase && ahead == 2 && (c.bar + 2) % 8 == d1.start_bar % 8);
            if full_phrase && c.bar + ahead < n {
                c.bar += ahead;
            } else if ahead == 3 && c.bar > first_bar {
                // One bar past the line: the cut was heard late.
                c.bar -= 1;
            }
            c.position_ms = bars[c.bar].start_ms;
        }
    }

    let mut selected = deduplicate_candidates(candidates);
    let midpoint_ms = duration_ms.div_ceil(2);
    balance_cues(&mut selected, &bars, &novelty, midpoint_ms, last_audible, first_drop, second_drop);

    selected
        .into_iter()
        .map(|c| ArrangementCue {
            position_ms: c.position_ms,
            label: c.label,
            color_index: c.color_index,
        })
        .collect()
}

/// Builds bar downbeat timestamps in milliseconds.
/// When the audio first rises above 5% of its loudest frame, if it ever does.
fn first_sound_ms(frames: &[BandFrame], duration_ms: u32) -> Option<u32> {
    let level = |f: &BandFrame| f.low + f.mid + f.high;
    let peak = frames.iter().map(level).fold(0.0_f32, f32::max);
    if peak <= 0.0 {
        return None;
    }
    let i = frames.iter().position(|f| level(f) > peak * 0.05)?;
    u32::try_from(i as u64 * u64::from(duration_ms) / frames.len() as u64).ok()
}

fn build_bar_starts(beats: &[ArrangementBeat], duration_ms: u32, bpm_x100: u32) -> Vec<u32> {
    let mut downbeats: Vec<u32> = beats
        .iter()
        .filter(|b| b.beat_number == 1 && b.time_ms < duration_ms)
        .map(|b| b.time_ms)
        .collect();

    if downbeats.len() < 4 && beats.len() >= 16 {
        downbeats = beats
            .iter()
            .step_by(4)
            .filter(|b| b.time_ms < duration_ms)
            .map(|b| b.time_ms)
            .collect();
    }

    downbeats.sort_unstable();
    downbeats.dedup();

    if downbeats.len() >= 4 {
        return downbeats;
    }

    // Fallback: synthesize a 4-beat bar grid from the track BPM (or 128 BPM).
    let bpm = if (4_000..=25_000).contains(&bpm_x100) {
        f64::from(bpm_x100) / 100.0
    } else {
        128.0
    };
    let bar_ms = (240_000.0 / bpm).max(800.0);
    let mut starts = Vec::new();
    let mut t = 0.0_f64;
    while (t as u32) < duration_ms {
        starts.push(t.round() as u32);
        t += bar_ms;
    }
    starts
}

/// Computes normalized per-bar 3-band energy features.
fn extract_bar_features(
    frames: &[BandFrame],
    bar_starts: &[u32],
    duration_ms: u32,
) -> Vec<BarFeature> {
    let n_bars = bar_starts.len();
    let mut raw: Vec<BarFeature> = Vec::with_capacity(n_bars);

    if frames.is_empty() || duration_ms == 0 {
        for &start_ms in bar_starts {
            raw.push(BarFeature { start_ms, low: 0.5, mid: 0.5, high: 0.5, total: 0.5 });
        }
        return raw;
    }

    let n_frames = frames.len();
    let dur_f = f64::from(duration_ms);

    for i in 0..n_bars {
        let start_ms = bar_starts[i];
        let end_ms = bar_starts.get(i + 1).copied().unwrap_or(duration_ms).min(duration_ms);
        let f_start = ((f64::from(start_ms) / dur_f) * n_frames as f64).floor() as usize;
        let f_end = ((f64::from(end_ms) / dur_f) * n_frames as f64).ceil() as usize;
        let lo = f_start.min(n_frames.saturating_sub(1));
        let hi = f_end.clamp(lo + 1, n_frames);

        let mut sum_low = 0.0_f32;
        let mut sum_mid = 0.0_f32;
        let mut sum_high = 0.0_f32;
        let count = (hi - lo) as f32;
        for f in &frames[lo..hi] {
            sum_low += f.low;
            sum_mid += f.mid;
            sum_high += f.high;
        }
        let low = sum_low / count;
        let mid = sum_mid / count;
        let high = sum_high / count;
        let total = 0.48 * low + 0.34 * mid + 0.18 * high;
        raw.push(BarFeature { start_ms, low, mid, high, total });
    }

    // Normalize each channel by its 90th percentile so quiet and loud masters
    // share the same thresholds.
    let p90_low = percentile90(raw.iter().map(|b| b.low)).max(0.05);
    let p90_mid = percentile90(raw.iter().map(|b| b.mid)).max(0.05);
    let p90_high = percentile90(raw.iter().map(|b| b.high)).max(0.05);
    let p90_total = percentile90(raw.iter().map(|b| b.total)).max(0.05);

    for b in &mut raw {
        b.low = (b.low / p90_low).min(1.2);
        b.mid = (b.mid / p90_mid).min(1.2);
        b.high = (b.high / p90_high).min(1.2);
        b.total = (b.total / p90_total).min(1.2);
    }

    raw
}

fn percentile90(iter: impl Iterator<Item = f32>) -> f32 {
    let mut vals: Vec<f32> = iter.filter(|v| v.is_finite()).collect();
    if vals.is_empty() {
        return 1.0;
    }
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = ((vals.len() as f32) * 0.90).floor() as usize;
    vals[idx.min(vals.len() - 1)]
}

/// Computes a bar-level structural novelty score comparing the 4 bars before
/// bar `i` with the 4 bars starting at bar `i`.
fn compute_novelty(bars: &[BarFeature]) -> Vec<f32> {
    let n = bars.len();
    let mut nov = vec![0.0_f32; n];
    let w = 4_usize;
    if n < w * 2 {
        return nov;
    }
    for i in w..=(n - w) {
        let prev = mean_bar(&bars[i - w..i]);
        let next = mean_bar(&bars[i..i + w]);
        let diff = (next.low - prev.low).abs() * 1.4
            + (next.mid - prev.mid).abs() * 1.0
            + (next.high - prev.high).abs() * 0.8
            + (next.total - prev.total).abs() * 1.2;
        // Slight preference for 4-bar and 8-bar phrase boundaries.
        let phrase_bonus = if i % 8 == 0 {
            1.15
        } else if i % 4 == 0 {
            1.06
        } else {
            1.0
        };
        nov[i] = diff * phrase_bonus;
    }
    nov
}

fn mean_bar(slice: &[BarFeature]) -> BarFeature {
    if slice.is_empty() {
        return BarFeature { start_ms: 0, low: 0.0, mid: 0.0, high: 0.0, total: 0.0 };
    }
    let inv = 1.0 / slice.len() as f32;
    let mut low = 0.0;
    let mut mid = 0.0;
    let mut high = 0.0;
    let mut total = 0.0;
    for b in slice {
        low += b.low;
        mid += b.mid;
        high += b.high;
        total += b.total;
    }
    BarFeature {
        start_ms: slice[0].start_ms,
        low: low * inv,
        mid: mid * inv,
        high: high * inv,
        total: total * inv,
    }
}

/// Finds primary high-energy drop regions (typically Drop 1 and Drop 2).
fn find_drop_regions(bars: &[BarFeature], first_bar: usize, last_audible: usize) -> Vec<DropRegion> {
    if last_audible <= first_bar + 8 {
        return Vec::new();
    }

    let min_drop_bars = if bars.len() >= 64 { 8 } else { 4 };
    let mut merged = collect_drop_regions(bars, first_bar, last_audible, 0.74, 0.66, min_drop_bars);

    let span = last_audible.saturating_sub(first_bar);

    // If only one drop cleared the primary threshold, check the opposite half
    // with a slightly relaxed threshold so a softer or shorter Drop 2 (or Drop 1)
    // is not missed.
    if merged.len() == 1 && span >= 48 {
        let d = merged[0];
        let after_d = d.end_bar + 8;
        if after_d + 6 <= last_audible.saturating_sub(4) && d.end_bar < first_bar + (span * 65) / 100 {
            let back = collect_drop_regions(bars, after_d, last_audible.saturating_sub(4), 0.62, 0.52, 6);
            if let Some(best_back) = back.into_iter().max_by(|a, b| {
                drop_score(bars, *a)
                    .partial_cmp(&drop_score(bars, *b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            }) {
                merged.push(best_back);
            }
        } else if d.start_bar > first_bar + (span * 55) / 100 && d.start_bar >= first_bar + 16 {
            let front = collect_drop_regions(bars, first_bar + 4, d.start_bar.saturating_sub(6), 0.62, 0.52, 6);
            if let Some(best_front) = front.into_iter().max_by(|a, b| {
                drop_score(bars, *a)
                    .partial_cmp(&drop_score(bars, *b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            }) {
                merged.insert(0, best_front);
            }
        }
    }

    // Avoid mistaking an intro bass groove (e.g. bars 8..32 or 16..32 in a club
    // extended mix) for Drop 1 when there are at least two real drops later.
    let intro_end_cap = (first_bar + 36).min(first_bar + (span * 35) / 100);
    while merged.len() > 2 {
        let r0 = merged[0];
        let is_early_intro_groove = r0.start_bar <= first_bar + 20 && r0.end_bar <= intro_end_cap;
        let is_very_early = r0.start_bar <= first_bar + 4;
        if is_very_early || is_early_intro_groove {
            merged.remove(0);
        } else {
            break;
        }
    }

    if merged.len() <= 2 {
        return merged;
    }

    // Choose Drop 1 and Drop 2 with full-song balance so two first-half regions
    // (or a mid-drop split) cannot starve the second half of a Drop 2 cue.
    select_balanced_drops(bars, &merged, first_bar, last_audible)
}

fn collect_drop_regions(
    bars: &[BarFeature],
    range_lo: usize,
    range_hi: usize,
    total_thresh: f32,
    low_thresh: f32,
    min_drop_bars: usize,
) -> Vec<DropRegion> {
    let n = bars.len();
    if range_hi >= n || range_hi <= range_lo + min_drop_bars {
        return Vec::new();
    }

    // Per bar, not a moving window: a forward window marks a drop's start
    // and end bars early, which is the bar-off error this is meant to avoid.
    let mut hot = vec![false; n];
    for i in range_lo..=range_hi {
        hot[i] = bars[i].total >= total_thresh && bars[i].low >= low_thresh;
    }

    // Bridge fills/dips of up to 2 bars inside a drop.
    for i in (range_lo + 1)..range_hi {
        if !hot[i] && hot[i - 1] {
            if let Some(gap) = (1..=2).find(|&g| i + g <= range_hi && hot[i + g]) {
                hot[i..i + gap].fill(true);
            }
        }
    }

    let mut regions: Vec<DropRegion> = Vec::new();
    let mut i = range_lo;
    while i <= range_hi {
        if !hot[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i <= range_hi && hot[i] {
            i += 1;
        }
        let end = i;
        if end - start >= min_drop_bars {
            let refined_start = refine_drop_start(bars, start, range_lo);
            regions.push(DropRegion { start_bar: refined_start, end_bar: end });
        }
    }

    // Merge regions separated by fewer than 6 bars (likely one long drop with a short fill).
    let mut merged: Vec<DropRegion> = Vec::new();
    for r in regions {
        if let Some(last) = merged.last_mut() {
            if r.start_bar <= last.end_bar + 6 {
                last.end_bar = r.end_bar.max(last.end_bar);
                continue;
            }
        }
        merged.push(r);
    }
    merged
}

/// Picks two chronological drops (`Drop` and `Drop 2`) across the first and
/// second halves of the track when three or more hot regions exist.
fn select_balanced_drops(
    bars: &[BarFeature],
    merged: &[DropRegion],
    first_bar: usize,
    last_audible: usize,
) -> Vec<DropRegion> {
    let span = last_audible.saturating_sub(first_bar).max(1);
    let mid_bar = first_bar + span / 2;

    let front: Vec<DropRegion> = merged.iter().copied().filter(|r| r.start_bar < mid_bar).collect();
    let back: Vec<DropRegion> = merged.iter().copied().filter(|r| r.start_bar >= mid_bar).collect();

    if !front.is_empty() && !back.is_empty() {
        // Pick the strongest drop in the first half. If it has a sibling piece
        // within an 8-bar mid-drop dip before a much wider main breakdown to
        // Drop 2, extend its end_bar across that dip so Break 2 lands on the
        // main breakdown.
        let mut d1 = front
            .iter()
            .copied()
            .max_by(|a, b| {
                let sa = drop_score(bars, *a) * if a.start_bar >= first_bar + 24 { 1.15 } else { 1.0 };
                let sb = drop_score(bars, *b) * if b.start_bar >= first_bar + 24 { 1.15 } else { 1.0 };
                sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(front[0]);

        // Pick Drop 2 from the back half, preferring substantial drops in the
        // 55%..85% zone over a late 8-bar outro bass tail or an early mid-track hit.
        let back_score = |r: DropRegion| -> f32 {
            let frac = (r.start_bar.saturating_sub(first_bar)) as f32 / span as f32;
            let len = r.end_bar.saturating_sub(r.start_bar);
            let zone_mult = if (0.55..=0.84).contains(&frac) && len >= 12 {
                1.25
            } else if frac > 0.86 && len <= 10 {
                0.65
            } else {
                1.0
            };
            drop_score(bars, r) * zone_mult
        };

        let d2 = back
            .iter()
            .copied()
            .filter(|r| r.start_bar >= d1.end_bar + 6)
            .max_by(|a, b| {
                back_score(*a)
                    .partial_cmp(&back_score(*b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .or_else(|| {
                back.iter().copied().max_by(|a, b| {
                    back_score(*a)
                        .partial_cmp(&back_score(*b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
            })
            .unwrap_or(back[0]);

        // Merge a short (<= 8 bar) mid-drop dip inside Drop 1 when the main
        // breakdown to Drop 2 is substantially wider (>= 16 bars).
        for sibling in merged {
            if sibling.start_bar > d1.end_bar
                && sibling.start_bar <= d1.end_bar + 8
                && sibling.end_bar + 16 <= d2.start_bar
            {
                d1.end_bar = sibling.end_bar;
            }
        }

        return vec![d1, d2];
    }

    // Fallback: all regions sit in one half; keep top 2 by score chronologically.
    let mut ranked = merged.to_vec();
    ranked.sort_by(|a, b| {
        drop_score(bars, *b)
            .partial_cmp(&drop_score(bars, *a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    ranked.truncate(2);
    ranked.sort_by_key(|r| r.start_bar);
    ranked
}

fn refine_drop_start(bars: &[BarFeature], rough: usize, first_bar: usize) -> usize {
    let lo = rough.saturating_sub(3).max(first_bar + 1);
    let hi = (rough + 3).min(bars.len().saturating_sub(1));
    let mut best = rough;
    let mut best_jump = -1.0_f32;
    for b in lo..=hi {
        let prev_low = bars[b - 1].low;
        let curr_low = bars[b].low;
        let jump = (curr_low - prev_low) + 0.5 * (bars[b].total - bars[b - 1].total);
        if jump > best_jump {
            best_jump = jump;
            best = b;
        }
    }
    best
}

fn drop_score(bars: &[BarFeature], region: DropRegion) -> f32 {
    let len = (region.end_bar.saturating_sub(region.start_bar)) as f32;
    let m = mean_bar(&bars[region.start_bar..region.end_bar.min(bars.len())]);
    (m.total + m.low) * len.sqrt()
}

/// Detects a fakeout (false drop / pre-drop silence or dip) 1..=6 bars before a
/// Drop.
fn find_fakeout(bars: &[BarFeature], min_bar: usize, drop_start: usize) -> Option<usize> {
    if drop_start < min_bar + 4 {
        return None;
    }
    let window_start = drop_start.saturating_sub(6).max(min_bar + 2);
    // Look for a sharp drop-out right before the real drop (e.g. build peaks,
    // then 1–4 bars of sudden low-bass/silence fakeout, then Drop slams in).
    for b in window_start..drop_start {
        let prev = bars[b - 1];
        let curr = bars[b];
        let is_dip = prev.total >= 0.52
            && curr.low < 0.36
            && (prev.total - curr.total) >= 0.20;
        let is_false_hit = b + 2 <= drop_start
            && curr.low >= 0.58
            && curr.total >= 0.65
            && bars[b + 1].low < 0.38;
        if is_dip || is_false_hit {
            return Some(b);
        }
    }
    None
}

/// Finds the breakdown/buildup start before Drop 1.
fn find_break_before(
    bars: &[BarFeature],
    novelty: &[f32],
    first_bar: usize,
    drop_start: usize,
) -> Option<usize> {
    if drop_start < first_bar + 12 {
        return None;
    }
    let search_lo = first_bar + 4;
    let search_hi = drop_start.saturating_sub(4);
    if search_hi <= search_lo {
        return None;
    }

    // Prefer the start of a genuine low-energy breakdown valley before Drop 1.
    let mut best_bar = None;
    let mut best_score = 0.0_f32;
    for b in search_lo..=search_hi {
        let prev_low = mean_bar(&bars[b.saturating_sub(4)..b]).low;
        let next_low = mean_bar(&bars[b..(b + 4).min(drop_start)]).low;
        let low_drop = (prev_low - next_low).max(0.0);
        let score = low_drop * 1.8 + novelty[b] * 0.6;
        if low_drop >= 0.18 && score > best_score {
            best_score = score;
            best_bar = Some(b);
        }
    }
    if best_bar.is_some() {
        return best_bar;
    }

    // Otherwise, pick the strongest novelty boundary 8..24 bars before the drop.
    let ideal_lo = drop_start.saturating_sub(24).max(search_lo);
    let ideal_hi = drop_start.saturating_sub(8).max(ideal_lo).min(search_hi);
    (ideal_lo..=ideal_hi).max_by(|&a, &b| {
        novelty[a]
            .partial_cmp(&novelty[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

/// Finds where the bassline/kick enters during the intro.
fn find_bass_in(bars: &[BarFeature], first_bar: usize, limit_bar: usize) -> Option<usize> {
    if limit_bar < first_bar + 8 {
        return None;
    }
    let intro_low = mean_bar(&bars[first_bar..(first_bar + 4).min(limit_bar)]).low;
    for b in (first_bar + 4)..limit_bar.saturating_sub(2) {
        let prev_low = mean_bar(&bars[b.saturating_sub(4)..b]).low;
        let next_low = mean_bar(&bars[b..(b + 4).min(limit_bar)]).low;
        if next_low >= 0.58 && (next_low - prev_low) >= 0.20 && (next_low - intro_low) >= 0.18 {
            // The 4-bar windows trip before the bass lands: take the bar it jumps on.
            let hi = (b + 4).min(limit_bar.saturating_sub(1));
            return (b.max(first_bar + 1)..=hi).max_by(|&x, &y| {
                let jx = bars[x].low - bars[x - 1].low;
                let jy = bars[y].low - bars[y - 1].low;
                jx.partial_cmp(&jy).unwrap_or(std::cmp::Ordering::Equal).then(y.cmp(&x))
            });
        }
    }
    None
}

/// Finds the second-half switch-up (`Drop B` / `Drop 2B`) inside a drop.
fn find_drop_b(bars: &[BarFeature], novelty: &[f32], drop: DropRegion) -> Option<usize> {
    let len = drop.end_bar.saturating_sub(drop.start_bar);
    if len < 12 {
        return None;
    }
    let target = if len >= 24 {
        drop.start_bar + 16
    } else {
        drop.start_bar + 8
    };
    let lo = (target.saturating_sub(2)).max(drop.start_bar + 6);
    let hi = (target + 2).min(drop.end_bar.saturating_sub(4));
    if hi < lo || hi >= bars.len() {
        return None;
    }
    // Prefer the phrase-aligned bar with the clearest mid/high shift.
    (lo..=hi).max_by(|&a, &b| {
        let sa = novelty[a] + if (a - drop.start_bar) % 8 == 0 { 0.25 } else { 0.0 };
        let sb = novelty[b] + if (b - drop.start_bar) % 8 == 0 { 0.25 } else { 0.0 };
        sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
    })
}

/// Maps saved phrase timestamps onto their nearest bar indices in `bar_starts`.
fn map_phrases_to_bars(phrases: &[ArrangementPhrase], bar_starts: &[u32]) -> Vec<BarPhrase> {
    if phrases.is_empty() || bar_starts.is_empty() {
        return Vec::new();
    }
    let mut mapped: Vec<BarPhrase> = Vec::with_capacity(phrases.len());
    for p in phrases {
        let idx = bar_starts.partition_point(|&t| t <= p.time_ms);
        let bar = if idx == 0 {
            0
        } else if idx >= bar_starts.len() {
            bar_starts.len() - 1
        } else {
            let prev = bar_starts[idx - 1];
            let next = bar_starts[idx];
            if p.time_ms.saturating_sub(prev) <= next.saturating_sub(p.time_ms) {
                idx - 1
            } else {
                idx
            }
        };
        if mapped.last().is_some_and(|last| last.bar == bar && last.kind == p.kind) {
            continue;
        }
        mapped.push(BarPhrase { bar, kind: p.kind });
    }
    mapped.sort_by_key(|p| p.bar);
    mapped
}

/// Extracts contiguous `Chorus` phrase runs (merging consecutive `CHORUS` sub-phrases
/// into one `[start_bar, end_bar)` region).
fn chorus_runs_from_phrases(phrases: &[BarPhrase], last_audible: usize) -> Vec<DropRegion> {
    let mut runs = Vec::new();
    let mut i = 0;
    while i < phrases.len() {
        if phrases[i].kind != PhraseHintKind::Chorus {
            i += 1;
            continue;
        }
        let start_bar = phrases[i].bar;
        while i < phrases.len() && phrases[i].kind == PhraseHintKind::Chorus {
            i += 1;
        }
        let end_bar = phrases
            .get(i)
            .map_or(last_audible + 1, |next| next.bar)
            .min(last_audible + 1);
        if end_bar >= start_bar + 4 {
            runs.push(DropRegion { start_bar, end_bar });
        }
    }
    runs
}

/// Refines audio-detected drop regions using saved `PSSI` phrase hints:
/// - snaps near-miss drop starts (within ±3 bars) onto a fresh `Chorus` phrase line;
/// - recovers a missing second-half `Drop 2` (or replaces an intro-groove `Drop 1`)
///   when audio alone missed it and `PSSI` marks an energetic `Chorus` run.
fn refine_drops_with_phrases(
    bars: &[BarFeature],
    mut drops: Vec<DropRegion>,
    phrases: &[BarPhrase],
    first_bar: usize,
    last_audible: usize,
) -> Vec<DropRegion> {
    if phrases.is_empty() {
        return drops;
    }
    let chorus_runs = chorus_runs_from_phrases(phrases, last_audible);
    if chorus_runs.is_empty() {
        return drops;
    }

    // 1. Snap near-miss drop starts onto the nearest fresh Chorus start within ±3 bars.
    for d in &mut drops {
        if let Some(c) = chorus_runs
            .iter()
            .filter(|c| c.start_bar.abs_diff(d.start_bar) <= 3 && c.start_bar < bars.len())
            .min_by_key(|c| c.start_bar.abs_diff(d.start_bar))
        {
            if bars[c.start_bar].low >= 0.45 || bars[c.start_bar].total >= 0.55 {
                d.start_bar = c.start_bar;
                if d.end_bar <= d.start_bar + 4 {
                    d.end_bar = c.end_bar;
                }
            }
        }
    }

    let span = last_audible.saturating_sub(first_bar).max(1);
    let mid_bar = first_bar + span / 2;

    // 2. If audio still picked an early intro groove (<= first_bar + 20) as Drop 1,
    // check if PSSI has a real Chorus run later in the first half (preceded by Down/Up).
    if let Some(d1) = drops.first().copied() {
        if d1.start_bar <= first_bar + 20 && span >= 64 {
            let max_d1_start = drops
                .get(1)
                .map_or(mid_bar + 12, |d2| d2.start_bar.saturating_sub(12));
            if let Some(better) = chorus_runs
                .iter()
                .copied()
                .filter(|c| {
                    c.start_bar >= first_bar + 24
                        && c.start_bar < max_d1_start
                        && c.end_bar.saturating_sub(c.start_bar) >= 8
                        && mean_bar(&bars[c.start_bar..c.end_bar.min(bars.len())]).total >= 0.55
                })
                .max_by(|a, b| {
                    drop_score(bars, *a)
                        .partial_cmp(&drop_score(bars, *b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
            {
                drops[0] = better;
            }
        }
    }

    // 3. Recover drops from PSSI Chorus runs when audio found none, or missed
    // a second-half Drop 2 (only 1 drop or both drops in the first half).
    if drops.is_empty() {
        let mut usable: Vec<DropRegion> = chorus_runs
            .iter()
            .copied()
            .filter(|c| {
                c.end_bar.saturating_sub(c.start_bar) >= 8
                    && c.start_bar < bars.len()
                    && mean_bar(&bars[c.start_bar..c.end_bar.min(bars.len())]).total >= 0.45
            })
            .collect();
        if usable.len() > 2 {
            usable = select_balanced_drops(bars, &usable, first_bar, last_audible);
        }
        return usable;
    }

    let needs_back_drop = match drops.as_slice() {
        [d1] => d1.end_bar < first_bar + (span * 65) / 100,
        [_, d2, ..] => d2.start_bar < mid_bar,
        [] => false,
    };
    if needs_back_drop {
        let min_start = drops[0].end_bar.max(first_bar + (span * 45) / 100);
        let max_start = last_audible.saturating_sub(8);
        if let Some(d2) = chorus_runs
            .iter()
            .copied()
            .filter(|c| {
                c.start_bar >= min_start
                    && c.start_bar <= max_start
                    && c.end_bar.saturating_sub(c.start_bar) >= 8
                    && mean_bar(&bars[c.start_bar..c.end_bar.min(bars.len())]).total >= 0.45
            })
            .max_by(|a, b| {
                drop_score(bars, *a)
                    .partial_cmp(&drop_score(bars, *b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        {
            if drops.len() >= 2 {
                drops[1] = d2;
            } else {
                drops.push(d2);
            }
        }
    }

    drops.sort_by_key(|d| d.start_bar);
    drops.truncate(2);
    drops
}

/// Finds the start of Break 2 between Drop 1 and Drop 2, preferring a saved
/// `Down` phrase boundary when audio confirms reduced low-end energy there.
fn find_break_between_hybrid(
    bars: &[BarFeature],
    novelty: &[f32],
    phrases: &[BarPhrase],
    drop1: DropRegion,
    drop2_start: usize,
) -> Option<usize> {
    if drop2_start <= drop1.start_bar + 12 {
        return find_break_between(bars, novelty, drop1.end_bar, drop2_start);
    }

    // Fresh `Down` starts between Drop 1 and Drop 2 (skipping consecutive DOWNs).
    let mut best_down: Option<(usize, f32)> = None;
    let mut prev_down = false;
    for p in phrases {
        let is_down = p.kind == PhraseHintKind::Down;
        let fresh = is_down && !prev_down;
        prev_down = is_down;
        if !fresh {
            continue;
        }
        if p.bar >= drop1.start_bar + 12 && p.bar + 4 <= drop2_start && p.bar < bars.len() {
            let after_low = mean_bar(&bars[p.bar..(p.bar + 4).min(drop2_start)]).low;
            let before_low = mean_bar(&bars[p.bar.saturating_sub(4)..p.bar]).low;
            if after_low < 0.55 {
                // Favor the breakdown that follows a loud section and sits
                // near/after Drop 1's end (main breakdown before Drop 2).
                let drop_mag = (before_low - after_low).max(0.0);
                let closeness = if p.bar >= drop1.end_bar.saturating_sub(4) { 0.4 } else { 0.0 };
                let score = drop_mag + closeness + (1.0 - after_low) * 0.3;
                if best_down.is_none_or(|(_, s)| score > s) {
                    best_down = Some((p.bar, score));
                }
            }
        }
    }

    if let Some((bar, _)) = best_down {
        return Some(bar);
    }
    find_break_between(bars, novelty, drop1.end_bar, drop2_start)
}

/// Finds the start of Break 2 between Drop 1 and Drop 2.
fn find_break_between(
    bars: &[BarFeature],
    novelty: &[f32],
    drop1_end: usize,
    drop2_start: usize,
) -> Option<usize> {
    if drop2_start <= drop1_end + 4 {
        return None;
    }
    let lo = drop1_end.saturating_sub(2);
    let hi = (drop1_end + 6).min(drop2_start.saturating_sub(4));
    if hi < lo {
        return Some(drop1_end.min(drop2_start.saturating_sub(4)));
    }
    // Look for where low energy drops off after Drop 1.
    (lo..=hi).max_by(|&a, &b| {
        let drop_a = (bars[a.saturating_sub(1)].low - bars[a].low).max(0.0) + novelty[a] * 0.5;
        let drop_b = (bars[b.saturating_sub(1)].low - bars[b].low).max(0.0) + novelty[b] * 0.5;
        drop_a.partial_cmp(&drop_b).unwrap_or(std::cmp::Ordering::Equal)
    })
}

/// Hybrid `Bridge` + `Outro` helper when saved `PSSI` phrases contain an
/// `OUTRO` marker in the back portion of the track.
fn find_bridge_and_outro_from_phrases(
    bars: &[BarFeature],
    phrases: &[BarPhrase],
    first_bar: usize,
    last_audible: usize,
    last_drop: Option<DropRegion>,
) -> Option<(Option<usize>, usize)> {
    let span = last_audible.saturating_sub(first_bar);
    let min_outro = first_bar + (span * 55) / 100;
    let after_drop_start = last_drop.map_or(min_outro, |d| d.start_bar + 6);

    let pssi_outro = phrases
        .iter()
        .find(|p| {
            p.kind == PhraseHintKind::Outro
                && p.bar >= min_outro
                && p.bar >= after_drop_start
                && p.bar <= last_audible.saturating_sub(1)
        })
        .map(|p| p.bar)?;

    let bridge_lo = pssi_outro
        .saturating_sub(24)
        .max(last_drop.map_or(first_bar + 4, |d| d.start_bar + 8));
    let bridge_hi = pssi_outro.saturating_sub(4);

    let pssi_bridge = if bridge_lo <= bridge_hi {
        // Prefer an explicit `BRIDGE` tag; otherwise take the latest fresh
        // `DOWN` phrase right before `Outro`.
        let explicit = phrases
            .iter()
            .rev()
            .find(|p| p.kind == PhraseHintKind::Bridge && p.bar >= bridge_lo && p.bar <= bridge_hi)
            .map(|p| p.bar);
        explicit.or_else(|| {
            let mut latest_fresh_down = None;
            let mut prev_down = false;
            for p in phrases {
                let is_down = p.kind == PhraseHintKind::Down;
                let fresh = is_down && !prev_down;
                prev_down = is_down;
                if fresh && p.bar >= bridge_lo && p.bar <= bridge_hi {
                    latest_fresh_down = Some(p.bar);
                }
            }
            latest_fresh_down
        })
    } else {
        None
    };

    // If `PSSI` had no `BRIDGE`/`DOWN` right before `Outro`, still detect a
    // strong audio wind-down (e.g. Drop 2 ends 8..16 bars before Outro).
    let audio_bridge = if pssi_bridge.is_none() && bridge_lo <= bridge_hi {
        last_drop.and_then(|d| {
            let end_bar = d.end_bar;
            if end_bar >= bridge_lo && end_bar <= bridge_hi && pssi_outro.saturating_sub(end_bar) >= 6 {
                let prev = mean_bar(&bars[end_bar.saturating_sub(4)..end_bar]);
                let next = mean_bar(&bars[end_bar..pssi_outro.min(end_bar + 8)]);
                let drop_mag = (prev.total - next.total).max(0.0);
                let low_mag = (prev.low - next.low).max(0.0);
                (drop_mag >= 0.14 || low_mag >= 0.18).then_some(end_bar)
            } else {
                None
            }
        })
    } else {
        None
    };

    Some((pssi_bridge.or(audio_bridge), pssi_outro))
}

/// Finds the post-Drop-2 `Bridge` (right before `Outro`) and the `Outro`
/// mix-out cue point, combining saved `PSSI` phrase hints (`OUTRO`, `BRIDGE`,
/// `DOWN`) with audio energy transitions.
///
/// Many dance/club tracks step down twice at the end:
///   `Drop 2` → `Bridge` (8–16 bar wind-down / stripped groove) → `Outro` (final 8–16 bar mix-out).
/// Tracks that drop straight into a single flat outro get only `Outro`.
fn find_bridge_and_outro(
    bars: &[BarFeature],
    novelty: &[f32],
    phrases: &[BarPhrase],
    first_bar: usize,
    last_audible: usize,
    last_drop: Option<DropRegion>,
    phrase_anchor: usize,
) -> (Option<usize>, Option<usize>) {
    if last_audible <= first_bar + 8 {
        return (None, None);
    }

    if let Some((bridge, outro)) =
        find_bridge_and_outro_from_phrases(bars, phrases, first_bar, last_audible, last_drop)
    {
        return (bridge, Some(outro));
    }

    let span = last_audible.saturating_sub(first_bar);
    let mut tail_start = last_drop.map_or(first_bar + (span * 3) / 4, |d| d.end_bar);

    // Kick-only outro: when Drop 2 kept a loud bassline all the way to the end,
    // scan back up to 32 bars for where mids/highs (melody/vocals) strip away.
    if last_audible.saturating_sub(tail_start) < 6 {
        let min_scan = last_drop
            .map_or(first_bar + (span * 2) / 3, |d| d.start_bar + 12)
            .max(last_audible.saturating_sub(32));
        let max_scan = last_audible.saturating_sub(6);
        if min_scan < max_scan {
            let mut best_kick_outro = None;
            let mut best_score = 0.0_f32;
            for b in min_scan..=max_scan {
                let prev = mean_bar(&bars[b.saturating_sub(4)..b]);
                let after = mean_bar(&bars[b..=last_audible]);
                let mid_drop = (prev.mid - after.mid).max(0.0);
                let high_drop = (prev.high - after.high).max(0.0);
                if mid_drop >= 0.14 || (mid_drop + high_drop) >= 0.24 {
                    let phrase_bonus = phrase_alignment_bonus(b, phrase_anchor);
                    let score = mid_drop * 1.3 + high_drop * 0.7 + novelty[b] * 0.4 + phrase_bonus;
                    if score > best_score {
                        best_score = score;
                        best_kick_outro = Some(b);
                    }
                }
            }
            if let Some(found) = best_kick_outro {
                tail_start = found;
            }
        }
    }

    let outro_hi = last_audible.saturating_sub(3);
    if tail_start >= outro_hi {
        return (None, Some(last_audible.saturating_sub(8).max(first_bar + 4)));
    }

    // First step-down right after the last drop.
    let first_lo = tail_start.saturating_sub(1).max(first_bar + 4);
    let first_hi = (tail_start + 6).min(outro_hi);
    let step1 = (first_lo..=first_hi)
        .max_by(|&a, &b| {
            let sa = step_down_score(bars, novelty, a, last_audible, phrase_anchor);
            let sb = step_down_score(bars, novelty, b, last_audible, phrase_anchor);
            sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(tail_start);

    // Look for a second step-down 6..24 bars after `step1` (and near the end of
    // the track) that separates a `Bridge` wind-down from the final `Outro`.
    let tail_span = last_audible.saturating_sub(step1);
    if tail_span >= 14 {
        let second_lo = (step1 + 6).max(last_audible.saturating_sub(24));
        let second_hi = (step1 + 24).min(outro_hi);
        if second_lo <= second_hi {
            let mut best_second: Option<(usize, f32)> = None;
            for b in second_lo..=second_hi {
                let prev = mean_bar(&bars[b.saturating_sub(4)..b]);
                let next_end = (b + 8).min(last_audible + 1);
                let next = mean_bar(&bars[b..next_end]);
                let low_drop = (prev.low - next.low).max(0.0);
                let mid_drop = (prev.mid - next.mid).max(0.0);
                let total_drop = (prev.total - next.total).max(0.0);
                let meaningful = low_drop >= 0.14 || mid_drop >= 0.12 || total_drop >= 0.12;
                if meaningful {
                    let score = total_drop * 1.2
                        + low_drop * 0.9
                        + mid_drop * 0.8
                        + novelty[b] * 0.35
                        + phrase_alignment_bonus(b, phrase_anchor);
                    if best_second.is_none_or(|(_, s)| score > s) {
                        best_second = Some((b, score));
                    }
                }
            }
            if let Some((outro, _)) = best_second {
                // Keep Bridge 6..24 bars right before Outro; if step1 was much
                // earlier (e.g. a long post-drop cooldown), pick the clearest
                // step-down/transition inside `outro - 20 ..= outro - 6`.
                let bridge = if outro.saturating_sub(step1) <= 24 {
                    step1
                } else {
                    let br_lo = outro.saturating_sub(20).max(step1);
                    let br_hi = outro.saturating_sub(6).max(br_lo);
                    (br_lo..=br_hi)
                        .max_by(|&a, &b| {
                            let sa = step_down_score(bars, novelty, a, outro, phrase_anchor);
                            let sb = step_down_score(bars, novelty, b, outro, phrase_anchor);
                            sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .unwrap_or(outro.saturating_sub(8))
                };
                return (Some(bridge), Some(outro));
            }
        }
    }

    // Single-step tail: no separate Bridge before Outro.
    // If `step1` landed very early (> 32 bars from the end), look for a later
    // clear outro drop near the end of the track.
    if last_audible.saturating_sub(step1) > 32 {
        let late_lo = last_audible.saturating_sub(24).max(step1 + 6);
        if late_lo <= outro_hi {
            if let Some(late_outro) = (late_lo..=outro_hi).max_by(|&a, &b| {
                let sa = step_down_score(bars, novelty, a, last_audible, phrase_anchor);
                let sb = step_down_score(bars, novelty, b, last_audible, phrase_anchor);
                sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
            }) {
                let br_lo = late_outro.saturating_sub(16).max(step1);
                let br_hi = late_outro.saturating_sub(6).max(br_lo);
                let bridge = (br_lo..=br_hi)
                    .max_by(|&a, &b| {
                        let sa = novelty[a] + phrase_alignment_bonus(a, phrase_anchor);
                        let sb = novelty[b] + phrase_alignment_bonus(b, phrase_anchor);
                        sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .unwrap_or(br_lo);
                return (Some(bridge), Some(late_outro));
            }
        }
    }

    (None, Some(step1))
}

fn step_down_score(
    bars: &[BarFeature],
    novelty: &[f32],
    bar: usize,
    limit: usize,
    phrase_anchor: usize,
) -> f32 {
    let prev = bars[bar.saturating_sub(1)];
    let curr = bars[bar];
    let prev4 = mean_bar(&bars[bar.saturating_sub(4)..bar]);
    let next4 = mean_bar(&bars[bar..(bar + 4).min(limit + 1)]);
    let edge = (prev.total - curr.total).max(0.0) + 0.5 * (prev.low - curr.low).max(0.0);
    let sustained = (prev4.total - next4.total).max(0.0) + 0.4 * (prev4.mid - next4.mid).max(0.0);
    edge + sustained * 0.6 + novelty[bar] * 0.4 + phrase_alignment_bonus(bar, phrase_anchor)
}

fn phrase_alignment_bonus(bar: usize, anchor: usize) -> f32 {
    let dist = bar.abs_diff(anchor);
    if dist % 8 == 0 {
        0.22
    } else if dist % 4 == 0 {
        0.10
    } else {
        0.0
    }
}

/// Removes overlapping candidates while allowing `Fake` cues to sit 1–3 bars
/// before a Drop.
fn deduplicate_candidates(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.bar.cmp(&b.bar)));
    let mut kept: Vec<Candidate> = Vec::new();
    for cand in candidates {
        let clashes = kept.iter().any(|k| {
            let dist = k.bar.abs_diff(cand.bar);
            let min_gap = if cand.tight_before_drop || k.tight_before_drop {
                1
            } else {
                3
            };
            dist < min_gap || k.position_ms == cand.position_ms
        });
        if !clashes {
            kept.push(cand);
        }
    }
    kept.sort_by_key(|c| c.bar);
    kept
}

/// Fill sparse halves before trimming crowded ones. Keep the original landmarks
/// if the other half has no suitable phrase with enough space around it.
fn balance_cues(
    selected: &mut Vec<Candidate>,
    bars: &[BarFeature],
    novelty: &[f32],
    midpoint_ms: u32,
    last_audible: usize,
    first_drop: Option<DropRegion>,
    second_drop: Option<DropRegion>,
) {
    let anchor = first_drop.map_or(selected[0].bar, |d| d.start_bar);
    let target = TARGET_CUES / 2;
    loop {
        selected.sort_by_key(|c| c.bar);
        let early = selected.partition_point(|c| c.position_ms < midpoint_ms);
        let late = selected.len() - early;
        if early >= target && late >= target {
            break;
        }

        // Prefer the largest gap in an underfilled half. A gap can straddle
        // halfway, so check the actual downbeat, not the gap's midpoint.
        let mut best = None;
        let mut best_rank = (false, 0, f32::NEG_INFINITY);
        for (i, cue) in selected.iter().enumerate() {
            let a = cue.bar;
            let next = selected.get(i + 1);
            let b = next.map_or(last_audible.saturating_sub(2), |c| c.bar);
            let span = b.saturating_sub(a);
            let min_span = if next.is_some() { 6 } else { 8 };
            if span < min_span {
                continue;
            }
            let mid = a + span / 2;
            for bar in a + 3..=b - 3 {
                let count = if bars[bar].start_ms < midpoint_ms { early } else { late };
                let alignment = phrase_alignment_bonus(bar, anchor);
                // Only displace a detected cue for a phrase line, a saved
                // phrase hint or a change at least as strong as that hint.
                let musical = alignment > 0.0 || novelty[bar] >= PHRASE_HINT_BONUS;
                if selected.len() >= TARGET_CUES && (count >= target || !musical) {
                    continue;
                }
                let distance = bar.abs_diff(mid) as f32 / span as f32;
                let score = novelty[bar] + alignment - distance * 0.4;
                let rank = (count < target, span, score);
                if rank > best_rank {
                    best_rank = rank;
                    best = Some(bar);
                }
            }
        }
        let Some(bar) = best else { break };
        let (label, color_index) = label_for_gap_bar(bar, bars, selected, first_drop, second_drop, last_audible);
        selected.push(Candidate {
            bar,
            position_ms: bars[bar].start_ms,
            label,
            color_index,
            priority: 50,
            tight_before_drop: false,
        });
    }

    // Trim only halves over budget, preserving time order.
    while selected.len() > TARGET_CUES {
        let early = selected.partition_point(|c| c.position_ms < midpoint_ms);
        let crowded = if early > target { 0..early } else { early..selected.len() };
        let Some(index) = crowded.min_by_key(|&i| selected[i].priority) else { break };
        selected.remove(index);
    }
}

fn label_for_gap_bar(
    bar: usize,
    bars: &[BarFeature],
    existing: &[Candidate],
    first_drop: Option<DropRegion>,
    second_drop: Option<DropRegion>,
    last_audible: usize,
) -> (String, u8) {
    let has = |name: &str| existing.iter().any(|c| c.label.eq_ignore_ascii_case(name));

    if let Some(d1) = first_drop {
        if bar < d1.start_bar {
            if !has("Bass") && bars[bar].low >= 0.55 {
                return ("Bass".into(), COLOR_BASS);
            }
            if !has("Break") && bar > d1.start_bar / 2 {
                return ("Break".into(), COLOR_BREAK);
            }
            if !has("Build") && d1.start_bar.saturating_sub(bar) <= 12 {
                return ("Build".into(), COLOR_BUILD);
            }
            if !has("Intro B") {
                return ("Intro B".into(), COLOR_INTRO);
            }
        }
        if bar >= d1.start_bar && bar < d1.end_bar {
            if !has("Drop B") {
                return ("Drop B".into(), COLOR_DROP_B);
            }
            return ("Drop C".into(), COLOR_DROP_B);
        }
    }

    if let Some(d2) = second_drop {
        if let Some(d1) = first_drop {
            if bar >= d1.end_bar && bar < d2.start_bar {
                if !has("Break 2") {
                    return ("Break 2".into(), COLOR_BREAK);
                }
                if !has("Build 2") && d2.start_bar.saturating_sub(bar) <= 10 {
                    return ("Build 2".into(), COLOR_BUILD);
                }
                return ("Section".into(), COLOR_BREAK);
            }
        }
        if bar >= d2.start_bar && bar < d2.end_bar {
            if !has("Drop 2B") {
                return ("Drop 2B".into(), COLOR_DROP_B);
            }
            return ("Drop 2C".into(), COLOR_DROP_B);
        }
        if bar >= d2.end_bar {
            let outro_bar = existing.iter().find(|c| c.label.eq_ignore_ascii_case("Outro")).map(|c| c.bar);
            if !has("Bridge") && outro_bar.is_some_and(|o| bar < o) {
                return ("Bridge".into(), COLOR_BRIDGE);
            }
        }
    }

    let frac = bar as f32 / last_audible.max(1) as f32;
    if frac >= 0.78 {
        let outro_bar = existing.iter().find(|c| c.label.eq_ignore_ascii_case("Outro")).map(|c| c.bar);
        if !has("Bridge") && outro_bar.is_some_and(|o| bar < o) {
            return ("Bridge".into(), COLOR_BRIDGE);
        }
        if !has("Outro") {
            return ("Outro".into(), COLOR_OUTRO);
        }
        if !has("Outro B") {
            return ("Outro B".into(), COLOR_OUTRO);
        }
    }
    if !has("Bridge") && (0.70..0.92).contains(&frac) {
        return ("Bridge".into(), COLOR_BRIDGE);
    }
    if !has("Bass") && frac < 0.35 {
        return ("Bass".into(), COLOR_BASS);
    }
    if !has("Break") && frac < 0.55 {
        return ("Break".into(), COLOR_BREAK);
    }
    if !has("Drop") && (0.25..0.65).contains(&frac) {
        return ("Drop".into(), COLOR_DROP);
    }
    if !has("Drop 2") && (0.55..0.88).contains(&frac) {
        return ("Drop 2".into(), COLOR_DROP);
    }
    if !has("Build") {
        return ("Build".into(), COLOR_BUILD);
    }
    ("Section".into(), COLOR_BRIDGE)
}

fn fallback_short_track(bars: &[BarFeature]) -> Vec<ArrangementCue> {
    let labels = [
        ("Intro", COLOR_INTRO),
        ("Bass", COLOR_BASS),
        ("Break", COLOR_BREAK),
        ("Drop", COLOR_DROP),
        ("Drop B", COLOR_DROP_B),
        ("Break 2", COLOR_BREAK),
        ("Drop 2", COLOR_DROP),
        ("Outro", COLOR_OUTRO),
    ];
    bars.iter()
        .take(TARGET_CUES)
        .enumerate()
        .map(|(i, b)| {
            let (label, color_index) = labels[i.min(labels.len() - 1)];
            ArrangementCue {
                position_ms: b.start_ms,
                label: label.into(),
                color_index,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a synthetic 128-bar EDM track at 128 BPM (each bar = 1875 ms):
    /// - Bars  0..8:   Intro (percussive, low bass)
    /// - Bars  8..24:  Bass enters (groove)
    /// - Bars 24..36:  Break (low bass drops, mids rise)
    /// - Bars 36..38:  Fake (sudden 2-bar dip/fakeout)
    /// - Bars 38..62:  Drop (24 bars, Drop B switch-up at bar 54)
    /// - Bars 62..80:  Break 2 (low bass drops)
    /// - Bars 80..104: Drop 2 (24 bars, Drop 2B at bar 96)
    /// - Bars 104..128: Outro (energy steps down)
    fn synthetic_edm_track() -> (Vec<BandFrame>, Vec<ArrangementBeat>, u32) {
        let bar_ms = 1_875_u32;
        let total_bars = 128_u32;
        let duration_ms = total_bars * bar_ms;
        let mut beats = Vec::new();
        for bar in 0..total_bars {
            for b in 0..4_u32 {
                beats.push(ArrangementBeat {
                    beat_number: (b + 1) as u16,
                    time_ms: bar * bar_ms + (b * bar_ms) / 4,
                });
            }
        }
        // 4 frames per bar (512 frames total).
        let mut frames = Vec::with_capacity((total_bars * 4) as usize);
        for bar in 0..total_bars {
            let f = match bar {
                0..8 => BandFrame { low: 0.25, mid: 0.30, high: 0.45 },
                8..24 => BandFrame { low: 0.68, mid: 0.45, high: 0.55 },
                24..36 => BandFrame { low: 0.18, mid: 0.70, high: 0.65 },
                36..38 => BandFrame { low: 0.12, mid: 0.20, high: 0.15 }, // Fakeout dip
                38..54 => BandFrame { low: 0.96, mid: 0.85, high: 0.82 }, // Drop
                54..62 => BandFrame { low: 0.95, mid: 0.98, high: 0.95 }, // Drop B
                62..80 => BandFrame { low: 0.20, mid: 0.65, high: 0.50 }, // Break 2
                80..96 => BandFrame { low: 0.97, mid: 0.88, high: 0.84 }, // Drop 2
                96..104 => BandFrame { low: 0.96, mid: 0.99, high: 0.96 }, // Drop 2B
                _ => BandFrame { low: 0.35, mid: 0.25, high: 0.30 },       // Outro
            };
            for _ in 0..4 {
                frames.push(f);
            }
        }
        (frames, beats, duration_ms)
    }

    #[test]
    fn detects_eight_arrangement_cues_with_drops_breaks_fake_and_outro() {
        let (frames, beats, duration_ms) = synthetic_edm_track();
        let cues = detect_arrangement_cues(&frames, &beats, duration_ms, 12_800);

        assert_eq!(cues.len(), 8, "should always produce 8 cues for pads A–H: {cues:?}");
        assert_eq!(cues.partition_point(|c| c.position_ms < duration_ms / 2), 4, "{cues:?}");

        // Strictly increasing and all snapped to bar downbeats (multiples of 1875 ms).
        for pair in cues.windows(2) {
            assert!(pair[0].position_ms < pair[1].position_ms, "cues must be strictly ascending: {cues:?}");
        }
        for cue in &cues {
            assert_eq!(cue.position_ms % 1_875, 0, "cue should snap to a downbeat: {cue:?}");
            assert!(cue.position_ms < duration_ms);
        }

        let labels: Vec<&str> = cues.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels[0], "Intro");
        assert!(labels.contains(&"Drop"), "expected Drop in {labels:?}");
        assert!(labels.contains(&"Break 2"), "expected Break 2 in {labels:?}");
        assert!(labels.contains(&"Drop 2"), "expected Drop 2 in {labels:?}");
        assert!(labels.contains(&"Drop 2B"), "expected the later switch-up in {labels:?}");
        assert!(labels.contains(&"Outro"), "expected Outro in {labels:?}");
        assert!(
            labels.contains(&"Fake") || labels.contains(&"Break") || labels.contains(&"Bass"),
            "expected pre-drop arrangement landmark in {labels:?}"
        );
    }

    #[test]
    fn keeps_musical_cues_when_the_second_half_is_silent() {
        let (mut frames, _, duration_ms) = synthetic_edm_track();
        frames.resize(frames.len() * 2, BandFrame::default());
        let cues = detect_arrangement_cues(&frames, &grid_for_bars(256, 1_875), duration_ms * 2, 12_800);
        assert_eq!(cues.len(), 8, "{cues:?}");
        assert!(cues.iter().all(|c| c.position_ms < duration_ms), "{cues:?}");
    }

    /// 16 bars of kick-free pad, then 16 bars with a 50 Hz bass, at 125 BPM
    /// (1,920 ms bars): the measured bass must step up on bar 16 exactly.
    #[test]
    fn audio_bands_put_a_bass_entry_on_the_exact_bar() {
        let rate = 44_100_u32;
        let bar_samples = (rate as usize * 1_920) / 1_000;
        let mut bands = AudioBands::new(rate);
        let samples: Vec<f32> = (0..bar_samples * 32)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let pad = 0.2 * (t * 2.0 * std::f32::consts::PI * 880.0).sin();
                let bass = if i >= bar_samples * 16 { 0.6 * (t * 2.0 * std::f32::consts::PI * 50.0).sin() } else { 0.0 };
                pad + bass
            })
            .collect();
        for chunk in samples.chunks(4_096) {
            bands.push(chunk);
        }
        let (frames, duration_ms) = bands.finish();
        assert_eq!(duration_ms, 32 * 1_920);
        let starts: Vec<u32> = (0..32).map(|b| b * 1_920).collect();
        let bars = extract_bar_features(&frames, &starts, duration_ms);
        let first_loud = bars.iter().position(|b| b.low > 0.5);
        assert_eq!(first_loud, Some(16), "bass enters on bar 16: {:?}", bars.iter().map(|b| b.low).collect::<Vec<_>>());
        assert!(bars[15].low < 0.1, "and the bar before it has none");
    }

    /// The low end is cut for the last 2 bars of the intro and the last
    /// bar of the first drop: the breaks still go on the phrase lines.
    #[test]
    fn breaks_land_on_the_phrase_after_a_low_end_cut() {
        let bar_ms = 1_875_u32;
        let total_bars = 144_u32;
        let beats: Vec<ArrangementBeat> = (0..total_bars * 4)
            .map(|i| ArrangementBeat { beat_number: (i % 4 + 1) as u16, time_ms: i * bar_ms / 4 })
            .collect();
        let groove = BandFrame { low: 0.70, mid: 0.45, high: 0.50 };
        let cut = BandFrame { low: 0.10, mid: 0.45, high: 0.50 };
        let breakdown = BandFrame { low: 0.15, mid: 0.70, high: 0.60 };
        let drop = BandFrame { low: 0.97, mid: 0.90, high: 0.85 };
        let frames: Vec<BandFrame> = (0..total_bars)
            .flat_map(|bar| {
                let f = match bar {
                    0..8 => BandFrame { low: 0.20, mid: 0.30, high: 0.40 },
                    8..30 => groove,
                    // A 2-bar cut at the end of the intro, a 1-bar one at the end of the drop.
                    30..32 | 79..80 => cut,
                    32..48 | 80..96 => breakdown,
                    48..79 | 96..128 => drop,
                    _ => BandFrame { low: 0.35, mid: 0.20, high: 0.25 },
                };
                [f; 4]
            })
            .collect();
        let cues = detect_arrangement_cues(&frames, &beats, total_bars * bar_ms, 12_800);
        let bar_of = |label: &str| cues.iter().find(|c| c.label == label).map(|c| c.position_ms / bar_ms);
        assert_eq!(bar_of("Break"), Some(32), "{cues:?}");
        assert_eq!(bar_of("Drop"), Some(48), "{cues:?}");
        assert_eq!(bar_of("Break 2"), Some(80), "{cues:?}");
        assert_eq!(bar_of("Drop 2"), Some(96), "{cues:?}");
    }

    /// Audio from 0 ms but rekordbox's grid starting a bar in: the Intro still
    /// goes on the first sound. A pickup on beat 4 puts it on the next downbeat.
    #[test]
    fn intro_sits_on_the_first_sound() {
        let (frames, _, duration_ms) = synthetic_edm_track();
        let bar_ms = 1_875_u32;
        let late_grid: Vec<ArrangementBeat> = (4..duration_ms / bar_ms * 4)
            .map(|i| ArrangementBeat { beat_number: (i % 4 + 1) as u16, time_ms: i * bar_ms / 4 })
            .collect();
        let cues = detect_arrangement_cues(&frames, &late_grid, duration_ms, 12_800);
        assert_eq!(cues[0].label, "Intro");
        assert_eq!(cues[0].position_ms, 0, "{cues:?}");

        let mut pickup = frames.clone();
        let per_bar = frames.len() / (duration_ms / bar_ms) as usize;
        // Silent first bar except its last beat.
        pickup[..per_bar * 3 / 4].fill(BandFrame::default());
        let full_grid: Vec<ArrangementBeat> =
            (0..duration_ms / bar_ms * 4).map(|i| ArrangementBeat { beat_number: (i % 4 + 1) as u16, time_ms: i * bar_ms / 4 }).collect();
        let cues = detect_arrangement_cues(&pickup, &full_grid, duration_ms, 12_800);
        assert_eq!(cues[0].position_ms, bar_ms, "{cues:?}");
    }

    #[test]
    fn works_without_beat_grid_or_waveform_using_bpm_fallback() {
        let cues = detect_arrangement_cues(&[], &[], 210_000, 12_400);
        assert_eq!(cues.len(), 8);
        for pair in cues.windows(2) {
            assert!(pair[0].position_ms < pair[1].position_ms);
        }
    }

    #[test]
    fn handles_flat_energy_track_and_still_returns_eight_cues() {
        let frames = vec![BandFrame { low: 0.7, mid: 0.7, high: 0.7 }; 400];
        let cues = detect_arrangement_cues(&frames, &[], 240_000, 12_800);
        assert_eq!(cues.len(), 8);
        assert_eq!(cues.partition_point(|c| c.position_ms < 120_000), 4, "{cues:?}");
        assert_eq!(cues[0].label, "Intro");
    }

    fn grid_for_bars(total_bars: u32, bar_ms: u32) -> Vec<ArrangementBeat> {
        (0..total_bars * 4)
            .map(|i| ArrangementBeat {
                beat_number: (i % 4 + 1) as u16,
                time_ms: i * bar_ms / 4,
            })
            .collect()
    }

    /// Extended club track with a loud intro bass groove (bars 16..32), a
    /// mid-drop 8-bar switchup inside Drop 1, Drop 2 at 120, Bridge at 160,
    /// and Outro at 168: intro bass must not hijack Drop 1, and Bridge must
    /// sit right before Outro.
    #[test]
    fn intro_bass_groove_does_not_hijack_drops_and_bridge_precedes_outro() {
        let bar_ms = 1_875_u32;
        let total_bars = 176_u32;
        let beats = grid_for_bars(total_bars, bar_ms);
        let frames: Vec<BandFrame> = (0..total_bars)
            .flat_map(|bar| {
                let f = match bar {
                    0..16 => BandFrame { low: 0.12, mid: 0.25, high: 0.35 },
                    16..32 => BandFrame { low: 0.92, mid: 0.55, high: 0.45 }, // Intro bass groove
                    32..48 => BandFrame { low: 0.15, mid: 0.55, high: 0.40 }, // Break 1
                    48..64 => BandFrame { low: 0.96, mid: 0.88, high: 0.82 }, // Drop 1A
                    64..72 => BandFrame { low: 0.18, mid: 0.80, high: 0.65 }, // 8-bar mid-drop dip
                    72..88 => BandFrame { low: 0.95, mid: 0.86, high: 0.80 }, // Drop 1B
                    88..120 => BandFrame { low: 0.16, mid: 0.65, high: 0.50 }, // Break 2
                    120..160 => BandFrame { low: 0.97, mid: 0.90, high: 0.84 }, // Drop 2
                    160..168 => BandFrame { low: 0.65, mid: 0.45, high: 0.55 }, // Bridge
                    _ => BandFrame { low: 0.12, mid: 0.30, high: 0.40 },        // Outro
                };
                [f; 4]
            })
            .collect();

        let cues = detect_arrangement_cues(&frames, &beats, total_bars * bar_ms, 12_800);
        let bar_of = |label: &str| cues.iter().find(|c| c.label == label).map(|c| c.position_ms / bar_ms);
        assert_eq!(cues.len(), 8, "{cues:?}");
        assert_eq!(bar_of("Intro"), Some(0), "{cues:?}");
        assert_eq!(bar_of("Drop"), Some(48), "{cues:?}");
        assert_eq!(bar_of("Break 2"), Some(88), "{cues:?}");
        assert_eq!(cues[4].label, "Break 2", "the midpoint starts the second half");
        assert_eq!(bar_of("Drop 2"), Some(120), "{cues:?}");
        assert_eq!(bar_of("Bridge"), Some(160), "{cues:?}");
        assert_eq!(bar_of("Outro"), Some(168), "{cues:?}");
    }

    /// Three-drop club track (drops at 32, 56, 80, Bridge at 96, Outro at 104):
    /// Drop 2 must cover the back half (bar 80) instead of collapsing into bar 56.
    #[test]
    fn three_drop_track_places_drop_two_bridge_and_outro_in_second_half() {
        let bar_ms = 1_920_u32;
        let total_bars = 112_u32;
        let beats = grid_for_bars(total_bars, bar_ms);
        let frames: Vec<BandFrame> = (0..total_bars)
            .flat_map(|bar| {
                let f = match bar {
                    0..8 => BandFrame { low: 0.12, mid: 0.30, high: 0.30 },
                    8..16 => BandFrame { low: 0.85, mid: 0.48, high: 0.35 },
                    16..32 => BandFrame { low: 0.08, mid: 0.62, high: 0.65 },
                    32..48 => BandFrame { low: 0.96, mid: 0.88, high: 0.80 }, // Drop 1
                    48..56 => BandFrame { low: 0.20, mid: 0.72, high: 0.65 },
                    56..72 => BandFrame { low: 0.95, mid: 0.86, high: 0.78 }, // Mid drop
                    72..80 => BandFrame { low: 0.20, mid: 0.75, high: 0.70 }, // Break 2
                    80..96 => BandFrame { low: 0.94, mid: 0.88, high: 0.82 }, // Drop 2
                    96..104 => BandFrame { low: 0.56, mid: 0.52, high: 0.50 }, // Bridge
                    _ => BandFrame { low: 0.48, mid: 0.30, high: 0.25 },       // Outro
                };
                [f; 4]
            })
            .collect();

        let cues = detect_arrangement_cues(&frames, &beats, total_bars * bar_ms, 12_500);
        let bar_of = |label: &str| cues.iter().find(|c| c.label == label).map(|c| c.position_ms / bar_ms);
        assert_eq!(cues.len(), 8, "{cues:?}");
        assert_eq!(bar_of("Drop"), Some(32), "{cues:?}");
        assert_eq!(bar_of("Drop 2"), Some(80), "{cues:?}");
        assert_eq!(bar_of("Bridge"), Some(96), "{cues:?}");
        assert_eq!(bar_of("Outro"), Some(104), "{cues:?}");
    }

    /// Track where Drop 2 is noticeably softer than Drop 1 still recovers Drop 2
    /// and a kick-only Outro where mids/highs strip away while bass continues.
    #[test]
    fn recovers_softer_drop_two_and_kick_only_outro() {
        let bar_ms = 1_875_u32;
        let total_bars = 128_u32;
        let beats = grid_for_bars(total_bars, bar_ms);
        let frames: Vec<BandFrame> = (0..total_bars)
            .flat_map(|bar| {
                let f = match bar {
                    0..16 => BandFrame { low: 0.20, mid: 0.25, high: 0.35 },
                    16..32 => BandFrame { low: 0.14, mid: 0.55, high: 0.50 },
                    32..64 => BandFrame { low: 0.98, mid: 0.95, high: 0.90 }, // Loud Drop 1
                    64..80 => BandFrame { low: 0.15, mid: 0.50, high: 0.45 }, // Break 2
                    80..112 => BandFrame { low: 0.62, mid: 0.72, high: 0.70 }, // Softer Drop 2
                    _ => BandFrame { low: 0.60, mid: 0.22, high: 0.25 },       // Kick-only Outro
                };
                [f; 4]
            })
            .collect();

        let cues = detect_arrangement_cues(&frames, &beats, total_bars * bar_ms, 12_800);
        let bar_of = |label: &str| cues.iter().find(|c| c.label == label).map(|c| c.position_ms / bar_ms);
        assert_eq!(cues.len(), 8, "{cues:?}");
        assert_eq!(bar_of("Drop"), Some(32), "{cues:?}");
        assert_eq!(bar_of("Drop 2"), Some(80), "{cues:?}");
        assert_eq!(bar_of("Outro"), Some(112), "{cues:?}");
    }

    /// Hybrid mode uses saved `PSSI` phrase hints to separate `Bridge` (`DOWN`)
    /// from `Outro` (`OUTRO`) even when the audio tail steps down gently, and
    /// snaps `Drop 2` onto its `CHORUS` start.
    #[test]
    fn hybrid_phrases_anchor_bridge_and_outro_and_snap_drop_two() {
        let bar_ms = 1_875_u32;
        let total_bars = 168_u32;
        let beats = grid_for_bars(total_bars, bar_ms);
        let frames: Vec<BandFrame> = (0..total_bars)
            .flat_map(|bar| {
                let f = match bar {
                    0..16 => BandFrame { low: 0.15, mid: 0.25, high: 0.30 },
                    16..32 => BandFrame { low: 0.72, mid: 0.45, high: 0.45 },
                    32..48 => BandFrame { low: 0.15, mid: 0.60, high: 0.50 },
                    48..80 => BandFrame { low: 0.96, mid: 0.88, high: 0.82 },
                    80..111 => BandFrame { low: 0.15, mid: 0.62, high: 0.50 },
                    111 => BandFrame { low: 0.80, mid: 0.72, high: 0.68 }, // 1-bar early bass pickup
                    112..144 => BandFrame { low: 0.95, mid: 0.88, high: 0.82 },
                    // Gentle, nearly flat tail from 144..168 where audio alone sees one step-down.
                    144..152 => BandFrame { low: 0.25, mid: 0.35, high: 0.35 },
                    _ => BandFrame { low: 0.22, mid: 0.30, high: 0.30 },
                };
                [f; 4]
            })
            .collect();

        let phrases = vec![
            ArrangementPhrase { time_ms: 0, kind: PhraseHintKind::Intro },
            ArrangementPhrase { time_ms: 32 * bar_ms, kind: PhraseHintKind::Down },
            ArrangementPhrase { time_ms: 48 * bar_ms, kind: PhraseHintKind::Chorus },
            ArrangementPhrase { time_ms: 80 * bar_ms, kind: PhraseHintKind::Down },
            ArrangementPhrase { time_ms: 112 * bar_ms, kind: PhraseHintKind::Chorus },
            ArrangementPhrase { time_ms: 144 * bar_ms, kind: PhraseHintKind::Down },
            ArrangementPhrase { time_ms: 152 * bar_ms, kind: PhraseHintKind::Outro },
        ];

        let cues = detect_arrangement_cues_with_phrases(&frames, &beats, &phrases, total_bars * bar_ms, 12_800);
        let bar_of = |label: &str| cues.iter().find(|c| c.label == label).map(|c| c.position_ms / bar_ms);
        assert_eq!(cues.len(), 8, "{cues:?}");
        assert_eq!(bar_of("Drop"), Some(48), "{cues:?}");
        assert_eq!(bar_of("Break 2"), Some(80), "{cues:?}");
        assert_eq!(bar_of("Drop 2"), Some(112), "{cues:?}");
        assert_eq!(cues.partition_point(|c| c.position_ms < total_bars * bar_ms / 2), 4, "{cues:?}");
        assert_eq!(bar_of("Bridge"), Some(144), "{cues:?}");
        assert_eq!(bar_of("Outro"), Some(152), "{cues:?}");
    }

    /// Hybrid mode recovers a low-bass vocal Drop 2 + Bridge + Outro from `PSSI`
    /// when audio alone only detects Drop 1.
    #[test]
    fn hybrid_phrases_recover_low_bass_drop_two_and_explicit_bridge() {
        let bar_ms = 1_875_u32;
        let total_bars = 128_u32;
        let beats = grid_for_bars(total_bars, bar_ms);
        let frames: Vec<BandFrame> = (0..total_bars)
            .flat_map(|bar| {
                let f = match bar {
                    0..16 => BandFrame { low: 0.15, mid: 0.25, high: 0.30 },
                    16..32 => BandFrame { low: 0.15, mid: 0.55, high: 0.50 },
                    32..56 => BandFrame { low: 0.98, mid: 0.90, high: 0.85 }, // Loud Drop 1
                    56..72 => BandFrame { low: 0.15, mid: 0.45, high: 0.40 }, // Break 2
                    72..96 => BandFrame { low: 0.40, mid: 0.80, high: 0.78 }, // Vocal/melodic Drop 2
                    96..112 => BandFrame { low: 0.22, mid: 0.52, high: 0.45 }, // Bridge
                    _ => BandFrame { low: 0.14, mid: 0.22, high: 0.25 },       // Outro
                };
                [f; 4]
            })
            .collect();

        let phrases = vec![
            ArrangementPhrase { time_ms: 0, kind: PhraseHintKind::Intro },
            ArrangementPhrase { time_ms: 32 * bar_ms, kind: PhraseHintKind::Chorus },
            ArrangementPhrase { time_ms: 56 * bar_ms, kind: PhraseHintKind::Down },
            ArrangementPhrase { time_ms: 72 * bar_ms, kind: PhraseHintKind::Chorus },
            ArrangementPhrase { time_ms: 96 * bar_ms, kind: PhraseHintKind::Bridge },
            ArrangementPhrase { time_ms: 112 * bar_ms, kind: PhraseHintKind::Outro },
        ];

        let cues = detect_arrangement_cues_with_phrases(&frames, &beats, &phrases, total_bars * bar_ms, 12_800);
        let bar_of = |label: &str| cues.iter().find(|c| c.label == label).map(|c| c.position_ms / bar_ms);
        assert_eq!(cues.len(), 8, "{cues:?}");
        assert_eq!(bar_of("Drop"), Some(32), "{cues:?}");
        assert_eq!(bar_of("Break 2"), Some(56), "{cues:?}");
        assert_eq!(bar_of("Drop 2"), Some(72), "{cues:?}");
        assert_eq!(bar_of("Bridge"), Some(96), "{cues:?}");
        assert_eq!(bar_of("Outro"), Some(112), "{cues:?}");
    }
}
