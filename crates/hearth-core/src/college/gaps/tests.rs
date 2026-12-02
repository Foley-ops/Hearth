use chrono::NaiveDate;

use super::*;
use crate::college::{Requirement, ResultRef, Target, TargetRecord};

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
}

/// A completed high-school line of 2025–26 in `area`, its id also its title.
fn line(id: &str, area: Option<&str>, credits: f64) -> LineFact {
    LineFact {
        id: id.into(),
        title: id.into(),
        school_year: "2025–26".into(),
        area: area.map(Into::into),
        credits,
        completed: true,
        is_lab: false,
        course_id: None,
        counts_for_hs: true,
    }
}

impl LineFact {
    fn going(mut self) -> Self {
        self.completed = false;
        self.school_year = "2026–27".into();
        self
    }
    fn lab(mut self) -> Self {
        self.is_lab = true;
        self
    }
    fn not_hs(mut self) -> Self {
        self.counts_for_hs = false;
        self.school_year = "2023–24".into();
        self
    }
    fn of_course(mut self, course: &str) -> Self {
        self.course_id = Some(course.into());
        self
    }
}

fn row(id: &str, kind: &str) -> Requirement {
    Requirement {
        id: id.into(),
        target_id: "t1".into(),
        kind: kind.into(),
        area: None,
        lab: false,
        label: String::new(),
        required_units: None,
        recommended_units: None,
        policy: None,
        ready: false,
        note: String::new(),
        source_url: None,
        checked_on: None,
        position: 0,
    }
}

fn area(id: &str, key: &str, required: Option<f64>, recommended: Option<f64>) -> Requirement {
    Requirement { area: Some(key.into()), required_units: required, recommended_units: recommended, ..row(id, "area") }
}

fn lab(id: &str, required: f64) -> Requirement {
    Requirement { lab: true, ..area(id, "science", Some(required), None) }
}

fn named(id: &str, kind: &str, label: &str, policy: Option<&str>) -> Requirement {
    Requirement { label: label.into(), policy: policy.map(Into::into), ..row(id, kind) }
}

fn target(rows: Vec<Requirement>, notes: &str, checked_on: &str) -> TargetRecord {
    TargetRecord {
        target: Target {
            id: "t1".into(),
            student_id: "eli".into(),
            name: "Sample State University".into(),
            entry_term: "Fall 2029".into(),
            source_url: "https://admissions.example.edu/homeschool".into(),
            checked_on: checked_on.into(),
            cds_year: String::new(),
            notes: notes.into(),
            position: 0,
            updated_at: String::new(),
        },
        requirements: rows,
    }
}

fn to_line(req: &str, line: &str) -> LinkFact {
    LinkFact { requirement_id: req.into(), transcript_entry_id: Some(line.into()), ..Default::default() }
}

fn to_course(req: &str, course: &str, title: &str) -> LinkFact {
    LinkFact {
        requirement_id: req.into(),
        course_id: Some(course.into()),
        course_title: Some(title.into()),
        ..Default::default()
    }
}

fn to_result(req: &str, result: &str) -> LinkFact {
    LinkFact { requirement_id: req.into(), external_result_id: Some(result.into()), ..Default::default() }
}

fn result(id: &str, name: &str, on: &str) -> ResultRef {
    ResultRef { id: id.into(), test_name: name.into(), taken_on: on.into() }
}

struct Case {
    name: &'static str,
    rows: Vec<Requirement>,
    lines: Vec<LineFact>,
    links: Vec<LinkFact>,
    results: Vec<ResultRef>,
    notes: &'static str,
    checked_on: &'static str,
    check: fn(&TargetGaps),
}

impl Default for Case {
    fn default() -> Self {
        Case {
            name: "",
            rows: vec![],
            lines: vec![],
            links: vec![],
            results: vec![],
            notes: "",
            checked_on: "2026-11-30",
            check: |_| {},
        }
    }
}

fn cell<'a>(g: &'a TargetGaps, id: &str) -> &'a Cell {
    g.cells.iter().find(|c| c.requirement_id.as_deref() == Some(id)).unwrap_or_else(|| panic!("no cell {id}"))
}

fn titles(c: &Cell) -> Vec<(&str, Via)> {
    c.evidence.counted.iter().map(|x| (x.title.as_str(), x.via)).collect()
}

/// COLLEGE_PREP §4.4, one case per rule of the state table, with the evidence each cell carries.
#[test]
fn cells() {
    let cases = vec![
        Case {
            name: "area met",
            rows: vec![area("en", "english", Some(4.0), None)],
            lines: vec![
                line("English 9", Some("english"), 1.0),
                line("English 10", Some("english"), 1.0),
                line("English 11", Some("english"), 1.0),
                line("English 12", Some("english"), 1.0),
                line("Algebra I", Some("mathematics"), 1.0),
            ],
            check: |g| {
                let c = cell(g, "en");
                assert_eq!((c.state, c.text.as_str(), c.required), (State::Met, "Met · 4 of 4", true));
                assert_eq!(c.label, "English");
                assert_eq!(c.recommended, None);
                assert_eq!(c.evidence.sentence, "4 earned + 0 in progress = 4 of 4 required. Met.");
                assert_eq!(c.evidence.counted.len(), 4, "Algebra I is not English");
                assert!(c.evidence.counted.iter().all(|x| x.via == Via::Matched && x.completed));
                assert_eq!(c.evidence.source_url, "https://admissions.example.edu/homeschool");
                assert_eq!(c.evidence.checked_on, "2026-11-30");
                assert!(g.still_to_go.is_empty() && g.still_to_go_sentence.is_none());
                assert_eq!(g.notes, None, "no notes, no notes cell");
                assert!(!g.stale);
            },
            ..Default::default()
        },
        Case {
            name: "area short with short n",
            rows: vec![area("en", "english", Some(4.0), None)],
            lines: vec![
                line("English 9", Some("english"), 1.0),
                line("English 10", Some("english"), 1.0),
                line("English 11", Some("english"), 1.0).going(),
            ],
            check: |g| {
                let c = cell(g, "en");
                assert_eq!((c.state, c.text.as_str()), (State::Short, "Short 1 · 2 + 1 in progress of 4"));
                assert_eq!(c.evidence.sentence, "2 earned + 1 in progress = 3 of 4 required. Short 1.");
                let going: Vec<bool> = c.evidence.counted.iter().map(|x| x.completed).collect();
                assert_eq!(going, [true, true, false]);
            },
            ..Default::default()
        },
        Case {
            name: "in-progress lines cover the gap",
            rows: vec![area("ma", "mathematics", Some(3.0), None)],
            lines: vec![
                line("Algebra I", Some("mathematics"), 1.0),
                line("Geometry", Some("mathematics"), 1.0),
                line("Algebra II", Some("mathematics"), 1.0).going(),
            ],
            check: |g| {
                let c = cell(g, "ma");
                assert_eq!((c.state, c.text.as_str()), (State::InProgress, "3 of 3 with 1 in progress"));
                assert_eq!(c.evidence.sentence, "2 earned + 1 in progress = 3 of 3 required. In progress.");
                assert!(g.still_to_go.is_empty(), "covered by in-progress lines");
            },
            ..Default::default()
        },
        Case {
            name: "recommended only is recommended, never short",
            rows: vec![area("ar", "arts", None, Some(1.0)), area("wl", "world_language", None, Some(4.0))],
            lines: vec![line("Drawing", Some("arts"), 0.5)],
            check: |g| {
                let arts = cell(g, "ar");
                assert_eq!(
                    (arts.state, arts.text.as_str(), arts.required),
                    (State::Recommended, "Recommended · 0.5 of 1", false)
                );
                assert_eq!(arts.evidence.sentence, "0.5 earned + 0 in progress = 0.5 of 1 recommended.");
                let wl = cell(g, "wl");
                assert_eq!((wl.state, wl.text.as_str()), (State::Recommended, "Recommended · 0 of 4"));
                assert!(g.cells.iter().all(|c| c.state != State::Short));
                assert!(g.still_to_go.is_empty() && g.still_to_go_sentence.is_none());
            },
            ..Default::default()
        },
        Case {
            name: "required plus recommended on one row",
            rows: vec![area("sc", "science", Some(2.0), Some(3.0)), area("ma", "mathematics", Some(3.0), Some(4.0))],
            lines: vec![
                line("Biology", Some("science"), 1.0),
                line("Chemistry", Some("science"), 1.0),
                line("Algebra I", Some("mathematics"), 1.0),
                line("Geometry", Some("mathematics"), 1.0),
                line("Algebra II", Some("mathematics"), 1.0).going(),
            ],
            check: |g| {
                let sc = cell(g, "sc");
                assert_eq!((sc.state, sc.text.as_str(), sc.required), (State::Met, "Met · 2 of 2", true));
                assert_eq!(sc.recommended.as_deref(), Some("Recommended 3 · 2 so far"));
                let ma = cell(g, "ma");
                assert_eq!((ma.state, ma.text.as_str()), (State::InProgress, "3 of 3 with 1 in progress"));
                assert_eq!(ma.recommended.as_deref(), Some("Recommended 4 · 3 with in progress"));
            },
            ..Default::default()
        },
        Case {
            name: "lab counts only is_lab lines",
            rows: vec![area("sc", "science", Some(3.0), None), lab("lab", 3.0)],
            lines: vec![
                line("Biology", Some("science"), 1.0).lab(),
                line("Chemistry", Some("science"), 1.0).lab(),
                line("Physical science", Some("science"), 1.0),
            ],
            check: |g| {
                let sc = cell(g, "sc");
                assert_eq!((sc.state, sc.text.as_str()), (State::Met, "Met · 3 of 3"));
                let lab = cell(g, "lab");
                assert_eq!(lab.label, "Lab science");
                assert_eq!((lab.state, lab.text.as_str()), (State::Short, "Short 1 · 2 of 3"));
                assert_eq!(titles(lab), [("Biology", Via::Matched), ("Chemistry", Via::Matched)]);
            },
            ..Default::default()
        },
        Case {
            name: "a linked line from another area counts once even when also area-matched",
            rows: vec![area("en", "english", Some(3.0), None)],
            lines: vec![
                line("English 9", Some("english"), 1.0).of_course("c-e9"),
                line("English 10", Some("english"), 1.0),
                line("Speech", Some("electives"), 1.0),
                line("Debate", Some("electives"), 1.0),
            ],
            links: vec![to_line("en", "English 9"), to_course("en", "c-e9", "English 9"), to_line("en", "Speech")],
            check: |g| {
                let c = cell(g, "en");
                assert_eq!((c.state, c.text.as_str()), (State::Met, "Met · 3 of 3"), "English 9 counted once");
                assert_eq!(
                    titles(c),
                    [("English 9", Via::Line), ("English 10", Via::Matched), ("Speech", Via::Line)],
                    "Debate is neither English nor linked"
                );
            },
            ..Default::default()
        },
        Case {
            name: "a line counts when only its course is linked",
            rows: vec![area("ma", "mathematics", Some(1.0), None)],
            lines: vec![line("Consumer math", None, 1.0).going().of_course("c-cm")],
            links: vec![to_course("ma", "c-cm", "Consumer math")],
            check: |g| {
                let c = cell(g, "ma");
                assert_eq!((c.state, c.text.as_str()), (State::InProgress, "1 of 1 with 1 in progress"));
                assert_eq!(titles(c), [("Consumer math", Via::Course)]);
                assert!(c.evidence.not_counted.is_empty());
            },
            ..Default::default()
        },
        Case {
            name: "a linked course with no high-school line adds nothing",
            rows: vec![area("en", "english", Some(1.0), None)],
            lines: vec![line("Algebra I", Some("mathematics"), 1.0).of_course("c-alg")],
            links: vec![to_course("en", "c-lit", "Literature")],
            check: |g| {
                let c = cell(g, "en");
                assert_eq!((c.state, c.text.as_str()), (State::Short, "Short 1 · 0 of 1"));
                assert!(c.evidence.counted.is_empty());
                assert_eq!(
                    c.evidence.not_counted,
                    [NotCounted {
                        line_id: None,
                        course_id: Some("c-lit".into()),
                        title: "Literature".into(),
                        school_year: None,
                        reason: "Linked course, no transcript line yet".into(),
                    }]
                );
            },
            ..Default::default()
        },
        Case {
            name: "an unticked high-school line is not counted, with its reason",
            rows: vec![area("en", "english", Some(1.0), None)],
            lines: vec![line("Language Arts 8", Some("english"), 1.0).not_hs()],
            check: |g| {
                let c = cell(g, "en");
                assert_eq!((c.state, c.text.as_str()), (State::Short, "Short 1 · 0 of 1"));
                assert!(c.evidence.counted.is_empty());
                assert_eq!(
                    c.evidence.not_counted,
                    [NotCounted {
                        line_id: Some("Language Arts 8".into()),
                        course_id: None,
                        title: "Language Arts 8".into(),
                        school_year: Some("2023–24".into()),
                        reason: "not marked as high school".into(),
                    }]
                );
            },
            ..Default::default()
        },
        Case {
            name: "total is check_by_hand with the fact",
            rows: vec![Requirement { required_units: Some(8.0), ..row("tot", "total") }],
            lines: vec![
                line("English 9", Some("english"), 1.0),
                line("Algebra I", Some("mathematics"), 0.5),
                line("Biology", Some("science"), 1.0).going(),
                line("Language Arts 8", Some("english"), 1.0).not_hs(),
            ],
            check: |g| {
                let c = cell(g, "tot");
                assert_eq!(c.label, "Total academic units");
                assert_eq!(
                    (c.state, c.text.as_str()),
                    (State::CheckByHand, "Check by hand · 1.5 earned + 1 in progress")
                );
                assert_eq!(c.evidence.sentence, "All high-school credits: 1.5 earned, 1 in progress.");
                assert_eq!(c.evidence.counted.len(), 3);
                assert!(g.still_to_go.is_empty(), "the total is never short");
            },
            ..Default::default()
        },
        Case {
            name: "a course row is met only through a completed linked line",
            rows: vec![
                named("alg-req", "course", "Algebra II", Some("required")),
                named("alg-rec", "course", "Algebra II", Some("recommended")),
                named("geo", "course", "Geometry", Some("required")),
                named("chem", "course", "Chemistry", Some("recommended")),
                named("phys", "course", "Physics", Some("required")),
            ],
            lines: vec![
                line("Algebra II", Some("mathematics"), 1.0),
                line("Geometry", Some("mathematics"), 1.0),
                line("Chemistry", Some("science"), 1.0).going().of_course("c-chem"),
                line("Physics", Some("science"), 1.0).not_hs(),
            ],
            links: vec![
                to_line("geo", "Geometry"),
                to_course("chem", "c-chem", "Chemistry"),
                to_line("phys", "Physics"),
            ],
            check: |g| {
                let a = cell(g, "alg-req");
                assert_eq!((a.state, a.text.as_str(), a.required), (State::NotLinked, "Not linked yet", true));
                assert!(a.evidence.counted.is_empty(), "a line titled Algebra II without a link does not count");
                assert!(a.evidence.sentence.contains("doesn’t match course titles"));
                let b = cell(g, "alg-rec");
                assert_eq!(
                    (b.state, b.text.as_str(), b.required),
                    (State::NotLinked, "Recommended · not linked", false)
                );
                let geo = cell(g, "geo");
                assert_eq!((geo.state, geo.text.as_str()), (State::Met, "Met · Geometry (2025–26)"));
                assert_eq!(titles(geo), [("Geometry", Via::Line)]);
                let chem = cell(g, "chem");
                assert_eq!(
                    (chem.state, chem.text.as_str(), chem.required),
                    (State::InProgress, "In progress · Chemistry (2026–27)", false)
                );
                assert_eq!(titles(chem), [("Chemistry", Via::Course)]);
                let phys = cell(g, "phys");
                assert_eq!((phys.state, phys.text.as_str()), (State::NotLinked, "Not linked yet"));
                assert_eq!(phys.evidence.not_counted[0].reason, "not marked as high school");
            },
            ..Default::default()
        },
        Case {
            name: "a required test is recorded or none_recorded",
            rows: vec![
                named("sat", "test", "SAT or ACT", Some("required")),
                named("ap", "test", "AP exams", Some("required")),
            ],
            results: vec![result("r-sat", "SAT", "2026-10-04"), result("r-psat", "PSAT/NMSQT", "2025-10-15")],
            links: vec![to_result("sat", "r-sat")],
            check: |g| {
                let sat = cell(g, "sat");
                assert_eq!(
                    (sat.state, sat.text.as_str(), sat.required),
                    (State::Recorded, "Recorded · SAT Oct 4, 2026", true)
                );
                assert_eq!(sat.evidence.results, [result("r-sat", "SAT", "2026-10-04")]);
                assert!(sat.evidence.sentence.contains("never reads or judges scores"));
                let ap = cell(g, "ap");
                assert_eq!(
                    (ap.state, ap.text.as_str(), ap.required),
                    (State::NoneRecorded, "Required · none recorded", true)
                );
                assert!(ap.evidence.results.is_empty(), "the PSAT is not linked");
            },
            ..Default::default()
        },
        Case {
            name: "optional and not-considered tests are policy",
            rows: vec![
                named("opt", "test", "SAT or ACT", Some("optional")),
                named("nc", "test", "SAT II", Some("not_considered")),
            ],
            results: vec![result("r-sat", "SAT", "2026-10-04")],
            links: vec![to_result("opt", "r-sat")],
            check: |g| {
                let opt = cell(g, "opt");
                assert_eq!((opt.state, opt.text.as_str(), opt.required), (State::Policy, "Optional", false));
                assert_eq!(opt.evidence.results.len(), 1, "the linked result is still shown");
                let nc = cell(g, "nc");
                assert_eq!((nc.state, nc.text.as_str(), nc.required), (State::Policy, "Not considered", false));
            },
            ..Default::default()
        },
        Case {
            name: "documents follow the Ready tick",
            rows: vec![
                Requirement { ready: true, ..named("tr", "document", "Transcript", None) },
                named("cl", "document", "Counselor letter", None),
            ],
            check: |g| {
                let tr = cell(g, "tr");
                assert_eq!((tr.state, tr.text.as_str(), tr.label.as_str()), (State::Ready, "Ready", "Transcript"));
                let cl = cell(g, "cl");
                assert_eq!((cl.state, cl.text.as_str(), cl.required), (State::NotYet, "Not yet", false));
            },
            ..Default::default()
        },
        Case {
            name: "notes are check_by_hand",
            notes: "Lists a minimum GPA of 3.0 for homeschool applicants.",
            check: |g| {
                let n = g.notes.as_ref().expect("a notes cell");
                assert_eq!((n.state, n.text.as_str(), n.kind.as_str()), (State::CheckByHand, "Check by hand", "notes"));
                assert_eq!(n.requirement_id, None);
                assert!(g.cells.is_empty());
            },
            ..Default::default()
        },
        Case {
            name: "still to go: amounts only",
            rows: vec![
                area("en", "english", Some(4.0), None),
                area("sc", "science", Some(3.0), None),
                lab("lab", 1.0),
                area("ma", "mathematics", Some(1.0), None),
                area("ar", "arts", None, Some(2.0)),
            ],
            lines: vec![
                line("English 9", Some("english"), 1.0),
                line("English 10", Some("english"), 1.0),
                line("English 11", Some("english"), 1.0).going(),
                line("Physical science", Some("science"), 0.5),
                line("Earth science", Some("science"), 0.5).going(),
                line("Algebra I", Some("mathematics"), 1.0),
            ],
            check: |g| {
                let amounts: Vec<(&str, f64)> = g.still_to_go.iter().map(|s| (s.label.as_str(), s.amount)).collect();
                assert_eq!(amounts, [("English", 1.0), ("Science", 2.0), ("Lab science", 1.0)]);
                assert_eq!(
                    g.still_to_go_sentence.as_deref(),
                    Some(
                        "Still to go after in-progress courses, for Sample State University: English 1, Science 2, Lab science 1."
                    )
                );
                let json = serde_json::to_string(g).unwrap().to_lowercase();
                for word in ["fit", "years left", "year left", "per year", "pace", "on track", "behind"] {
                    assert!(!json.contains(word), "the gap view says {word:?}");
                }
            },
            ..Default::default()
        },
        Case {
            name: "the date checked is stale after 12 months",
            checked_on: "2025-11-01",
            check: |g| assert!(g.stale, "13 months"),
            ..Default::default()
        },
        Case {
            name: "the date checked is not stale at exactly 12 months",
            checked_on: "2025-12-01",
            check: |g| assert!(!g.stale, "a year to the day is not more than 12 months"),
            ..Default::default()
        },
        Case {
            name: "the date checked is stale a day past 12 months",
            checked_on: "2025-11-30",
            check: |g| assert!(g.stale, "12 months and a day"),
            ..Default::default()
        },
        Case {
            name: "the date checked is fresh at 11 months",
            checked_on: "2026-01-01",
            check: |g| assert!(!g.stale, "11 months"),
            ..Default::default()
        },
    ];
    for c in cases {
        eprintln!("case: {}", c.name);
        let t = target(c.rows, c.notes, c.checked_on);
        let g = gaps(&c.lines, &c.links, &c.results, &t, today());
        assert_eq!(g.cells.len(), t.requirements.len(), "{}: one cell per row", c.name);
        (c.check)(&g);
    }
}
