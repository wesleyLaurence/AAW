//! How far apart two signals of one source are, and whether one is the
//! other's polarity flipped: two microphones on one drum, a bass's DI and
//! its amp. `daw align` lines the later one up from it.
//!
//! The lag is the peak of their generalized cross-correlation with the
//! phase transform (GCC-PHAT): their cross-spectrum, summed over blocks,
//! each bin weighted towards its phase alone, so every band the two share
//! says where the lag is, a kick's lows no more than a snare's crack, and
//! the peak is a few frames wide rather than a low note's period. The
//! polarity, and how alike the two are, are the plain correlation at that
//! lag, which the lows weigh most in, as they do in a sum.

use realfft::num_complex::Complex64;
use realfft::RealFftPlanner;
use std::f64::consts::PI;

/// What `measure` finds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Alignment {
    /// Frames `b` trails `a` by, to a fraction of one from the parabola
    /// through the peak and its neighbours; negative when `b` leads.
    pub lag: f64,
    /// The plain correlation of the two at the whole lag nearest, from -1
    /// to 1: under 0 when one is the other's polarity flipped.
    pub correlation: f64,
    /// The plain correlation at no lag: how alike they sum now.
    pub correlation_now: f64,
    /// How far the peak stands over every other lag in the window: its
    /// height over the highest of the phase transform's correlation outside
    /// its lobe. Two signals of one source make one peak several times any
    /// other; two of none, or a steady tone, whose every period is a peak,
    /// make one hardly over the next. Under `CLEAR` the lag is a guess, and
    /// it is 0 when the lobe fills the window, with nothing to stand over.
    pub clarity: f64,
    /// The peak is at the window's edge: the two may be further apart than
    /// it reaches, and the lag is no reading.
    pub edge: bool,
}

/// How much each bin's magnitude is divided out: 1 is the phase alone,
/// 0 the plain correlation. Short of 1, so the bins the two barely share
/// count for less than the ones they do.
const WEIGHT: f64 = 0.8;

/// The clarity a lag is to be trusted from.
pub const CLEAR: f64 = 2.0;

/// The two signals' lag within `max_lag` frames either way, or None when
/// either is silent or shorter than a frame.
pub fn measure(a: &[f64], b: &[f64], max_lag: usize) -> Option<Alignment> {
    let n = a.len().min(b.len());
    if n == 0 {
        return None;
    }
    // Blocks long against the window, under a Hann window half a block
    // apart, so a block's edges, which both signals share, are not a
    // transient at no lag; zero-padded to twice their length, so each one's
    // correlation is linear.
    let block = (8 * max_lag).max(1 << 14).next_power_of_two();
    let window: Vec<f64> = (0..block).map(|i| 0.5 - 0.5 * (2.0 * PI * (i as f64 + 0.5) / block as f64).cos()).collect();
    let size = 2 * block;
    let mut planner = RealFftPlanner::<f64>::new();
    let forward = planner.plan_fft_forward(size);
    let inverse = planner.plan_fft_inverse(size);
    let mut cross = vec![Complex64::new(0.0, 0.0); size / 2 + 1];
    let (mut energy_a, mut energy_b) = (0.0, 0.0);
    let mut input = forward.make_input_vec();
    let mut spectrum_a = forward.make_output_vec();
    let mut spectrum_b = forward.make_output_vec();
    // From half a block before the start, so the first frames are weighed
    // as fully as the rest.
    for start in (0..n + block / 2).step_by(block / 2) {
        let first = start as i64 - (block / 2) as i64;
        for (spectrum, x, energy) in [(&mut spectrum_a, a, &mut energy_a), (&mut spectrum_b, b, &mut energy_b)] {
            input.fill(0.0);
            for (i, w) in window.iter().enumerate() {
                let at = first + i as i64;
                if at >= 0 && (at as usize) < n {
                    input[i] = w * x[at as usize];
                }
            }
            *energy += input.iter().map(|v| v * v).sum::<f64>();
            forward.process(&mut input, spectrum).ok()?;
        }
        for (c, (x, y)) in cross.iter_mut().zip(spectrum_a.iter().zip(&spectrum_b)) {
            *c += x.conj() * y;
        }
    }
    if energy_a <= 0.0 || energy_b <= 0.0 {
        return None;
    }
    let peak_bin = cross.iter().fold(0.0f64, |m, c| m.max(c.norm()));
    let correlate = |weighted: bool| -> Option<Vec<f64>> {
        let mut bins: Vec<Complex64> = cross
            .iter()
            .map(|c| if weighted { c / (c.norm() + 1e-12 * peak_bin).powf(WEIGHT) } else { *c })
            .collect();
        // The first and last bins of a real signal's spectrum are real.
        bins[0].im = 0.0;
        bins[size / 2].im = 0.0;
        let mut out = inverse.make_output_vec();
        inverse.process(&mut bins, &mut out).ok()?;
        Some(out)
    };
    let phat = correlate(true)?;
    let plain = correlate(false)?;
    let at = |r: &[f64], lag: i64| r[lag.rem_euclid(size as i64) as usize];
    let max_lag = max_lag.min(block - 1) as i64;
    let best = (-max_lag..=max_lag).max_by(|&x, &y| at(&phat, x).abs().total_cmp(&at(&phat, y).abs()))?;
    let height = at(&phat, best).abs();
    let (before, after) = (at(&phat, best - 1).abs(), at(&phat, best + 1).abs());
    let curve = before - 2.0 * height + after;
    let fraction = if best.abs() < max_lag && curve < 0.0 { 0.5 * (before - after) / curve } else { 0.0 };
    // The peak's lobe runs out to the first frame each side where it stops falling.
    let mut low = best;
    while low > -max_lag && at(&phat, low - 1).abs() < at(&phat, low).abs() {
        low -= 1;
    }
    let mut high = best;
    while high < max_lag && at(&phat, high + 1).abs() < at(&phat, high).abs() {
        high += 1;
    }
    let second = (-max_lag..=max_lag).filter(|l| *l < low || *l > high).map(|l| at(&phat, l).abs()).fold(0.0f64, f64::max);
    // The inverse transform is unnormalized: `size` times the correlation.
    let scale = size as f64 * (energy_a * energy_b).sqrt();
    Some(Alignment {
        lag: best as f64 + fraction,
        correlation: at(&plain, best) / scale,
        correlation_now: at(&plain, 0) / scale,
        clarity: if second > 0.0 { height / second } else { 0.0 },
        edge: best.abs() == max_lag,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biquad::{butter, Cascade};

    const RATE: f64 = 48000.0;

    /// A seeded uniform noise in -1..1.
    struct Noise(u64);

    impl Noise {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 52) as f64 - 1.0
        }
    }

    /// Ten seconds of a drum: a kick's falling thump and a snare's burst of
    /// noise each half second, a little early or late by the seed.
    fn drums(seed: u64, frames: usize) -> Vec<f64> {
        let mut noise = Noise(seed);
        let mut out = vec![0.0; frames];
        let mut hit = 0usize;
        let mut snare = false;
        while hit < frames {
            for i in 0..(0.3 * RATE) as usize {
                let Some(o) = out.get_mut(hit + i) else { break };
                let t = i as f64 / RATE;
                *o += if snare {
                    0.5 * noise.next() * (-t / 0.06).exp() + 0.3 * (2.0 * PI * 190.0 * t).sin() * (-t / 0.05).exp()
                } else {
                    let phase = 2.0 * PI * (50.0 * t + 60.0 * 0.03 * (1.0 - (-t / 0.03).exp()));
                    0.8 * phase.sin() * (-t / 0.15).exp()
                };
            }
            snare = !snare;
            hit += (0.5 * RATE) as usize + (noise.next() * 0.01 * RATE) as usize;
        }
        out
    }

    /// `x` later by `lag` frames, or earlier, the gap filled with silence.
    fn shifted(x: &[f64], lag: i64) -> Vec<f64> {
        (0..x.len() as i64).map(|i| x.get((i - lag) as usize).copied().filter(|_| i >= lag).unwrap_or(0.0)).collect()
    }

    fn filtered(x: &[f64], hz: f64, highpass: bool) -> Vec<f64> {
        let mut frames: Vec<[f64; 2]> = x.iter().map(|&v| [v, v]).collect();
        Cascade::new(butter(2, hz, highpass, RATE)).process(&mut frames);
        frames.iter().map(|f| f[0]).collect()
    }

    /// A room's take of `x`: later by `lag` frames, of the polarity `sign`,
    /// under a noise of its own a tenth as loud.
    fn room(x: &[f64], lag: i64, sign: f64) -> Vec<f64> {
        let mut noise = Noise(9);
        shifted(x, lag).iter().map(|v| sign * v + 0.1 * noise.next()).collect()
    }

    #[test]
    fn a_later_or_earlier_take_is_found_to_the_frame_with_its_polarity() {
        let a = drums(1, 480000);
        for (lag, sign) in [(163, 1.0), (163, -1.0), (-40, 1.0), (0, -1.0), (1200, 1.0), (-1400, -1.0)] {
            let found = measure(&a, &room(&a, lag, sign), 1440).unwrap();
            assert!((found.lag - lag as f64).abs() < 0.1, "{lag} {sign}: {found:?}");
            assert!(found.correlation * sign > 0.85, "{lag} {sign}: {found:?}");
            assert!(found.clarity > 4.0, "{lag} {sign}: {found:?}");
        }
        // Out of phase now, by 3.4 ms: a sum that hardly holds together.
        let found = measure(&a, &room(&a, 163, 1.0), 1440).unwrap();
        assert!(found.correlation_now < 0.2, "{found:?}");
    }

    #[test]
    fn a_far_microphones_dull_take_is_found_with_its_filters_delay() {
        // A 6 kHz lowpass of 12 dB an octave delays the lows by about 1.8
        // frames: what the far one's sum with the near one has to make up.
        let a = drums(1, 480000);
        let far = filtered(&room(&a, 163, -1.0), 6000.0, false);
        let found = measure(&a, &far, 1440).unwrap();
        assert!((found.lag - 164.7).abs() < 0.5, "{found:?}");
        assert!(found.correlation < -0.85 && found.clarity > 4.0, "{found:?}");
    }

    #[test]
    fn half_a_frame_is_read_between_the_frames() {
        // At twice the rate, lowpassed under the lower rate's top, then every
        // other frame: 7 frames there are 3.5 here.
        let mut noise = Noise(5);
        let fine: Vec<f64> = (0..400000).map(|_| noise.next()).collect();
        let mut frames: Vec<[f64; 2]> = fine.iter().map(|&v| [v, v]).collect();
        Cascade::new(butter(8, 18000.0, false, 2.0 * RATE)).process(&mut frames);
        let fine: Vec<f64> = frames.iter().map(|f| f[0]).collect();
        let later = shifted(&fine, 7);
        let (a, b): (Vec<f64>, Vec<f64>) = (fine.iter().step_by(2).copied().collect(), later.iter().step_by(2).copied().collect());
        let found = measure(&a, &b, 480).unwrap();
        assert!((found.lag - 3.5).abs() < 0.15, "{found:?}");
    }

    #[test]
    fn a_bass_di_and_its_amp_line_up_through_the_clipping() {
        let notes = [55.0, 55.0, 73.4, 65.4, 82.4, 55.0, 49.0, 61.7];
        let di: Vec<f64> = (0..480000)
            .map(|i| {
                let t = i as f64 / RATE;
                let note = notes[(t / 1.25) as usize % notes.len()];
                0.5 * (2.0 * PI * note * t).sin() + 0.2 * (4.0 * PI * note * t).sin()
            })
            .collect();
        let amp: Vec<f64> = filtered(&shifted(&di, 58), 3000.0, false).iter().map(|v| (3.0 * v).tanh()).collect();
        let found = measure(&di, &amp, 1440).unwrap();
        // 58 frames and what the cabinet's lowpass holds the lows back.
        assert!(found.lag > 58.5 && found.lag < 63.0, "{found:?}");
        assert!(found.correlation > 0.9 && found.correlation_now < found.correlation, "{found:?}");
        assert!(found.clarity > CLEAR, "{found:?}");
    }

    #[test]
    fn two_unrelated_takes_or_a_steady_tone_are_not_clear() {
        let mut n1 = Noise(3);
        let mut n2 = Noise(4);
        let x: Vec<f64> = (0..480000).map(|_| n1.next()).collect();
        let y: Vec<f64> = (0..480000).map(|_| n2.next()).collect();
        let tone: Vec<f64> = (0..480000).map(|i| (2.0 * PI * 220.0 * i as f64 / RATE).sin()).collect();
        for (a, b) in [(drums(1, 480000), drums(2, 480000)), (x, y), (tone.clone(), shifted(&tone, 30))] {
            let found = measure(&a, &b, 1440).unwrap();
            assert!(found.clarity < CLEAR, "{found:?}");
        }
    }

    #[test]
    fn a_lag_past_the_window_is_its_edge_not_its_reading() {
        // Past the window, a reading is not to be trusted: its peak on the
        // window's edge, as dull takes slope up to it, or not clear.
        let a = drums(1, 480000);
        for b in [room(&a, 2000, 1.0), filtered(&room(&a, 2000, 1.0), 200.0, false)] {
            let found = measure(&a, &b, 1440).unwrap();
            assert!(found.edge || found.clarity < CLEAR, "{found:?}");
        }
        // A dull take just past a short window: the window ends on its
        // broad peak's slope.
        let dull = |x: &[f64]| filtered(x, 500.0, false);
        let found = measure(&dull(&a), &dull(&room(&a, 30, 1.0)), 20).unwrap();
        assert!(found.edge && found.lag == 20.0, "{found:?}");
        assert!(!measure(&a, &room(&a, 1400, 1.0), 1440).unwrap().edge);
    }

    #[test]
    fn a_window_its_lobe_fills_is_not_clear() {
        // Two unrelated low parts, looked for 2 frames either way: the lobe
        // of so low a correlation is wider than that.
        let low = |seed| filtered(&drums(seed, 480000), 150.0, false);
        let found = measure(&low(1), &low(2), 2).unwrap();
        assert!(found.clarity < CLEAR, "{found:?}");
    }

    #[test]
    fn a_take_that_is_not_numbers_is_never_clear() {
        // As a device that blew up leaves one: whatever comes of it, align
        // refuses it, as it refuses a clarity under CLEAR or not a number.
        let a = drums(1, 48000);
        let mut b = room(&a, 100, 1.0);
        b[24000] = f64::NAN;
        let found = measure(&a, &b, 480).unwrap();
        assert!(!(found.clarity >= CLEAR) || !found.lag.is_finite() || !found.correlation.is_finite(), "{found:?}");
    }

    #[test]
    fn silence_is_no_reading() {
        let a = drums(1, 48000);
        assert_eq!(measure(&a, &vec![0.0; 48000], 480), None);
        assert_eq!(measure(&[], &a, 480), None);
    }
}
