//! ULID-backed typed identifiers, serialized as strings.

use std::fmt;
use std::str::FromStr;

/// A fresh ULID string.
pub fn new_id() -> String {
    ulid::Ulid::generate().to_string()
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
}
