//! Warp markers: seconds of an audio clip's file pinned to beats of the clip,
//! counted from its `at`, so that a song which drifts or changes tempo is
//! stretched onto the grid. Between two markers the clip plays at the one
//! speed that takes the first's second to its beat and the second's to its;
//! before the first and after the last, the nearest pair's speed holds.

use crate::beat::Beat;
use num_rational::BigRational;
use num_traits::{ToPrimitive, Zero};

/// How long the parts of a warped clip take to cross over, before each
/// marker that changes its speed: as long as a stretched clip's parts take
/// at a tempo step.
pub const JOIN_MS: f64 = 5.0;

/// One marker: the second of the file that plays on `beat` of the clip.
#[derive(Clone, Debug)]
pub struct WarpMarker {
    pub beat: Beat,
    pub seconds: f64,
}

impl WarpMarker {
    /// Its beat, which may be before the clip's start.
    pub fn beat_exact(&self) -> BigRational {
        crate::beat::signed_beat(&self.beat).expect("a validated warp marker's beat")
    }
}

/// A clip's markers as numbers: each beat exact and its second, beats and
/// seconds both rising, at least two.
#[derive(Clone, Debug, PartialEq)]
pub struct Warp {
    points: Vec<(BigRational, f64)>,
}

impl Warp {
    /// The markers' warp, or why they are not one.
    pub fn new(points: Vec<(BigRational, f64)>) -> Result<Warp, String> {
        if points.len() < 2 {
            return Err("warp needs at least two markers: one pins a second to a beat, two give a speed".into());
        }
        for w in points.windows(2) {
            if w[1].0 <= w[0].0 {
                return Err(format!(
                    "warp markers' beats must rise from one to the next: {} is not after {}",
                    crate::fraction_str(&w[1].0),
                    crate::fraction_str(&w[0].0)
                ));
            }
            if w[1].1 <= w[0].1 {
                return Err(format!(
                    "warp markers' seconds must rise from one to the next: {} at beat {} is not after {}",
                    crate::pyfmt::float_repr(w[1].1),
                    crate::fraction_str(&w[1].0),
                    crate::pyfmt::float_repr(w[0].1)
                ));
            }
        }
        Ok(Warp { points })
    }

    pub fn of(markers: &[WarpMarker]) -> Result<Warp, String> {
        Warp::new(markers.iter().map(|m| (m.beat_exact(), m.seconds)).collect())
    }

    pub fn points(&self) -> &[(BigRational, f64)] {
        &self.points
    }

    /// The pair of markers whose speed holds at `beat`.
    fn pair_at_beat(&self, beat: &BigRational) -> usize {
        let n = self.points.len();
        (0..n - 1).find(|&i| *beat < self.points[i + 1].0).unwrap_or(n - 2)
    }

    fn pair_at_seconds(&self, seconds: f64) -> usize {
        let n = self.points.len();
        (0..n - 1).find(|&i| seconds < self.points[i + 1].1).unwrap_or(n - 2)
    }

    /// The second of the file that plays on `beat` of the clip. Worked out
    /// in exact beats, so a warp moved by some beats gives the same second
    /// at the beat moved by as many.
    pub fn seconds_at(&self, beat: &BigRational) -> f64 {
        let i = self.pair_at_beat(beat);
        let ((b0, s0), (b1, s1)) = (&self.points[i], &self.points[i + 1]);
        let t = ((beat - b0) / (b1 - b0)).to_f64().unwrap_or(0.0);
        s0 + t * (s1 - s0)
    }

    /// The beat of the clip that a second of its file plays on.
    pub fn beat_at(&self, seconds: f64) -> f64 {
        let i = self.pair_at_seconds(seconds);
        let ((b0, s0), (b1, s1)) = (&self.points[i], &self.points[i + 1]);
        let (b0, b1) = (b0.to_f64().unwrap_or(0.0), b1.to_f64().unwrap_or(0.0));
        b0 + (seconds - s0) / (s1 - s0) * (b1 - b0)
    }

    /// Seconds of the file a beat of the clip plays at `beat`.
    pub fn seconds_per_beat(&self, beat: &BigRational) -> f64 {
        let i = self.pair_at_beat(beat);
        self.pair_seconds_per_beat(i)
    }

    fn pair_seconds_per_beat(&self, i: usize) -> f64 {
        let ((b0, s0), (b1, s1)) = (&self.points[i], &self.points[i + 1]);
        (s1 - s0) / (b1 - b0).to_f64().unwrap_or(1.0)
    }

    /// The warp of the clip `by` beats later in it: each marker `by` beats
    /// earlier, so the clip's beat 0 is its beat `by` now.
    pub fn shifted(&self, by: &BigRational) -> Warp {
        Warp {
            points: self.points.iter().map(|(b, s)| (b - by, *s)).collect(),
        }
    }

    pub fn markers(&self) -> Vec<WarpMarker> {
        self.points.iter().map(|(b, s)| WarpMarker { beat: Beat::from_exact(b), seconds: *s }).collect()
    }

    /// The stretches of the clip from beat 0 to `until` (to the last
    /// marker's speed on when None): each its first beat, its first second,
    /// and the seconds of the file a beat plays in it. A marker inside the
    /// clip starts a stretch.
    pub fn stretches(&self, until: Option<&BigRational>) -> Vec<(BigRational, f64, f64)> {
        let zero = BigRational::zero();
        let mut out = vec![(zero.clone(), self.seconds_at(&zero), self.seconds_per_beat(&zero))];
        for (i, (b, s)) in self.points.iter().enumerate() {
            // Only an inner marker changes the speed: before the first and
            // after the last the nearest pair's holds.
            if i == 0 || i + 1 >= self.points.len() || *b <= zero || until.is_some_and(|u| b >= u) {
                continue;
            }
            out.push((b.clone(), *s, self.pair_seconds_per_beat(i)));
        }
        out
    }
}
