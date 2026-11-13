//! Item response theory for adaptive assessment (PROJECT §8.6 phase C).
//!
//! Models: Rasch (1PL, every item has discrimination 1) and 2PL. Ability is estimated by EAP
//! (expected a posteriori) on a fixed grid with a standard-normal prior, which stays finite
//! when every answer is right or wrong; its standard error is the posterior standard deviation.
//! The next item is the unused one with the most Fisher information at the current estimate.
//! Testing stops when the standard error reaches the target, the item limit is hit, or the bank
//! runs out (never before the minimum number of items).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Model {
    Rasch,
    #[serde(rename = "2pl")]
    TwoPl,
}

/// Calibrated parameters for one item: difficulty `b`, discrimination `a` (2PL only).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Params {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<f64>,
    pub b: f64,
}

impl Params {
    pub fn discrimination(&self, model: Model) -> f64 {
        match model {
            Model::Rasch => 1.0,
            Model::TwoPl => self.a.unwrap_or(1.0),
        }
    }
}

/// Probability of a correct answer at ability `theta`.
pub fn p_correct(model: Model, p: Params, theta: f64) -> f64 {
    1.0 / (1.0 + (-p.discrimination(model) * (theta - p.b)).exp())
}

/// Fisher information of an item at `theta`.
pub fn information(model: Model, p: Params, theta: f64) -> f64 {
    let a = p.discrimination(model);
    let pr = p_correct(model, p, theta);
    a * a * pr * (1.0 - pr)
}

/// An ability estimate and its standard error.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Estimate {
    pub theta: f64,
    pub se: f64,
}

const GRID_MIN: f64 = -5.0;
const GRID_MAX: f64 = 5.0;
const GRID_POINTS: usize = 201;

/// EAP estimate from (item parameters, answered correctly) pairs, standard-normal prior.
pub fn estimate(model: Model, responses: &[(Params, bool)]) -> Estimate {
    let step = (GRID_MAX - GRID_MIN) / (GRID_POINTS - 1) as f64;
    let mut weights = Vec::with_capacity(GRID_POINTS);
    // Work in logs so long tests do not underflow.
    for i in 0..GRID_POINTS {
        let theta = GRID_MIN + step * i as f64;
        let mut log = -0.5 * theta * theta;
        for (p, correct) in responses {
            let pr = p_correct(model, *p, theta).clamp(1e-12, 1.0 - 1e-12);
            log += if *correct { pr.ln() } else { (1.0 - pr).ln() };
        }
        weights.push((theta, log));
    }
    let max = weights.iter().map(|w| w.1).fold(f64::NEG_INFINITY, f64::max);
    let (mut sum, mut mean) = (0.0, 0.0);
    for (theta, log) in &weights {
        let w = (log - max).exp();
        sum += w;
        mean += w * theta;
    }
    mean /= sum;
    let var: f64 = weights.iter().map(|(theta, log)| (log - max).exp() * (theta - mean).powi(2)).sum::<f64>() / sum;
    Estimate { theta: mean, se: var.sqrt() }
}

/// Index of the unused item with the most information at `theta` (ties: lowest index).
pub fn next_item(model: Model, bank: &[Params], used: &[bool], theta: f64) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, p) in bank.iter().enumerate() {
        if used.get(i).copied().unwrap_or(false) {
            continue;
        }
        let info = information(model, *p, theta);
        if best.is_none_or(|(_, b)| info > b + 1e-12) {
            best = Some((i, info));
        }
    }
    best.map(|(i, _)| i)
}

/// When to stop testing.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct StopRule {
    pub se_target: f64,
    pub min_items: usize,
    pub max_items: usize,
}

impl Default for StopRule {
    fn default() -> Self {
        StopRule { se_target: 0.3, min_items: 5, max_items: 30 }
    }
}

impl StopRule {
    pub fn done(&self, administered: usize, est: Estimate, bank_left: usize) -> bool {
        bank_left == 0 || administered >= self.max_items || (administered >= self.min_items && est.se <= self.se_target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic pseudo-random numbers (xorshift64*), so simulations are repeatable.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn bank(model: Model, n: usize, rng: &mut Rng) -> Vec<Params> {
        (0..n)
            .map(|_| Params {
                b: -3.0 + 6.0 * rng.next(),
                a: match model {
                    Model::Rasch => None,
                    Model::TwoPl => Some(0.8 + 1.2 * rng.next()),
                },
            })
            .collect()
    }

    /// Run one adaptive test for a simulee with true ability `theta`.
    fn simulate(model: Model, bank: &[Params], theta: f64, rule: StopRule, rng: &mut Rng) -> (Estimate, usize) {
        let mut used = vec![false; bank.len()];
        let mut answers: Vec<(Params, bool)> = Vec::new();
        let mut est = estimate(model, &answers);
        loop {
            let left = used.iter().filter(|u| !**u).count();
            if rule.done(answers.len(), est, left) {
                return (est, answers.len());
            }
            let i = next_item(model, bank, &used, est.theta).expect("an item is left");
            used[i] = true;
            let correct = rng.next() < p_correct(model, bank[i], theta);
            answers.push((bank[i], correct));
            est = estimate(model, &answers);
        }
    }

    #[test]
    fn basics() {
        let p = Params { a: Some(1.5), b: 0.5 };
        assert!((p_correct(Model::TwoPl, p, 0.5) - 0.5).abs() < 1e-12);
        assert!((information(Model::TwoPl, p, 0.5) - 1.5 * 1.5 * 0.25).abs() < 1e-12);
        assert_eq!(p.discrimination(Model::Rasch), 1.0);
        let none = estimate(Model::Rasch, &[]);
        assert!(none.theta.abs() < 1e-9 && (none.se - 1.0).abs() < 0.01, "the prior: {none:?}");
        let all_right: Vec<_> = (0..10).map(|i| (Params { a: None, b: i as f64 / 5.0 }, true)).collect();
        let e = estimate(Model::Rasch, &all_right);
        assert!(e.theta.is_finite() && e.theta > 1.0, "all correct stays finite: {e:?}");
        // The most informative item sits at the current ability.
        let items = [Params { a: None, b: -2.0 }, Params { a: None, b: 0.1 }, Params { a: None, b: 2.0 }];
        assert_eq!(next_item(Model::Rasch, &items, &[false; 3], 0.0), Some(1));
        assert_eq!(next_item(Model::Rasch, &items, &[false, true, false], 0.0), Some(0));
        assert_eq!(next_item(Model::Rasch, &items, &[true; 3], 0.0), None);
    }

    /// The S230 check: simulated tests on synthetic banks recover known abilities.
    #[test]
    fn simulations_recover_known_abilities() {
        for (model, seed) in [(Model::Rasch, 7u64), (Model::TwoPl, 11u64)] {
            let mut rng = Rng(seed);
            let bank = bank(model, 300, &mut rng);
            let rule = StopRule { se_target: 0.3, min_items: 5, max_items: 60 };
            for truth in [-2.0, -1.0, 0.0, 1.0, 2.0] {
                let runs = 30;
                let (mut abs_err, mut covered, mut items) = (0.0, 0, 0);
                for _ in 0..runs {
                    let (est, n) = simulate(model, &bank, truth, rule, &mut rng);
                    abs_err += (est.theta - truth).abs();
                    if (est.theta - truth).abs() <= 2.0 * est.se {
                        covered += 1;
                    }
                    items += n;
                    assert!(est.se <= 0.3 + 1e-9 || n == 60, "stops at the precision target");
                }
                let mae = abs_err / runs as f64;
                assert!(mae < 0.35, "{model:?} theta={truth}: mean error {mae:.3}");
                assert!(covered >= runs * 8 / 10, "{model:?} theta={truth}: only {covered}/{runs} within 2 SE");
                assert!(items / runs < rule.max_items, "{model:?} theta={truth}: {} items on average", items / runs);
            }
        }
    }

    #[test]
    fn stop_rule() {
        let r = StopRule { se_target: 0.3, min_items: 5, max_items: 10 };
        let precise = Estimate { theta: 0.0, se: 0.2 };
        let vague = Estimate { theta: 0.0, se: 0.8 };
        assert!(!r.done(3, precise, 100), "never before the minimum");
        assert!(r.done(5, precise, 100));
        assert!(!r.done(5, vague, 100));
        assert!(r.done(10, vague, 100));
        assert!(r.done(2, vague, 0), "bank exhausted");
    }
}
