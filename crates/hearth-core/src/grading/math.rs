//! Grade math. Blank scores are excluded, never counted as zero.

use std::collections::BTreeMap;

use serde::Serialize;

/// Letter for a percentage: A ≥ 93, A- ≥ 90, B+ ≥ 87, B ≥ 83, B- ≥ 80, C+ ≥ 77, C ≥ 73,
/// C- ≥ 70, D below.
pub fn letter(pct: f64) -> &'static str {
    const TABLE: [(f64, &str); 8] =
        [(93.0, "A"), (90.0, "A-"), (87.0, "B+"), (83.0, "B"), (80.0, "B-"), (77.0, "C+"), (73.0, "C"), (70.0, "C-")];
    TABLE.iter().find(|(min, _)| pct >= *min).map(|(_, l)| *l).unwrap_or("D")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub category: Option<String>,
    pub score: Option<f64>,
    pub max: Option<f64>,
    pub mastery: Option<i64>,
    pub complete: Option<bool>,
}

impl Entry {
    fn scored(&self) -> Option<(f64, f64)> {
        match (self.score, self.max) {
            (Some(s), Some(m)) if m > 0.0 => Some((s, m)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Average {
    pub percent: Option<f64>,
    pub letter: Option<String>,
    pub mastery: Option<f64>,
    pub complete: Option<(u32, u32)>,
    /// What the gradebook card shows ("91% A-", "3.5 / 4", "5 of 6 complete", "–").
    pub display: String,
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn points_pct(entries: &[&Entry]) -> Option<f64> {
    let (s, m) = entries.iter().filter_map(|e| e.scored()).fold((0.0, 0.0), |(a, b), (s, m)| (a + s, b + m));
    (m > 0.0).then(|| s / m * 100.0)
}

/// Weighted percent: each category's earned/possible, combined by weight over the categories
/// that have at least one score (empty categories drop out and the rest are renormalized).
pub fn weighted_pct(weights: &BTreeMap<String, f64>, entries: &[Entry]) -> Option<f64> {
    let mut total_w = 0.0;
    let mut acc = 0.0;
    for (cat, w) in weights {
        let in_cat: Vec<&Entry> = entries.iter().filter(|e| e.category.as_deref() == Some(cat.as_str())).collect();
        if let Some(p) = points_pct(&in_cat) {
            acc += p * w;
            total_w += w;
        }
    }
    (total_w > 0.0).then(|| acc / total_w)
}

pub fn average(scheme: &str, weights: &BTreeMap<String, f64>, entries: &[Entry]) -> Average {
    let pct_avg = |p: Option<f64>, with_letter: bool| match p {
        Some(p) => {
            let p = round1(p);
            let l = letter(p).to_string();
            Average {
                display: if with_letter { format!("{}% {l}", p.round()) } else { format!("{}%", p.round()) },
                percent: Some(p),
                letter: Some(l),
                ..Default::default()
            }
        }
        None => Average { display: "–".into(), ..Default::default() },
    };
    match scheme {
        "weighted" => pct_avg(weighted_pct(weights, entries), true),
        "letter" => pct_avg(points_pct(&entries.iter().collect::<Vec<_>>()), true),
        "points" => {
            let (s, m) = entries.iter().filter_map(|e| e.scored()).fold((0.0, 0.0), |(a, b), (s, m)| (a + s, b + m));
            if m > 0.0 {
                let p = round1(s / m * 100.0);
                Average {
                    percent: Some(p),
                    letter: Some(letter(p).into()),
                    display: format!("{s} / {m}"),
                    ..Default::default()
                }
            } else {
                Average { display: "–".into(), ..Default::default() }
            }
        }
        "mastery4" => {
            let levels: Vec<i64> = entries.iter().filter_map(|e| e.mastery).filter(|l| (1..=4).contains(l)).collect();
            if levels.is_empty() {
                Average { display: "–".into(), ..Default::default() }
            } else {
                let m = round1(levels.iter().sum::<i64>() as f64 / levels.len() as f64);
                Average { mastery: Some(m), display: format!("{m} / 4"), ..Default::default() }
            }
        }
        "complete" => {
            let marked: Vec<bool> = entries.iter().filter_map(|e| e.complete).collect();
            let done = marked.iter().filter(|c| **c).count() as u32;
            let total = entries.len() as u32;
            Average {
                complete: Some((done, total)),
                display: format!("{done} of {total} complete"),
                ..Default::default()
            }
        }
        _ => Average { display: "–".into(), ..Default::default() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(cat: &str, score: Option<f64>, max: f64) -> Entry {
        Entry { category: Some(cat.into()), score, max: Some(max), ..Default::default() }
    }

    #[test]
    fn letter_table() {
        let cases = [
            (100.0, "A"),
            (93.0, "A"),
            (92.9, "A-"),
            (90.0, "A-"),
            (89.0, "B+"),
            (87.0, "B+"),
            (85.0, "B"),
            (80.0, "B-"),
            (78.0, "C+"),
            (75.0, "C"),
            (70.0, "C-"),
            (69.9, "D"),
            (0.0, "D"),
        ];
        for (p, l) in cases {
            assert_eq!(letter(p), l, "{p}");
        }
    }

    #[test]
    fn weighted_with_blanks_and_empty_categories() {
        let w = BTreeMap::from([("Test".into(), 40.0), ("Practice".into(), 30.0), ("Project".into(), 30.0)]);
        // Test 90%, Practice 100% (the blank one excluded), Project empty -> renormalized over 70.
        let entries = vec![e("Test", Some(45.0), 50.0), e("Practice", Some(10.0), 10.0), e("Practice", None, 10.0)];
        let pct = weighted_pct(&w, &entries).unwrap();
        assert!((pct - (90.0 * 40.0 + 100.0 * 30.0) / 70.0).abs() < 1e-9);
        let a = average("weighted", &w, &entries);
        assert_eq!(a.display, "94% A");
        // Nothing scored yet.
        assert_eq!(average("weighted", &w, &[e("Test", None, 50.0)]).display, "–");
        // A blank is not a zero.
        assert_eq!(average("weighted", &w, &[e("Test", Some(0.0), 50.0)]).percent, Some(0.0));
    }

    #[test]
    fn points_letter_mastery_complete() {
        let none = BTreeMap::new();
        let pts = vec![e("x", Some(8.0), 10.0), e("x", Some(9.0), 10.0), e("x", None, 10.0)];
        assert_eq!(average("points", &none, &pts).display, "17 / 20");
        assert_eq!(average("letter", &none, &pts).display, "85% B");
        let m = |l: Option<i64>| Entry { mastery: l, ..Default::default() };
        assert_eq!(average("mastery4", &none, &[m(Some(3)), m(Some(4)), m(None)]).display, "3.5 / 4");
        assert_eq!(average("mastery4", &none, &[m(None)]).display, "–");
        let c = |v: Option<bool>| Entry { complete: v, ..Default::default() };
        let a = average("complete", &none, &[c(Some(true)), c(Some(false)), c(None)]);
        assert_eq!(a.display, "1 of 3 complete");
    }
}
