//! Subject areas (COLLEGE_PREP §2.1): a fixed vocabulary of labels in this order. It carries no
//! amounts, no required or recommended flags and no ordering by importance. A subject gets an area
//! only when the guardian picks one; Hearth never guesses it.

/// Key and label, in the fixed order every view uses.
pub const AREAS: &[(&str, &str)] = &[
    ("english", "English"),
    ("mathematics", "Math"),
    ("science", "Science"),
    ("social_studies", "Social studies & history"),
    ("world_language", "World language"),
    ("computer_science", "Computer science"),
    ("arts", "Arts"),
    ("pe_health", "PE & health"),
    ("electives", "Electives"),
    ("other", "Other"),
];

/// The label for an area key, if it is one.
pub fn area_label(key: &str) -> Option<&'static str> {
    AREAS.iter().find(|(k, _)| *k == key).map(|(_, l)| *l)
}

/// Whether `key` is one of the ten area keys.
pub fn is_area(key: &str) -> bool {
    AREAS.iter().any(|(k, _)| *k == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten keys in this exact order, each with only a label: no amounts, flags or weights.
    #[test]
    fn vocabulary_is_fixed_labels_only() {
        let keys: Vec<&str> = AREAS.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            keys,
            [
                "english",
                "mathematics",
                "science",
                "social_studies",
                "world_language",
                "computer_science",
                "arts",
                "pe_health",
                "electives",
                "other"
            ]
        );
        let labels: Vec<&str> = AREAS.iter().map(|(_, l)| *l).collect();
        assert_eq!(
            labels,
            [
                "English",
                "Math",
                "Science",
                "Social studies & history",
                "World language",
                "Computer science",
                "Arts",
                "PE & health",
                "Electives",
                "Other"
            ]
        );
        for (k, l) in AREAS {
            assert!(is_area(k));
            assert_eq!(area_label(k), Some(*l));
            assert!(!l.chars().any(|c| c.is_ascii_digit()), "a label carries no amount: {l}");
        }
        for bad in ["", "math", "Mathematics", "MATHEMATICS", "history", "ncaa"] {
            assert!(!is_area(bad), "{bad}");
            assert_eq!(area_label(bad), None);
        }
        // The migration's CHECK lists exactly these keys, in this order.
        let sql = include_str!("../../migrations/0047_subject_area.sql");
        let quoted = keys.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(",");
        assert!(sql.contains(&quoted), "0047_subject_area.sql CHECK matches AREAS");
    }
}
