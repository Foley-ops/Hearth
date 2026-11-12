//! Who is acting: every service function takes an `Actor`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Student,
    Coteacher,
    Guardian,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Guardian => "guardian",
            Role::Coteacher => "coteacher",
            Role::Student => "student",
        }
    }

    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "guardian" => Some(Role::Guardian),
            "coteacher" => Some(Role::Coteacher),
            "student" => Some(Role::Student),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    pub user_id: String,
    pub role: Role,
    pub household_id: String,
    pub student_id: Option<String>,
}

use crate::{CoreError, CoreResult};

impl Actor {
    pub fn is_guardian(&self) -> bool {
        self.role == Role::Guardian
    }

    pub fn is_student(&self) -> bool {
        self.role == Role::Student
    }

    /// Guardians only.
    pub fn require_guardian(&self) -> CoreResult<()> {
        if self.is_guardian() { Ok(()) } else { Err(CoreError::forbidden("guardian only")) }
    }

    /// Guardians and co-teachers (any adult in the household).
    pub fn require_adult(&self) -> CoreResult<()> {
        if self.is_student() { Err(CoreError::forbidden("not available to students")) } else { Ok(()) }
    }

    /// Any signed-in member of `household_id`.
    pub fn require_member(&self, household_id: &str) -> CoreResult<()> {
        if self.household_id == household_id { Ok(()) } else { Err(CoreError::not_found("household")) }
    }

    /// Students may act only on their own id; adults on any student of the household
    /// (household ownership is checked by the service when it loads the row).
    pub fn require_student_scope(&self, student_id: &str) -> CoreResult<()> {
        match self.role {
            Role::Student if self.student_id.as_deref() == Some(student_id) => Ok(()),
            Role::Student => Err(CoreError::forbidden("students can only see their own work")),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor(role: Role, student: Option<&str>) -> Actor {
        Actor { user_id: "u".into(), role, household_id: "h".into(), student_id: student.map(Into::into) }
    }

    #[test]
    fn student_scope() {
        let s = actor(Role::Student, Some("eli"));
        assert!(s.require_guardian().is_err());
        assert!(s.require_adult().is_err());
        assert!(s.require_student_scope("eli").is_ok());
        assert!(matches!(s.require_student_scope("june"), Err(CoreError::Forbidden(_))));
        assert!(s.require_member("h").is_ok());
        assert!(s.require_member("other").is_err());
        let g = actor(Role::Guardian, None);
        assert!(g.require_guardian().is_ok());
        assert!(g.require_student_scope("june").is_ok());
        let c = actor(Role::Coteacher, None);
        assert!(c.require_guardian().is_err());
        assert!(c.require_adult().is_ok());
    }
}
