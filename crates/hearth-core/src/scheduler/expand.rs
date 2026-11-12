//! Recurrence expansion (RFC 5545 RRULE) in the household time zone.

use chrono_tz::Tz;
use rrule::RRuleSet;

use crate::time::{UtcTime, to_local};
use crate::{CoreError, CoreResult};

/// Build an RRULE set anchored at `start` (wall-clock time in `tz`, so 8:00 stays 8:00 across
/// DST changes).
pub fn parse_set(rrule: &str, start: UtcTime, tz: Tz) -> CoreResult<RRuleSet> {
    let local = to_local(start, tz);
    let text = format!("DTSTART;TZID={}:{}\nRRULE:{}", tz.name(), local.format("%Y%m%dT%H%M%S"), rrule);
    text.parse::<RRuleSet>().map_err(|e| CoreError::invalid("rrule", format!("Repeat rule is not valid: {e}")))
}
