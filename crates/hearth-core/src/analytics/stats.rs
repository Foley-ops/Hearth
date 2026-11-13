//! Robust statistics for small samples (PROGRESS_ANALYTICS §4): median, MAD, percentile, rolling
//! median, EWMA, a one-sided CUSUM, and the Theil–Sen slope with a seeded bootstrap interval.
//! Everything is deterministic: the same data always gives the same numbers.

/// Values sorted ascending (NaN never appears in Hearth's inputs; it sorts last if it does).
fn sorted(xs: &[f64]) -> Vec<f64> {
    let mut v = xs.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Greater));
    v
}

pub fn mean(xs: &[f64]) -> Option<f64> {
    (!xs.is_empty()).then(|| xs.iter().sum::<f64>() / xs.len() as f64)
}

/// Sample standard deviation (n − 1); `None` below two values.
pub fn std_dev(xs: &[f64]) -> Option<f64> {
    if xs.len() < 2 {
        return None;
    }
    let m = mean(xs)?;
    Some((xs.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (xs.len() - 1) as f64).sqrt())
}

pub fn median(xs: &[f64]) -> Option<f64> {
    if xs.is_empty() {
        return None;
    }
    let v = sorted(xs);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

/// Median absolute deviation from the median (unscaled).
pub fn mad(xs: &[f64]) -> Option<f64> {
    let m = median(xs)?;
    median(&xs.iter().map(|x| (x - m).abs()).collect::<Vec<_>>())
}

/// The `p`th percentile (0–100), interpolating linearly between ranks (the common "type 7").
pub fn percentile(xs: &[f64], p: f64) -> Option<f64> {
    if xs.is_empty() || !(0.0..=100.0).contains(&p) {
        return None;
    }
    let v = sorted(xs);
    let h = (v.len() - 1) as f64 * p / 100.0;
    let (lo, hi) = (h.floor() as usize, h.ceil() as usize);
    Some(v[lo] + (h - lo as f64) * (v[hi] - v[lo]))
}

/// Trailing rolling median: entry `i` is the median of the last `window` values up to `i`.
pub fn rolling_median(xs: &[f64], window: usize) -> Vec<f64> {
    let w = window.max(1);
    (0..xs.len()).map(|i| median(&xs[(i + 1).saturating_sub(w)..=i]).unwrap_or(f64::NAN)).collect()
}

/// Exponentially weighted moving average with weight `lambda` on the newest value, starting at
/// `start` (or the first value).
pub fn ewma(xs: &[f64], lambda: f64, start: Option<f64>) -> Vec<f64> {
    let mut out = Vec::with_capacity(xs.len());
    let mut z = match start {
        Some(s) => s,
        None => match xs.first() {
            Some(x) => *x,
            None => return out,
        },
    };
    for (i, x) in xs.iter().enumerate() {
        if i > 0 || start.is_some() {
            z = lambda * x + (1.0 - lambda) * z;
        }
        out.push(z);
    }
    out
}

/// One-sided CUSUM for a downward shift in z-scores: S_t = max(0, S_(t−1) − z_t − k).
/// A slide is flagged when S_t exceeds a threshold h.
pub fn cusum_down(z: &[f64], k: f64) -> Vec<f64> {
    let mut s = 0.0_f64;
    z.iter()
        .map(|zt| {
            s = (s - zt - k).max(0.0);
            s
        })
        .collect()
}

/// A small deterministic generator (SplitMix64), so bootstrap intervals are reproducible.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (`n` > 0).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

/// The Theil–Sen slope (median of pairwise slopes) and intercept (median of y − slope·x).
pub fn theil_sen_slope(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    let mut slopes = Vec::new();
    for i in 0..points.len() {
        for j in i + 1..points.len() {
            let (dx, dy) = (points[j].0 - points[i].0, points[j].1 - points[i].1);
            if dx != 0.0 {
                slopes.push(dy / dx);
            }
        }
    }
    let slope = median(&slopes)?;
    let intercept = median(&points.iter().map(|(x, y)| y - slope * x).collect::<Vec<_>>())?;
    Some((slope, intercept))
}

/// A trend with its 90% bootstrap interval.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Trend {
    pub slope: f64,
    pub intercept: f64,
    /// 5th and 95th percentiles of the bootstrap slopes.
    pub lo: f64,
    pub hi: f64,
}

/// How a trend reads in words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Steady,
    Down,
}

impl Trend {
    /// "Steady" when the 90% interval includes zero.
    pub fn direction(&self) -> Direction {
        if self.lo > 0.0 {
            Direction::Up
        } else if self.hi < 0.0 {
            Direction::Down
        } else {
            Direction::Steady
        }
    }
}

/// The number of bootstrap resamples.
pub const BOOTSTRAP: usize = 1000;

/// Theil–Sen slope with a 90% interval from `BOOTSTRAP` resamples (with replacement) drawn with a
/// generator seeded by `seed`. Needs at least `min_points` points (PROGRESS_ANALYTICS §4 uses 6).
pub fn theil_sen(points: &[(f64, f64)], min_points: usize, seed: u64) -> Option<Trend> {
    if points.len() < min_points.max(2) {
        return None;
    }
    let (slope, intercept) = theil_sen_slope(points)?;
    let mut rng = Rng::new(seed);
    let mut boot = Vec::with_capacity(BOOTSTRAP);
    let mut sample = Vec::with_capacity(points.len());
    for _ in 0..BOOTSTRAP {
        sample.clear();
        sample.extend((0..points.len()).map(|_| points[rng.below(points.len())]));
        if let Some((s, _)) = theil_sen_slope(&sample) {
            boot.push(s);
        }
    }
    Some(Trend { slope, intercept, lo: percentile(&boot, 5.0)?, hi: percentile(&boot, 95.0)? })
}

/// z-scores of `xs` against a baseline mean and standard deviation (0 when the deviation is 0).
pub fn z_scores(xs: &[f64], mean: f64, sd: f64) -> Vec<f64> {
    xs.iter().map(|x| if sd > 0.0 { (x - mean) / sd } else { 0.0 }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn center_and_spread() {
        // Hand-computed.
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[5.0]), Some(5.0));
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
        // |x − 2| for 1,1,2,2,4,6,9 → 1,1,0,0,2,4,7 → median 1.
        assert_eq!(mad(&[1.0, 1.0, 2.0, 2.0, 4.0, 6.0, 9.0]), Some(1.0));
        assert_eq!(mean(&[1.0, 2.0, 3.0, 4.0]), Some(2.5));
        // Sample sd of 2,4,4,4,5,5,7,9: mean 5, squared deviations sum 32, 32/7.
        assert!(close(std_dev(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]).unwrap(), (32.0_f64 / 7.0).sqrt()));
        assert_eq!(std_dev(&[1.0]), None);
    }

    #[test]
    fn percentiles_interpolate() {
        let xs = [15.0, 20.0, 35.0, 40.0, 50.0];
        // Ranks 0..4: p25 → rank 1 → 20; p75 → rank 3 → 40; p90 → rank 3.6 → 40 + 0.6·10 = 46.
        assert_eq!(percentile(&xs, 0.0), Some(15.0));
        assert_eq!(percentile(&xs, 25.0), Some(20.0));
        assert_eq!(percentile(&xs, 50.0), Some(35.0));
        assert_eq!(percentile(&xs, 75.0), Some(40.0));
        assert!(close(percentile(&xs, 90.0).unwrap(), 46.0));
        assert_eq!(percentile(&xs, 100.0), Some(50.0));
        assert_eq!(percentile(&xs, 101.0), None);
    }

    #[test]
    fn rolling_median_trails() {
        let xs = [10.0, 30.0, 20.0, 50.0, 40.0, 100.0];
        // Window 3: [10], [10,30], [10,30,20], [30,20,50], [20,50,40], [50,40,100].
        assert_eq!(rolling_median(&xs, 3), [10.0, 20.0, 20.0, 30.0, 40.0, 50.0]);
        assert_eq!(rolling_median(&xs, 1), xs);
    }

    #[test]
    fn ewma_weights_the_newest() {
        // λ = 0.3 from the first value: 10; 0.3·20 + 0.7·10 = 13; 0.3·10 + 0.7·13 = 12.1.
        let e = ewma(&[10.0, 20.0, 10.0], 0.3, None);
        assert!(close(e[0], 10.0) && close(e[1], 13.0) && close(e[2], 12.1));
        // With a start of 0: 3, 0.3·20 + 0.7·3 = 8.1.
        let e = ewma(&[10.0, 20.0], 0.3, Some(0.0));
        assert!(close(e[0], 3.0) && close(e[1], 8.1));
        assert!(ewma(&[], 0.3, None).is_empty());
    }

    #[test]
    fn cusum_catches_a_slow_slide() {
        // k = 0.5: z = 0, −1, −1, −1, −1, 2 → S = 0, 0.5, 1.0, 1.5, 2.0, 0 (max(0, 2 − 2 − 0.5)).
        assert_eq!(cusum_down(&[0.0, -1.0, -1.0, -1.0, -1.0, 2.0], 0.5), [0.0, 0.5, 1.0, 1.5, 2.0, 0.0]);
        // Small dips under k never build up.
        assert!(cusum_down(&[-0.4, -0.4, -0.4, -0.4], 0.5).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn theil_sen_resists_outliers() {
        // y = 2x + 1 with one wild point: Theil–Sen keeps the slope at 2.
        let pts: Vec<(f64, f64)> =
            (0..8).map(|x| (x as f64, if x == 5 { 100.0 } else { 2.0 * x as f64 + 1.0 })).collect();
        let (s, b) = theil_sen_slope(&pts).unwrap();
        assert!(close(s, 2.0) && close(b, 1.0), "{s} {b}");
        let t = theil_sen(&pts, 6, 42).unwrap();
        assert!(close(t.slope, 2.0) && t.lo <= 2.0 && t.hi >= 2.0, "{t:?}");
        assert_eq!(t.direction(), Direction::Up);
        // The same seed gives the same interval; too few points give none.
        assert_eq!(theil_sen(&pts, 6, 42), Some(t));
        assert_eq!(theil_sen(&pts[..5], 6, 42), None);
    }

    #[test]
    fn noise_reads_as_steady() {
        // No trend: alternating values. The interval includes zero.
        let pts: Vec<(f64, f64)> = (0..10).map(|x| (x as f64, if x % 2 == 0 { 10.0 } else { 12.0 })).collect();
        let t = theil_sen(&pts, 6, 7).unwrap();
        assert_eq!(t.direction(), Direction::Steady, "{t:?}");
        let down: Vec<(f64, f64)> = (0..8).map(|x| (x as f64, 50.0 - 3.0 * x as f64)).collect();
        assert_eq!(theil_sen(&down, 6, 7).unwrap().direction(), Direction::Down);
        assert_eq!(z_scores(&[12.0, 8.0, 10.0], 10.0, 2.0), [1.0, -1.0, 0.0]);
        assert_eq!(z_scores(&[3.0], 3.0, 0.0), [0.0]);
    }

    #[test]
    fn the_generator_is_reproducible() {
        let (mut a, mut b) = (Rng::new(1), Rng::new(1));
        let xs: Vec<u64> = (0..5).map(|_| a.next_u64()).collect();
        assert_eq!(xs, (0..5).map(|_| b.next_u64()).collect::<Vec<_>>());
        assert!((0..1000).all(|_| a.below(6) < 6));
    }
}
