//! Pseudonymization (AI_INTEGRATION §2): before anything goes to a model, names become "Student A"
//! or "Parent A", dates of birth become ages, and free text is scanned for the household's known
//! names, logins, email addresses and the guardian's private terms (an address, a town).
//!
//! | Found | Sent as | Restored in the answer |
//! |---|---|---|
//! | a student's name, or its first word | `Student A` | yes, as the first name |
//! | a guardian's or co-teacher's name, or its first word | `Parent A`, `Teacher A` | yes |
//! | a login | that person's label | yes |
//! | other words of a name (surnames) | `[name]` | no |
//! | the household's name | `the household` | yes |
//! | an email address | `[email]` | no |
//! | a private term (setting `ai:private_terms:<household>`) | `[private]` | no |
//! | a student's date of birth | `[date of birth]`; a `birthdate` field becomes `age` | no |
//!
//! Letters are kept per household (`ai:aliases:<household>`), append-only, so a student keeps the
//! same letter after a sibling is deleted and cached answers still mean the same child. It runs for
//! every provider, local included: one path, stable cache keys, and a "local" model on another
//! computer gets no names either. When the text already uses "Student A"-style labels, the labels
//! become "Learner", "Guardian" and "Tutor" so they cannot be confused.

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use regex::Regex;
use serde_json::{Map, Value};

use super::types::{ChatRequest, OutputFormat, Part};
use crate::db::Pool;
use crate::{CoreResult, settings};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterStudent {
    pub id: String,
    pub name: String,
    pub birthdate: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterAdult {
    pub id: String,
    pub guardian: bool,
    pub name: String,
    pub login: Option<String>,
}

/// The household's identifying strings.
#[derive(Debug, Clone, Default)]
pub struct Roster {
    pub household_name: String,
    pub students: Vec<RosterStudent>,
    pub adults: Vec<RosterAdult>,
    pub private_terms: Vec<String>,
    /// Person id → letter, append-only.
    pub aliases: BTreeMap<String, String>,
    pub today: NaiveDate,
}

fn aliases_key(household_id: &str) -> String {
    format!("ai:aliases:{household_id}")
}

/// The private terms setting key (addresses, towns, a church: whatever the guardian adds).
pub fn private_terms_key(household_id: &str) -> String {
    format!("ai:private_terms:{household_id}")
}

/// A, B, … Z, AA, AB, …
fn letter(n: usize) -> String {
    let mut n = n + 1;
    let mut s = Vec::new();
    while n > 0 {
        n -= 1;
        s.push(b'A' + (n % 26) as u8);
        n /= 26;
    }
    s.reverse();
    String::from_utf8(s).expect("ascii")
}

impl Roster {
    /// Load the household's people, giving anyone new the next unused letter (saved).
    pub async fn load(pool: &Pool, household_id: &str, today: NaiveDate) -> CoreResult<Roster> {
        let household_name: String =
            sqlx::query_scalar("SELECT name FROM household WHERE id=?").bind(household_id).fetch_one(pool).await?;
        let students: Vec<(String, String, String)> =
            sqlx::query_as("SELECT id, display_name, birthdate FROM student WHERE household_id=? ORDER BY rowid")
                .bind(household_id)
                .fetch_all(pool)
                .await?;
        let adults: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
            "SELECT id, role, display_name, login FROM app_user WHERE household_id=? AND role IN ('guardian','coteacher') ORDER BY rowid",
        )
        .bind(household_id)
        .fetch_all(pool)
        .await?;
        let private_terms: Vec<String> =
            settings::get::<Vec<String>>(pool, &private_terms_key(household_id)).await?.unwrap_or_default();
        let mut aliases: BTreeMap<String, String> =
            settings::get(pool, &aliases_key(household_id)).await?.unwrap_or_default();
        let mut roster = Roster {
            household_name,
            students: students
                .into_iter()
                .map(|(id, name, b)| RosterStudent {
                    id,
                    name,
                    birthdate: NaiveDate::parse_from_str(&b, "%Y-%m-%d").ok(),
                })
                .collect(),
            adults: adults
                .into_iter()
                .map(|(id, role, name, login)| RosterAdult { id, guardian: role == "guardian", name, login })
                .collect(),
            private_terms: private_terms.into_iter().filter(|t| t.trim().chars().count() >= 3).collect(),
            aliases: BTreeMap::new(),
            today,
        };
        // Letters run separately for students and adults; a new person gets the next one never used.
        let mut changed = false;
        let ids: Vec<(String, bool)> = roster
            .students
            .iter()
            .map(|s| (s.id.clone(), true))
            .chain(roster.adults.iter().map(|a| (a.id.clone(), false)))
            .collect();
        for (id, student) in ids {
            if aliases.contains_key(&id) {
                continue;
            }
            let tag = if student { "s:" } else { "a:" };
            let used = aliases.values().filter(|v| v.starts_with(tag)).count();
            aliases.insert(id, format!("{tag}{}", letter(used)));
            changed = true;
        }
        if changed {
            settings::set(pool, &aliases_key(household_id), &aliases).await?;
        }
        roster.aliases = aliases;
        Ok(roster)
    }

    fn letter_of(&self, id: &str) -> Option<&str> {
        self.aliases.get(id).map(|v| &v[2..])
    }
}

/// What the leak scanner found (never the text itself).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeakKind {
    Name,
    Login,
    Birthdate,
    Email,
    PrivateTerm,
}

pub struct LeakScanner {
    terms: Vec<(Regex, LeakKind)>,
}

impl LeakScanner {
    /// The first identifying string in `s`, by kind.
    pub fn find(&self, s: &str) -> Option<LeakKind> {
        self.terms.iter().find(|(re, _)| re.is_match(s)).map(|(_, k)| *k)
    }
}

const EMAIL: &str = r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)+";

fn word_re(terms: &[String]) -> Option<Regex> {
    let mut t: Vec<&String> = terms.iter().filter(|t| !t.trim().is_empty()).collect();
    if t.is_empty() {
        return None;
    }
    // Longest first, so "June Carter" wins over "June".
    t.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
    t.dedup();
    let alts: Vec<String> = t.iter().map(|s| regex::escape(s.trim())).collect();
    Regex::new(&format!(r"(?i)\b(?:{})\b", alts.join("|"))).ok()
}

fn birth_strings(d: NaiveDate) -> Vec<String> {
    vec![
        d.format("%Y-%m-%d").to_string(),
        d.format("%-m/%-d/%Y").to_string(),
        d.format("%m/%d/%Y").to_string(),
        d.format("%B %-d, %Y").to_string(),
    ]
}

fn age(b: NaiveDate, today: NaiveDate) -> u32 {
    let mut y = today.year() - b.year();
    if (today.month(), today.day()) < (b.month(), b.day()) {
        y -= 1;
    }
    y.max(0) as u32
}

/// Masks one request's text and restores the answer.
pub struct Pseudonymizer {
    /// Lower-cased term → replacement.
    forward: BTreeMap<String, String>,
    forward_re: Option<Regex>,
    births: Vec<String>,
    private: Option<Regex>,
    email: Regex,
    /// Label → name to restore.
    reverse: BTreeMap<String, String>,
    reverse_re: Option<Regex>,
    labels: Vec<String>,
    student_labels: BTreeMap<String, String>,
    ages: BTreeMap<String, u32>,
    today: NaiveDate,
    scanner: LeakScanner,
}

fn words(name: &str) -> Vec<&str> {
    name.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect()
}

impl Pseudonymizer {
    /// `source_text` is the text to be sent, so labels already in it are not reused.
    pub fn new(r: &Roster, source_text: &str) -> Self {
        let taken = Regex::new(r"\b(?:Student|Parent|Teacher) [A-Z]{1,2}\b").expect("label").is_match(source_text);
        let (sp, gp, tp) = if taken { ("Learner", "Guardian", "Tutor") } else { ("Student", "Parent", "Teacher") };

        let mut forward: BTreeMap<String, String> = BTreeMap::new();
        let mut reverse: BTreeMap<String, String> = BTreeMap::new();
        let mut student_labels = BTreeMap::new();
        let mut ages = BTreeMap::new();
        let mut name_terms: Vec<String> = vec![];
        let mut login_terms: Vec<String> = vec![];
        // First words shared by two people cannot be restored to one of them.
        let mut first_count: BTreeMap<String, usize> = BTreeMap::new();
        for n in r.students.iter().map(|s| &s.name).chain(r.adults.iter().map(|a| &a.name)) {
            if let Some(w) = words(n).first() {
                *first_count.entry(w.to_lowercase()).or_default() += 1;
            }
        }
        let mut person = |id: &str, name: &str, prefix: &str, login: Option<&str>| {
            let Some(l) = r.letter_of(id) else { return };
            let label = format!("{prefix} {l}");
            let ws = words(name);
            let first = ws.first().copied().unwrap_or(name);
            forward.insert(name.trim().to_lowercase(), label.clone());
            name_terms.push(name.trim().to_string());
            if first.chars().count() >= 2 {
                let shared = first_count.get(&first.to_lowercase()).copied().unwrap_or(0) > 1;
                forward.insert(first.to_lowercase(), if shared { "[name]".into() } else { label.clone() });
                name_terms.push(first.to_string());
            }
            for w in ws.iter().skip(1).filter(|w| w.chars().count() >= 3) {
                forward.entry(w.to_lowercase()).or_insert_with(|| "[name]".into());
                name_terms.push(w.to_string());
            }
            if let Some(lg) = login.filter(|l| l.chars().count() >= 3) {
                forward.insert(lg.to_lowercase(), label.clone());
                login_terms.push(lg.to_string());
            }
            reverse.insert(label, first.to_string());
        };
        for s in &r.students {
            person(&s.id, &s.name, sp, None);
            if let Some(l) = r.letter_of(&s.id) {
                student_labels.insert(s.id.clone(), format!("{sp} {l}"));
            }
            if let Some(b) = s.birthdate {
                ages.insert(s.id.clone(), age(b, r.today));
            }
        }
        for a in &r.adults {
            person(&a.id, &a.name, if a.guardian { gp } else { tp }, a.login.as_deref());
        }
        if r.household_name.trim().chars().count() >= 3 {
            forward.insert(r.household_name.trim().to_lowercase(), "the household".into());
            name_terms.push(r.household_name.trim().to_string());
            reverse.insert("the household".into(), r.household_name.trim().to_string());
        }
        let births: Vec<String> = r.students.iter().filter_map(|s| s.birthdate).flat_map(birth_strings).collect();

        let keys: Vec<String> = forward.keys().cloned().collect();
        let forward_re = word_re(&keys);
        let mut labels: Vec<String> = reverse.keys().cloned().collect();
        labels.sort_by_key(|s| std::cmp::Reverse(s.len()));
        let reverse_re = if labels.is_empty() {
            None
        } else {
            Regex::new(&format!(r"\b(?:{})\b", labels.iter().map(|l| regex::escape(l)).collect::<Vec<_>>().join("|")))
                .ok()
        };
        let mut terms = vec![];
        if let Some(re) = word_re(&name_terms) {
            terms.push((re, LeakKind::Name));
        }
        if let Some(re) = word_re(&login_terms) {
            terms.push((re, LeakKind::Login));
        }
        if !births.is_empty() {
            let re = Regex::new(&births.iter().map(|b| regex::escape(b)).collect::<Vec<_>>().join("|")).expect("dates");
            terms.push((re, LeakKind::Birthdate));
        }
        terms.push((Regex::new(EMAIL).expect("email"), LeakKind::Email));
        let private = word_re(&r.private_terms);
        if let Some(re) = &private {
            terms.push((re.clone(), LeakKind::PrivateTerm));
        }
        Pseudonymizer {
            forward,
            forward_re,
            births,
            private,
            email: Regex::new(EMAIL).expect("email"),
            reverse,
            reverse_re,
            labels,
            student_labels,
            ages,
            today: r.today,
            scanner: LeakScanner { terms },
        }
    }

    /// The label for a student ("Student A").
    pub fn label(&self, student_id: &str) -> Option<String> {
        self.student_labels.get(student_id).cloned()
    }

    /// A student's age today.
    pub fn age(&self, student_id: &str) -> Option<u32> {
        self.ages.get(student_id).copied()
    }

    pub fn mask_text(&self, s: &str) -> String {
        let mut out = self.email.replace_all(s, "[email]").into_owned();
        if let Some(re) = &self.private {
            out = re.replace_all(&out, "[private]").into_owned();
        }
        for b in &self.births {
            out = out.replace(b, "[date of birth]");
        }
        if let Some(re) = &self.forward_re {
            out = re
                .replace_all(&out, |c: &regex::Captures| {
                    self.forward.get(&c[0].to_lowercase()).cloned().unwrap_or_else(|| "[name]".into())
                })
                .into_owned();
        }
        out
    }

    /// Every string in a JSON value; a `birthdate` / `birthDate` / `dob` field becomes `age`.
    pub fn mask_value(&self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.mask_text(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.mask_value(x)),
            Value::Object(m) => {
                let mut out = Map::new();
                for (k, mut x) in std::mem::take(m) {
                    if matches!(k.as_str(), "birthdate" | "birthDate" | "birth_date" | "dob") {
                        if let Some(d) = x.as_str().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) {
                            out.insert("age".into(), Value::from(age(d, self.today)));
                        }
                        continue;
                    }
                    let k = self.mask_text(&k);
                    self.mask_value(&mut x);
                    out.insert(k, x);
                }
                *m = out;
            }
            _ => {}
        }
    }

    /// The system prompt, every text part, tool specs, tool calls and results, and the output schema.
    pub fn mask_request(&self, r: &mut ChatRequest) {
        if let Some(s) = &r.system {
            r.system = Some(self.mask_text(s));
        }
        for m in &mut r.messages {
            for p in &mut m.parts {
                match p {
                    Part::Text(t) => *t = self.mask_text(t),
                    Part::Image { .. } => {}
                    Part::ToolUse { input, .. } => self.mask_value(input),
                    Part::ToolResult { content, .. } => *content = self.mask_text(content),
                }
            }
        }
        for t in &mut r.tools {
            t.description = self.mask_text(&t.description);
            self.mask_value(&mut t.parameters);
        }
        if let OutputFormat::JsonSchema { schema, .. } = &mut r.output {
            self.mask_value(schema);
        }
    }

    pub fn unmask_text(&self, s: &str) -> String {
        match &self.reverse_re {
            Some(re) => re
                .replace_all(s, |c: &regex::Captures| self.reverse.get(&c[0]).cloned().unwrap_or_default())
                .into_owned(),
            None => s.to_string(),
        }
    }

    pub fn unmask_value(&self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.unmask_text(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.unmask_value(x)),
            Value::Object(m) => m.values_mut().for_each(|x| self.unmask_value(x)),
            _ => {}
        }
    }

    /// Restores a streamed answer piece by piece.
    pub fn restorer(&self) -> Restorer<'_> {
        Restorer { p: self, raw: String::new() }
    }

    pub fn scanner(&self) -> &LeakScanner {
        &self.scanner
    }

    /// A trailing part of `s` that could still become a label ("Stu", "Student ").
    fn held_back(&self, s: &str) -> usize {
        let mut held = 0;
        for l in &self.labels {
            for n in (1..l.len()).rev() {
                if l.is_char_boundary(n) && s.ends_with(&l[..n]) {
                    held = held.max(n);
                    break;
                }
            }
        }
        // "Student A" might continue as "Student AB".
        if self.labels.iter().any(|l| s.ends_with(l.as_str())) {
            held = held.max(self.labels.iter().filter(|l| s.ends_with(l.as_str())).map(|l| l.len()).max().unwrap_or(0));
        }
        held
    }
}

/// Builds the restored text of a streamed answer. Each `push` returns the whole restored text so
/// far, holding back a trailing piece that may be the start of a label.
pub struct Restorer<'a> {
    p: &'a Pseudonymizer,
    raw: String,
}

impl Restorer<'_> {
    pub fn push(&mut self, delta: &str) -> String {
        self.raw.push_str(delta);
        let keep = self.raw.len() - self.p.held_back(&self.raw);
        self.p.unmask_text(&self.raw[..keep])
    }

    pub fn finish(self) -> String {
        self.p.unmask_text(&self.raw)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::ai::mock::{MockProvider, MockReply};
    use crate::ai::provider::{Cleared, Provider};
    use crate::ai::types::*;
    use crate::ai::{DataClass, Locality};
    use crate::db::open_in_memory;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn roster() -> Roster {
        Roster {
            household_name: "Demo Homeschool".into(),
            students: vec![
                RosterStudent { id: "s-eli".into(), name: "Eli Carter".into(), birthdate: Some(d("2016-03-14")) },
                RosterStudent { id: "s-june".into(), name: "June Carter".into(), birthdate: Some(d("2018-09-02")) },
            ],
            adults: vec![RosterAdult {
                id: "u-nick".into(),
                guardian: true,
                name: "Nick Carter".into(),
                login: Some("nick".into()),
            }],
            private_terms: vec!["12 Oak Lane".into()],
            aliases: [("s-eli", "s:A"), ("s-june", "s:B"), ("u-nick", "a:A")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            today: d("2026-11-13"),
        }
    }

    /// S294 check: no real name, login, email, address or date of birth reaches the provider.
    #[tokio::test]
    async fn no_real_name_reaches_the_mock_provider() {
        let r = roster();
        let mut req = ChatRequest {
            meta: RequestMeta { prompt_key: "p@1".into(), feature_key: "test_echo".into() },
            model: "m".into(),
            system: Some(
                "You help the Demo Homeschool family. Nick Carter (login nick, nick@example.com) asks.".into(),
            ),
            messages: vec![Message {
                role: Role::User,
                parts: vec![
                    Part::Text(
                        "Eli's essay is late; JUNE helped. Eli Carter was born 2016-03-14. We live at 12 Oak Lane."
                            .into(),
                    ),
                    Part::ToolResult { id: "t1".into(), content: "June Carter: 3 of 4".into(), is_error: false },
                ],
            }],
            tools: vec![ToolSpec {
                name: "lookup".into(),
                description: "Look up Eli's grades".into(),
                parameters: json!({ "type": "object", "properties": { "student": { "type": "string", "description": "e.g. June" } } }),
            }],
            output: OutputFormat::JsonSchema {
                name: "x".into(),
                schema: json!({ "type": "object", "description": "About Eli", "properties": { "student": { "const": "Eli Carter", "birthdate": "2016-03-14" } } }),
            },
            max_tokens: 64,
            timeout: Duration::from_secs(5),
        };
        let p = Pseudonymizer::new(&r, &serde_json::to_string(&req).unwrap());
        p.mask_request(&mut req);
        let m = MockProvider::new("mock", Locality::Cloud)
            .on("p@1", [MockReply::Text("Student A's essay; Student B helped. Parent A asked.".into())]);
        let out = m.chat(Cleared::new(req, DataClass::D2, Locality::Cloud), None).await.unwrap();
        let seen = m.seen_text();
        for leak in [
            "Eli",
            "June",
            "JUNE",
            "Carter",
            "Nick",
            "nick",
            "example.com",
            "Oak Lane",
            "2016-03-14",
            "Demo Homeschool",
        ] {
            assert!(!seen.contains(leak), "{leak} reached the provider: {seen}");
        }
        for kept in [
            "Student A",
            "Student B",
            "Parent A",
            "[email]",
            "[private]",
            "[date of birth]",
            "the household",
            "\"age\":10",
        ] {
            assert!(seen.contains(kept), "{kept} missing: {seen}");
        }
        assert_eq!(p.scanner().find(&seen), None, "the scanner finds nothing left");
        assert_eq!(p.unmask_text(&out.text), "Eli's essay; June helped. Nick asked.");
        assert_eq!(
            (p.label("s-eli").as_deref(), p.age("s-eli"), p.age("s-june")),
            (Some("Student A"), Some(10), Some(8))
        );
    }

    #[test]
    fn longest_name_first_and_surnames_dropped() {
        let p = Pseudonymizer::new(&roster(), "");
        assert_eq!(p.mask_text("June Carter and June and Carter"), "Student B and Student B and [name]");
    }

    #[test]
    fn label_collision_switches_prefix() {
        let source = "Compare with Student A from last year.";
        let p = Pseudonymizer::new(&roster(), source);
        assert_eq!(p.mask_text("Eli"), "Learner A");
        assert_eq!(p.mask_text("Nick"), "Guardian A");
        assert_eq!(p.unmask_text("Learner A and Student A"), "Eli and Student A");
    }

    #[test]
    fn shared_first_names_are_not_restored_to_one_person() {
        let mut r = roster();
        r.adults.push(RosterAdult { id: "u-eli".into(), guardian: false, name: "Eli Stone".into(), login: None });
        r.aliases.insert("u-eli".into(), "a:B".into());
        let p = Pseudonymizer::new(&r, "");
        assert_eq!(p.mask_text("Eli"), "[name]");
        assert_eq!(p.mask_text("Eli Carter and Eli Stone"), "Student A and Teacher B");
    }

    #[test]
    fn restorer_holds_partial_label() {
        let p = Pseudonymizer::new(&roster(), "");
        let mut r = p.restorer();
        let mut seen = vec![];
        for piece in ["Hel", "lo Stu", "dent", " A", "! Bye"] {
            seen.push(r.push(piece));
        }
        assert!(seen.iter().all(|s| !s.contains("Stu")), "{seen:?}");
        assert_eq!(seen.last().unwrap(), "Hello Eli! Bye");
        assert_eq!(r.finish(), "Hello Eli! Bye");
    }

    #[test]
    fn scanner_finds_injected_name_kind_only() {
        let p = Pseudonymizer::new(&roster(), "");
        assert_eq!(p.scanner().find("ask eli about it"), Some(LeakKind::Name));
        assert_eq!(p.scanner().find("write to a@b.org"), Some(LeakKind::Email));
        assert_eq!(p.scanner().find("born 3/14/2016"), Some(LeakKind::Birthdate));
        assert_eq!(p.scanner().find("near 12 oak lane"), Some(LeakKind::PrivateTerm));
        assert_eq!(p.scanner().find("Student A did well"), None);
    }

    #[tokio::test]
    async fn aliases_stable_after_student_deleted() {
        let pool = open_in_memory().await.unwrap();
        let w = crate::scheduler::testkit::week(&pool).await;
        let h = w.actor.household_id.clone();
        let today = d("2026-11-13");
        let first = Roster::load(&pool, &h, today).await.unwrap();
        let p = Pseudonymizer::new(&first, "");
        let (eli, june) = (p.label(&w.eli).unwrap(), p.label(&w.june).unwrap());
        assert_ne!(eli, june);
        // Remove Eli: June keeps her letter, and a new student gets a letter never used.
        sqlx::query("PRAGMA foreign_keys=OFF").execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM student WHERE id=?").bind(&w.eli).execute(&pool).await.unwrap();
        let id = crate::ids::new_id();
        sqlx::query("INSERT INTO student (id, household_id, display_name, birthdate, color, created_at, updated_at) VALUES (?,?,?,?,?,?,?)")
            .bind(&id)
            .bind(&h)
            .bind("Ruth")
            .bind("2020-01-01")
            .bind("teal")
            .bind("2026-11-13T00:00:00Z")
            .bind("2026-11-13T00:00:00Z")
            .execute(&pool)
            .await
            .unwrap();
        let again = Roster::load(&pool, &h, today).await.unwrap();
        let p2 = Pseudonymizer::new(&again, "");
        assert_eq!(p2.label(&w.june).unwrap(), june);
        let ruth = p2.label(&id).unwrap();
        assert!(ruth != eli && ruth != june, "{ruth}");
    }
}
