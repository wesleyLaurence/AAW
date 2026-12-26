//! The utility: the small channel moves that need no other device, in this
//! order. `delay_ms` holds the signal back by whole frames; `invert` flips the polarity of a channel or both; `mono` sums the
//! channels to their average; `mono_below_hz` sums only what lies below it,
//! through a Linkwitz-Riley crossover of 24 dB per octave: each channel's
//! highs plus the lows of the middle, which meet flat, so a bass stays in the
//! middle while the rest keeps its width; `width_percent` scales the side
//! signal; `gain_db` and `pan`, a balance as a track's. Each is left out of
//! the arithmetic at its default, so a utility at rest passes the signal
//! through bit-identical.

use crate::biquad::{butter, Cascade, Section};
use crate::envelope::Knob;
use crate::{Clock, Frame};
use aaw_model::Invert;

#[derive(Clone, Debug)]
pub struct Utility {
    /// The last `MOST_MS` of input, a ring of it, and where the next frame
    /// is written: kept with or without a delay, so a new delay played from
    /// a crossfade starts with what came before rather than silence.
    history: Vec<Frame>,
    at: usize,
    /// The frames held back.
    delay: usize,
    /// While a delay taken over from another is crossfaded to this one: what
    /// was heard, and the crossfade's frames still to go.
    from: Option<(Heard, usize)>,
    /// How long a crossfade from another delay takes, in frames.
    crossfade: usize,
    invert: Invert,
    mono: bool,
    /// The crossover, when a frequency is given: the highpass on both
    /// channels and the lowpass on the middle.
    crossover: Option<(Cascade, Cascade)>,
    pub gain: Knob,
    pub pan: Knob,
    pub width: Knob,
    values: [Vec<f64>; 3],
}

#[inline]
fn amplitude(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// A balance: the louder side stays at full level and the other is turned
/// down, as a stereo track's pan does.
#[inline]
pub fn balance(pan: f64) -> [f64; 2] {
    [(1.0 - pan).min(1.0), (1.0 + pan).min(1.0)]
}

/// A fourth-order Linkwitz-Riley filter: a second-order Butterworth twice,
/// whose lowpass and highpass sum to an allpass.
pub(crate) fn linkwitz_riley(cutoff_hz: f64, highpass: bool, rate: f64) -> Vec<Section> {
    let section = butter(2, cutoff_hz, highpass, rate);
    [section.clone(), section].concat()
}

impl Utility {
    #[allow(clippy::too_many_arguments)]
    pub fn new(invert: Invert, mono: bool, mono_below_hz: Option<f64>, delay_ms: f64, gain: Knob, pan: Knob, width: Knob, rate: f64, max_block: usize) -> Utility {
        Utility {
            history: vec![[0.0; 2]; delay_frames(MOST_MS, rate) + 1],
            at: 0,
            delay: delay_frames(delay_ms, rate).min(delay_frames(MOST_MS, rate)),
            from: None,
            crossfade: delay_frames(CROSSFADE_MS, rate).max(1),
            invert,
            mono,
            // Another frequency is another signature, so the filters never
            // cross over from ones with other coefficients.
            crossover: mono_below_hz.map(|hz| (Cascade::new(linkwitz_riley(hz, true, rate)), Cascade::new(linkwitz_riley(hz, false, rate)))),
            gain,
            pan,
            width,
            values: [0; 3].map(|_| vec![0.0; max_block]),
        }
    }

    pub fn process(&mut self, x: &mut [Frame], clock: Clock) {
        let n = x.len();
        let [gains, pans, widths] = &mut self.values;
        self.gain.fill(clock.frame, clock.step, &mut gains[..n]);
        self.pan.fill(clock.frame, clock.step, &mut pans[..n]);
        self.width.fill(clock.frame, clock.step, &mut widths[..n]);
        for i in 0..n {
            let mut f = x[i];
            let size = self.history.len();
            self.history[self.at] = f;
            let tap = |delay: usize| self.history[(self.at + size - delay) % size];
            let crossfade = self.crossfade;
            match &mut self.from {
                Some((heard, left)) => {
                    // A raised cosine from what was heard to the new tap.
                    let was = match heard {
                        Heard::Tap(d) => tap(*d),
                        Heard::Fade { from, to, left: inner } => {
                            let was = mix(tap(*from), tap(*to), weight(*inner, crossfade));
                            *inner -= 1;
                            if *inner == 0 {
                                *heard = Heard::Tap(*to);
                            }
                            was
                        }
                    };
                    f = mix(was, tap(self.delay), weight(*left, crossfade));
                    *left -= 1;
                    if *left == 0 {
                        self.from = None;
                    }
                }
                None if self.delay > 0 => f = tap(self.delay),
                None => {}
            }
            self.at = (self.at + 1) % size;
            match self.invert {
                Invert::None => {}
                Invert::Left => f[0] = -f[0],
                Invert::Right => f[1] = -f[1],
                Invert::Both => f = [-f[0], -f[1]],
            }
            if self.mono {
                let m = (f[0] + f[1]) / 2.0;
                f = [m, m];
            }
            if let Some((highpass, lowpass)) = &mut self.crossover {
                let low = lowpass.tick([(f[0] + f[1]) / 2.0, 0.0])[0];
                let high = highpass.tick(f);
                f = [high[0] + low, high[1] + low];
            }
            let w = widths[i] / 100.0;
            if w != 1.0 {
                let (m, s) = ((f[0] + f[1]) / 2.0, (f[0] - f[1]) / 2.0 * w);
                f = [m + s, m - s];
            }
            if gains[i] != 0.0 {
                let g = amplitude(gains[i]);
                f = [f[0] * g, f[1] * g];
            }
            if pans[i] != 0.0 {
                let [l, r] = balance(pans[i]);
                f = [f[0] * l, f[1] * r];
            }
            x[i] = f;
        }
    }

    /// Continues from `old`: the crossover keeps its state and the knobs
    /// glide to their own values.
    pub fn take_over(&mut self, old: &mut Utility) {
        if self.history.len() == old.history.len() {
            // Swapped, not copied: the old one's ring is freed off the audio
            // thread with it.
            std::mem::swap(&mut self.history, &mut old.history);
            self.at = old.at;
            self.from = match old.from {
                // The same delay still crossfading goes on where it was.
                Some(fade) if old.delay == self.delay => Some(fade),
                // Another delay mid-crossfade crossfades from that crossfade,
                // which goes on under it. One already under another is
                // taken as the tap heard more of it: three delays within one
                // crossfade.
                Some((heard, left)) => {
                    let from = match heard {
                        Heard::Tap(d) => d,
                        Heard::Fade { from, to, left: inner } => {
                            if 2 * inner > self.crossfade {
                                from
                            } else {
                                to
                            }
                        }
                    };
                    Some((Heard::Fade { from, to: old.delay, left }, self.crossfade))
                }
                None if old.delay != self.delay => Some((Heard::Tap(old.delay), self.crossfade)),
                None => None,
            };
        }
        if let (Some(new), Some(was)) = (&mut self.crossover, &old.crossover) {
            new.0.take_over(&was.0);
            new.1.take_over(&was.1);
        }
        self.gain.take_over(&old.gain);
        self.pan.take_over(&old.pan);
        self.width.take_over(&old.width);
    }
}

/// What a delay crossfades from: another delay's tap, or a crossfade still
/// going between two, which goes on under it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Heard {
    Tap(usize),
    Fade { from: usize, to: usize, left: usize },
}

/// The weight of the new side of a raised-cosine crossfade `left` frames
/// from its end.
fn weight(left: usize, crossfade: usize) -> f64 {
    0.5 - 0.5 * (std::f64::consts::PI * (1.0 - left as f64 / crossfade as f64)).cos()
}

fn mix(was: Frame, now: Frame, w: f64) -> Frame {
    [was[0] + w * (now[0] - was[0]), was[1] + w * (now[1] - was[1])]
}

/// The longest delay a utility holds, in ms.
pub const MOST_MS: f64 = 100.0;

/// How long a delay changed while the song plays crossfades, in ms, as the
/// delay effect's time does.
const CROSSFADE_MS: f64 = 20.0;

/// The whole frames `delay_ms` holds back at `rate`, the nearest.
pub fn delay_frames(delay_ms: f64, rate: f64) -> usize {
    (delay_ms / 1000.0 * rate).round() as usize
}

/// A gain after a device's own processing, as an equalizer's `output_db`:
/// left out of the arithmetic at 0 dB, so a device without one passes its
/// output through bit-identical.
#[derive(Clone, Debug)]
pub struct Trim {
    pub gain: Knob,
    values: Vec<f64>,
}

impl Trim {
    pub fn new(gain: Knob, max_block: usize) -> Trim {
        Trim { gain, values: vec![0.0; max_block] }
    }

    pub fn process(&mut self, x: &mut [Frame], clock: Clock) {
        let n = x.len();
        let gains = &mut self.values[..n];
        self.gain.fill(clock.frame, clock.step, gains);
        for (f, db) in x.iter_mut().zip(gains.iter()) {
            if *db != 0.0 {
                let g = amplitude(*db);
                *f = [f[0] * g, f[1] * g];
            }
        }
    }

    /// Continues from `old`, gliding to its own gain.
    pub fn take_over(&mut self, old: &Trim) {
        self.gain.take_over(&old.gain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::Param;
    use std::f64::consts::PI;

    const RATE: f64 = 48000.0;

    fn clock() -> Clock {
        Clock {
            frame: 0,
            step: 1,
            total: 1 << 40,
        }
    }

    fn utility(invert: Invert, mono: bool, below: Option<f64>, gain: f64, pan: f64, width: f64) -> Utility {
        let knob = |v: f64| Knob::new(Param::fixed(v), 240);
        Utility::new(invert, mono, below, 0.0, knob(gain), knob(pan), knob(width), RATE, 4096)
    }

    /// A second of two tones: 60 Hz in the middle, 2 kHz on the left alone.
    fn signal() -> Vec<Frame> {
        (0..48000)
            .map(|i| {
                let t = i as f64 / RATE;
                let bass = 0.4 * (2.0 * PI * 60.0 * t).sin();
                let high = 0.3 * (2.0 * PI * 2000.0 * t).sin();
                [bass + high, bass]
            })
            .collect()
    }

    fn through(mut u: Utility, mut x: Vec<Frame>) -> Vec<Frame> {
        for chunk in x.chunks_mut(4096) {
            u.process(chunk, clock());
        }
        x
    }

    /// The RMS of a tone at `hz` in channel `c` over the second half.
    fn level(x: &[Frame], c: usize, hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, f) in x.iter().enumerate().skip(24000) {
            let a = 2.0 * PI * hz * i as f64 / RATE;
            re += f[c] * a.cos();
            im += f[c] * a.sin();
        }
        2.0 * (re * re + im * im).sqrt() / 24000.0
    }

    #[test]
    fn at_rest_it_passes_the_signal_through_bit_identical() {
        let x = signal();
        assert_eq!(through(utility(Invert::None, false, None, 0.0, 0.0, 100.0), x.clone()), x);
    }

    #[test]
    fn a_delay_holds_the_signal_back_whole_frames_across_blocks() {
        let knob = |v: f64| Knob::new(Param::fixed(v), 240);
        let delayed = |ms: f64| Utility::new(Invert::Both, false, None, ms, knob(0.0), knob(0.0), knob(100.0), RATE, 4096);
        let x = signal();
        // 1 ms is 48 frames; 1.01 ms the nearest whole frame, 48 too.
        for ms in [1.0, 1.01] {
            let y = through(delayed(ms), x.clone());
            assert!(y[..48].iter().all(|f| *f == [0.0, 0.0]));
            assert!(y[48..].iter().zip(&x).all(|(y, x)| *y == [-x[0], -x[1]]));
        }
        // In blocks shorter than the delay, as long as it, and longer.
        let mut u = delayed(2.5);
        let mut y = x.clone();
        for (i, chunk) in y.chunks_mut(37).enumerate() {
            let n = [37, 120, 4096][i % 3].min(chunk.len());
            u.process(&mut chunk[..n], clock());
            u.process(&mut chunk[n..], clock());
        }
        assert!(y[120..].iter().zip(&x).all(|(y, x)| *y == [-x[0], -x[1]]));
        // A new instance goes on from the old one's input: the same delay at
        // once, another crossfaded from the old one's tap over 20 ms, from
        // none too, never silent while its delay fills.
        for (was, now) in [(1.0, 1.0), (0.0, 2.0), (2.0, 0.5), (50.0, 60.0)] {
            let (w, n) = (delay_frames(was, RATE), delay_frames(now, RATE));
            let mut old = delayed(was);
            let mut first = x[..20000].to_vec();
            for chunk in first.chunks_mut(4096) {
                old.process(chunk, clock());
            }
            let mut new = delayed(now);
            new.take_over(&mut old);
            let mut rest = x[20000..24000].to_vec();
            new.process(&mut rest, clock());
            let at = |i: usize, d: usize| [-x[20000 + i - d][0], -x[20000 + i - d][1]];
            assert_eq!(rest[0], at(0, w), "{was} to {now}");
            assert_eq!(rest[960], at(960, n), "{was} to {now}");
            // In between, each frame between the two taps' frames.
            for (i, f) in rest[..960].iter().enumerate() {
                let (a, b) = (at(i, w)[0], at(i, n)[0]);
                assert!(f[0] >= a.min(b) - 1e-12 && f[0] <= a.max(b) + 1e-12, "{was} to {now} at {i}");
            }
        }
        // Taken over mid-crossfade at the same delay, it goes on as if
        // nothing had happened.
        let run = |cut: Option<usize>| {
            let mut old = delayed(50.0);
            let mut head = x[..20000].to_vec();
            for chunk in head.chunks_mut(4096) {
                old.process(chunk, clock());
            }
            let mut u = delayed(60.0);
            u.take_over(&mut old);
            let mut rest = x[20000..22000].to_vec();
            match cut {
                None => u.process(&mut rest, clock()),
                Some(k) => {
                    u.process(&mut rest[..k], clock());
                    let mut again = delayed(60.0);
                    again.take_over(&mut u);
                    again.process(&mut rest[k..], clock());
                }
            }
            rest
        };
        assert_eq!(run(Some(480)), run(None));
        // Another delay mid-crossfade goes on from the mix heard: no step
        // between one frame and the next bigger than the signal's own.
        let mut old = delayed(50.0);
        let mut head = x[..20000].to_vec();
        for chunk in head.chunks_mut(4096) {
            old.process(chunk, clock());
        }
        let mut u = delayed(60.0);
        u.take_over(&mut old);
        let mut rest = x[20000..22000].to_vec();
        u.process(&mut rest[..480], clock());
        let mut again = delayed(70.0);
        again.take_over(&mut u);
        again.process(&mut rest[480..], clock());
        let own = x.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f64::max);
        let step = rest.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f64::max);
        assert!(step < 1.2 * own, "{step} against {own}");
        assert_eq!(rest[1999], [-x[22000 - 1 - 3360][0], -x[22000 - 1 - 3360][1]]);
        assert_eq!(delay_frames(0.0, RATE), 0);
        assert_eq!(delay_frames(100.0, 96000.0), 9600);
    }

    #[test]
    fn gain_pan_and_invert_are_exact() {
        let x = signal();
        let quiet = through(utility(Invert::None, false, None, -6.0, 0.0, 100.0), x.clone());
        assert!((quiet[100][0] - x[100][0] * amplitude(-6.0)).abs() < 1e-12);
        let left = through(utility(Invert::None, false, None, 0.0, -1.0, 100.0), x.clone());
        assert_eq!(left[100], [x[100][0], 0.0]);
        let half = through(utility(Invert::None, false, None, 0.0, 0.5, 100.0), x.clone());
        assert_eq!(half[100], [x[100][0] * 0.5, x[100][1]]);
        let flipped = through(utility(Invert::Left, false, None, 0.0, 0.0, 100.0), x.clone());
        assert_eq!(flipped[100], [-x[100][0], x[100][1]]);
        let both = through(utility(Invert::Both, false, None, 0.0, 0.0, 100.0), x.clone());
        assert_eq!(both[100], [-x[100][0], -x[100][1]]);
    }

    #[test]
    fn width_scales_the_side_and_mono_removes_it() {
        let x = signal();
        // The 2 kHz tone is on the left alone: half mid, half side.
        let narrow = through(utility(Invert::None, false, None, 0.0, 0.0, 0.0), x.clone());
        assert!((level(&narrow, 0, 2000.0) - 0.15).abs() < 1e-3 && (level(&narrow, 1, 2000.0) - 0.15).abs() < 1e-3);
        assert!((level(&narrow, 0, 60.0) - 0.4).abs() < 1e-3, "the middle is left alone");
        let wide = through(utility(Invert::None, false, None, 0.0, 0.0, 200.0), x.clone());
        assert!((level(&wide, 0, 2000.0) - 0.45).abs() < 1e-3 && (level(&wide, 1, 2000.0) - 0.15).abs() < 1e-3, "{} {}", level(&wide, 0, 2000.0), level(&wide, 1, 2000.0));
        let mono = through(utility(Invert::None, true, None, 0.0, 0.0, 400.0), x.clone());
        assert_eq!(narrow, mono, "mono leaves width nothing to widen");
    }

    #[test]
    fn mono_below_sums_the_bass_and_keeps_the_width_above() {
        // The bass spread: 60 Hz on the left alone, 2 kHz on the right alone.
        let x: Vec<Frame> = (0..48000)
            .map(|i| {
                let t = i as f64 / RATE;
                [0.4 * (2.0 * PI * 60.0 * t).sin(), 0.3 * (2.0 * PI * 2000.0 * t).sin()]
            })
            .collect();
        // A centred tone at the crossover itself comes through at its level:
        // the two halves meet flat.
        let centred: Vec<Frame> = (0..48000).map(|i| [0.5 * (2.0 * PI * 200.0 * i as f64 / RATE).sin(); 2]).collect();
        let flat = through(utility(Invert::None, false, Some(200.0), 0.0, 0.0, 100.0), centred);
        assert!((level(&flat, 0, 200.0) - 0.5).abs() < 1e-3 && (level(&flat, 1, 200.0) - 0.5).abs() < 1e-3, "{}", level(&flat, 0, 200.0));
        let y = through(utility(Invert::None, false, Some(200.0), 0.0, 0.0, 100.0), x.clone());
        assert!((level(&y, 0, 60.0) - 0.2).abs() < 0.003 && (level(&y, 1, 60.0) - 0.2).abs() < 0.003, "{} {}", level(&y, 0, 60.0), level(&y, 1, 60.0));
        assert!((level(&y, 1, 2000.0) - 0.3).abs() < 1e-3 && level(&y, 0, 2000.0) < 1e-3, "{} {}", level(&y, 0, 2000.0), level(&y, 1, 2000.0));
    }

    #[test]
    fn blocks_do_not_change_the_output() {
        let x = signal();
        let whole = through(utility(Invert::Right, false, Some(120.0), -3.0, 0.2, 150.0), x.clone());
        let mut u = utility(Invert::Right, false, Some(120.0), -3.0, 0.2, 150.0);
        let mut small = x;
        for chunk in small.chunks_mut(97) {
            u.process(chunk, clock());
        }
        assert_eq!(whole, small);
    }
}
