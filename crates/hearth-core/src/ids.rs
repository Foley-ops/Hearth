//! ULID-backed typed identifiers, serialized as strings.

use std::fmt;
use std::str::FromStr;
use std::sync::Mutex;

/// One generator per process, so ids sort in the order they were made (ADR-007).
/// `Ulid::generate()` draws fresh random bits on every call, so two ids made in the same
/// millisecond sort at random; rows stored in the same second (`created_at` has second
/// precision) and listed `ORDER BY created_at, id` then came back out of order (a submission's
/// photos reaching the model swapped). Within one millisecond the generator increments the
/// previous id instead.
static IDS: Mutex<ulid::Generator> = Mutex::new(ulid::Generator::new());

/// A fresh ULID string, greater than every id this process made before it.
pub fn new_id() -> String {
    let mut ids = IDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // 2^80 ids in one millisecond would carry into the next one.
    let id = ids.generate().unwrap_or_else(|overflow| overflow.commit_overflow_random());
    id.to_string()
}

macro_rules! typed_id {
    ($($name:ident),* $(,)?) => {$(
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn new() -> Self { Self(new_id()) }
            pub fn as_str(&self) -> &str { &self.0 }
        }

        impl Default for $name {
            fn default() -> Self { Self::new() }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.0) }
        }

        impl FromStr for $name {
            type Err = crate::CoreError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                ulid::Ulid::from_string(s)
                    .map(|u| Self(u.to_string()))
                    .map_err(|_| crate::CoreError::invalid("id", format!("not a valid id: {s}")))
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String { id.0 }
        }
    )*};
}

typed_id!(
    HouseholdId,
    StudentId,
    UserId,
    SessionId,
    TermId,
    BreakId,
    SubjectId,
    CourseId,
    UnitId,
    LessonId,
    CategoryId,
    BlockId,
    RhythmId,
    AssignmentId,
    SubmissionId,
    AttachmentId,
    GradeId,
    BookId,
    ReadingEntryId,
    TextbookId,
    NodeId,
    PortfolioItemId,
    RequirementId,
    TaskId,
    WindowId,
    PackId,
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_string_and_json() {
        let id = StudentId::new();
        let parsed: StudentId = id.to_string().parse().unwrap();
        assert_eq!(id, parsed);
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{id}\""));
        let back: StudentId = serde_json::from_str(&json).unwrap();
        assert_eq!(back, id);
        assert!("not-an-id".parse::<StudentId>().is_err());
    }

    /// Ids made one after another sort in the order they were made, also within one millisecond
    /// (rows stored in the same second are listed `ORDER BY created_at, id`).
    #[test]
    fn ids_sort_in_the_order_they_were_made() {
        let ids: Vec<String> = (0..10_000).map(|_| new_id()).collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]), "an id sorted before the one made just before it");
        let threads: Vec<_> =
            (0..4).map(|_| std::thread::spawn(|| (0..2_000).map(|_| new_id()).collect::<Vec<_>>())).collect();
        for t in threads {
            let made = t.join().unwrap();
            assert!(made.windows(2).all(|w| w[0] < w[1]), "ids made on one thread sort in order");
        }
    }
}
