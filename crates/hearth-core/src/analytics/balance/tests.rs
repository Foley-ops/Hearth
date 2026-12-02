use super::*;
use crate::auth::Role;
use crate::courses::{self, CourseInput, SubjectInput};
use crate::db::open_in_memory;
use crate::lessons::{self, LessonInput};
use crate::scheduler::blocks::{self, NewBlock};
use crate::scheduler::ops;
use crate::scheduler::testkit::{Week, week};

const Y: &str = "2026–27";

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn course(id: &str, title: &str, subject: Option<&str>, area: Option<&str>, enrolled: bool) -> CourseFact {
    CourseFact {
        id: id.into(),
        title: title.into(),
        subject: subject.map(Into::into),
        area: area.map(Into::into),
        enrolled,
        college_prep: false,
    }
}

fn done(id: &str, course_id: &str, on: &str) -> DoneFact {
    DoneFact { id: id.into(), course_id: course_id.into(), title: format!("{id} title"), on: d(on) }
}

fn block(id: &str, category: &str, learning: bool, on: &str, minutes: i64, course_id: Option<&str>) -> BlockFact {
    BlockFact {
        block_id: id.into(),
        title: format!("{id} block"),
        category: category.into(),
        learning,
        on: d(on),
        minutes,
        course_id: course_id.map(Into::into),
    }
}

fn line(id: &str, course_id: Option<&str>, year: &str, area: Option<&str>, credits: f64) -> LineFact {
    LineFact {
        id: id.into(),
        course_id: course_id.map(Into::into),
        title: format!("{id} line"),
        school_year: year.into(),
        area: area.map(Into::into),
        credits,
    }
}

fn math() -> CourseFact {
    course("math", "Math 5", Some("Mathematics"), Some("mathematics"), true)
}

fn row<'a>(b: &'a Balance, area: &str) -> Option<&'a AreaRow> {
    b.rows.iter().find(|r| r.area == area)
}

fn kinds(r: &AreaRow, k: EvidenceKind) -> Vec<&str> {
    r.evidence.iter().filter(|e| e.kind == k).map(|e| e.id.as_str()).collect()
}

#[test]
fn counts_by_area_from_course_links() {
    let input = BalanceInput {
        current_year: Y.into(),
        courses: vec![math()],
        lessons: vec![
            done("l1", "math", "2026-11-09"),
            done("l2", "math", "2026-11-10"),
            done("l3", "math", "2026-11-11"),
        ],
        assignments: vec![done("a1", "math", "2026-11-10"), done("a2", "math", "2026-11-12")],
        blocks: vec![
            block("linked", "Eli", true, "2026-11-10", 45, Some("math")),
            block("loose", "Eli", true, "2026-11-10", 60, None),
        ],
        lines: vec![],
    };
    let b = balance(&input, Y);
    assert_eq!(b.school_year, Y);
    assert_eq!(b.rows.len(), 1, "only Math has anything");
    let m = row(&b, "mathematics").expect("a Math row");
    assert_eq!(m.label, "Math");
    assert_eq!((m.lessons_done, m.assignments_done, m.minutes), (3, 2, 45));
    assert_eq!(m.credits, 0.0);
    assert_eq!(
        m.courses,
        vec![CourseRef {
            id: "math".into(),
            title: "Math 5".into(),
            subject: Some("Mathematics".into()),
            college_prep: false,
        }]
    );
    assert_eq!(b.unlinked_minutes, 60, "the unlinked learning block is reported apart");
    // The evidence lists every counted thing: the course, then each kind newest first.
    assert_eq!(kinds(m, EvidenceKind::Course), ["math"]);
    assert_eq!(kinds(m, EvidenceKind::Lesson), ["l3", "l2", "l1"]);
    assert_eq!(kinds(m, EvidenceKind::Assignment), ["a2", "a1"]);
    assert_eq!(kinds(m, EvidenceKind::Time), ["linked"]);
    let course_ev = &m.evidence[0];
    assert!(course_ev.enrolled);
    assert_eq!(course_ev.subject.as_deref(), Some("Mathematics"));
    assert_eq!(m.evidence.iter().find(|e| e.id == "linked").unwrap().minutes, Some(45));
    assert!(b.no_area.courses.is_empty() && b.no_area.subjects.is_empty());
}

#[test]
fn not_from_categories() {
    let mut input = BalanceInput {
        current_year: Y.into(),
        courses: vec![],
        blocks: vec![
            // A learning category the guardian labelled "Math", with no lesson or assignment.
            block("cat-math", "Math", true, "2026-11-10", 50, None),
            // Not a learning kind: neither in an area nor in "not linked".
            block("lunch", "Math lunch", false, "2026-11-10", 30, None),
        ],
        ..Default::default()
    };
    let b = balance(&input, Y);
    assert!(row(&b, "mathematics").is_none(), "a category name never puts time in an area");
    assert!(b.rows.is_empty());
    assert!(b.empty_areas.contains(&"mathematics".to_string()));
    assert_eq!(b.unlinked_minutes, 50);

    // With a Math course enrolled, the category block still adds no minutes to Math.
    input.courses = vec![math()];
    let b = balance(&input, Y);
    let m = row(&b, "mathematics").expect("the enrolled course shows");
    assert_eq!(m.minutes, 0);
    assert!(kinds(m, EvidenceKind::Time).is_empty());
    assert_eq!(b.unlinked_minutes, 50);
}

#[test]
fn school_year_bounds() {
    let input = BalanceInput {
        current_year: Y.into(),
        courses: vec![course("math", "Math 5", Some("Mathematics"), Some("mathematics"), false)],
        lessons: vec![
            done("jul-2026", "math", "2026-07-31"),
            done("aug-2026", "math", "2026-08-01"),
            done("jul-2027", "math", "2027-07-31"),
            done("aug-2027", "math", "2027-08-01"),
        ],
        assignments: vec![done("a-jul", "math", "2027-07-31"), done("a-aug", "math", "2027-08-01")],
        blocks: vec![
            block("b-jul", "Eli", true, "2027-07-31", 20, Some("math")),
            block("b-aug", "Eli", true, "2027-08-01", 35, Some("math")),
            block("u-jul", "Eli", true, "2027-07-31", 7, None),
            block("u-aug", "Eli", true, "2027-08-01", 11, None),
        ],
        lines: vec![],
    };
    let b = balance(&input, Y);
    let m = row(&b, "mathematics").unwrap();
    assert_eq!(kinds(m, EvidenceKind::Lesson), ["jul-2027", "aug-2026"], "August 1 to July 31");
    assert_eq!((m.lessons_done, m.assignments_done, m.minutes), (2, 1, 20));
    assert_eq!(b.unlinked_minutes, 7);

    let next = balance(&input, "2027–28");
    let m = row(&next, "mathematics").unwrap();
    assert_eq!(kinds(m, EvidenceKind::Lesson), ["aug-2027"]);
    assert_eq!((m.lessons_done, m.assignments_done, m.minutes), (1, 1, 35));
    assert_eq!(next.unlinked_minutes, 11);

    let before = balance(&input, "2025–26");
    assert_eq!(kinds(row(&before, "mathematics").unwrap(), EvidenceKind::Lesson), ["jul-2026"]);

    // The command's year: either dash, normalised to the label; nothing else.
    assert_eq!(parse_year("2026-27").unwrap(), (Y.to_string(), d("2026-08-01"), d("2027-07-31")));
    assert_eq!(parse_year(" 2026–27 ").unwrap().0, Y);
    for bad in ["2026–28", "26–27", "2026", "", "next year"] {
        assert!(parse_year(bad).is_err(), "{bad}");
    }
}

#[test]
fn no_area_and_empty_areas() {
    let input = BalanceInput {
        current_year: Y.into(),
        courses: vec![
            course("la", "Language Arts 5", Some("Language Arts"), Some("english"), true),
            math(),
            course("art", "Art studio", Some("Art"), Some("arts"), true),
            course("reading", "Reading 1", Some("Reading"), None, true),
            course("shop", "Shop", None, None, false),
            course("idle", "Idle", Some("Latin"), None, false),
        ],
        // Math is much bigger than English, but rows keep the vocabulary order.
        lessons: vec![
            done("la1", "la", "2026-09-01"),
            done("m1", "math", "2026-09-01"),
            done("m2", "math", "2026-09-02"),
            done("m3", "math", "2026-09-03"),
            done("m4", "math", "2026-09-04"),
            done("r1", "reading", "2026-09-01"),
            done("r2", "reading", "2026-09-02"),
        ],
        assignments: vec![done("s1", "shop", "2026-10-01")],
        blocks: vec![block("rb", "June", true, "2026-10-01", 25, Some("reading"))],
        lines: vec![],
    };
    let b = balance(&input, Y);
    let areas: Vec<&str> = b.rows.iter().map(|r| r.area.as_str()).collect();
    assert_eq!(areas, ["english", "mathematics", "arts"], "vocabulary order, never by size");
    let art = row(&b, "arts").unwrap();
    assert_eq!((art.courses.len(), art.lessons_done, art.assignments_done, art.minutes), (1, 0, 0, 0));
    assert_eq!(
        b.empty_areas,
        ["science", "social_studies", "world_language", "computer_science", "pe_health", "electives", "other"]
    );
    // Courses with no area: counted apart, with their counts, never in an area.
    assert_eq!(b.no_area.subjects, ["Reading"], "Shop has no subject; Latin's course has nothing this year");
    assert_eq!(
        b.no_area.courses,
        [
            NoAreaCourse {
                id: "reading".into(),
                title: "Reading 1".into(),
                subject: Some("Reading".into()),
                lessons_done: 2,
                assignments_done: 0,
                minutes: 25
            },
            NoAreaCourse {
                id: "shop".into(),
                title: "Shop".into(),
                subject: None,
                lessons_done: 0,
                assignments_done: 1,
                minutes: 0
            },
        ]
    );
    let total_lessons: i64 = b.rows.iter().map(|r| r.lessons_done).sum();
    assert_eq!(total_lessons, 5, "the no-area lessons are in no row");

    // Enrollment counts only for the current school year: last year only work shows.
    let last = balance(&BalanceInput { current_year: "2027–28".into(), ..input.clone() }, Y);
    assert!(row(&last, "arts").is_none());
    assert!(last.empty_areas.contains(&"arts".to_string()));
    assert_eq!(row(&last, "english").unwrap().courses.len(), 1, "a course with work that year still counts");

    // A year with nothing: every area is empty, in order, and nothing is invented.
    let empty = balance(&input, "2024–25");
    assert!(empty.rows.is_empty());
    assert_eq!(empty.empty_areas, AREAS.iter().map(|(k, _)| k.to_string()).collect::<Vec<_>>());
    assert!(empty.no_area.courses.is_empty() && empty.no_area.subjects.is_empty());
    assert_eq!(empty.unlinked_minutes, 0);
}

#[test]
fn credits_are_the_guardians_lines() {
    let input = BalanceInput {
        current_year: Y.into(),
        courses: vec![math()],
        // Ten hours of linked Math time: never turned into a credit.
        blocks: vec![block("long", "Eli", true, "2026-10-01", 600, Some("math"))],
        lines: vec![
            line("alg", Some("math"), Y, Some("mathematics"), 1.5),
            line("past", None, Y, Some("mathematics"), 0.25),
            line("chem", Some("math"), Y, Some("science"), 0.5),
            line("old", None, "2025–26", Some("mathematics"), 1.0),
            line("blank", None, Y, None, 2.0),
        ],
        ..Default::default()
    };
    let b = balance(&input, Y);
    let m = row(&b, "mathematics").unwrap();
    assert_eq!(m.credits, 1.75, "the sum of the guardian's numbers, exactly");
    assert_eq!(m.minutes, 600);
    assert_eq!(kinds(m, EvidenceKind::Line), ["alg", "past"]);
    assert_eq!(m.evidence.iter().find(|e| e.id == "alg").unwrap().credits, Some(1.5));
    let s = row(&b, "science").expect("a line's own area holds its credits");
    assert_eq!(s.credits, 0.5);
    assert!(s.courses.is_empty(), "the course stays in its subject's area");
    let all: f64 = b.rows.iter().map(|r| r.credits).sum();
    assert_eq!(all, 2.25, "a line with no area and a line of another year add nothing");

    // With no lines there are no credits at all, however much time was done.
    let none = balance(&BalanceInput { lines: vec![], ..input }, Y);
    assert_eq!(row(&none, "mathematics").unwrap().credits, 0.0);
}

fn keys(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, v) in m {
                out.push(k.clone());
                keys(v, out);
            }
        }
        serde_json::Value::Array(a) => a.iter().for_each(|v| keys(v, out)),
        _ => {}
    }
}

#[test]
fn facts_only() {
    // Every field filled: a row with every kind of evidence, a no-area course, unlinked time.
    let input = BalanceInput {
        current_year: Y.into(),
        courses: vec![math(), course("reading", "Reading 1", Some("Reading"), None, true)],
        lessons: vec![done("l1", "math", "2026-11-09"), done("r1", "reading", "2026-11-09")],
        assignments: vec![done("a1", "math", "2026-11-10")],
        blocks: vec![
            block("linked", "Eli", true, "2026-11-10", 45, Some("math")),
            block("loose", "Eli", true, "2026-11-10", 60, None),
        ],
        lines: vec![line("alg", Some("math"), Y, Some("mathematics"), 1.0)],
    };
    let b = balance(&input, Y);
    let v = serde_json::to_value(&b).unwrap();
    let mut all = Vec::new();
    keys(&v, &mut all);
    for k in ["schoolYear", "rows", "emptyAreas", "noArea", "unlinkedMinutes", "evidence", "credits", "minutes"] {
        assert!(all.iter().any(|x| x == k), "{k} is serialized");
    }
    for k in &all {
        let low = k.to_lowercase();
        for banned in
            ["target", "flag", "severity", "threshold", "norm", "goal", "expected", "percent", "score", "rank"]
        {
            assert!(!low.contains(banned), "Balance holds only facts; found key {k}");
        }
    }
    // Nothing judges a number either: no value reads as a status word.
    let text = v.to_string().to_lowercase();
    for word in ["\"short\"", "\"behind\"", "\"low\"", "\"warning\"", "\"ok\""] {
        assert!(!text.contains(word), "{word}");
    }
}

// --- On the database -------------------------------------------------------------------------

struct Math {
    course: String,
    unit: String,
}

async fn math_course(pool: &Pool, w: &Week) -> Math {
    let subject = courses::create_subject(
        pool,
        &w.actor,
        SubjectInput { name: "Mathematics".into(), area: Some("mathematics".into()), ..Default::default() },
    )
    .await
    .unwrap();
    let course = courses::create(
        pool,
        &w.actor,
        CourseInput {
            title: "Math 5".into(),
            subject_id: Some(subject.id),
            grading_scheme: "points".into(),
            student_ids: vec![w.eli.clone()],
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .row
    .id;
    let unit = lessons::create_unit(pool, &w.actor, &course, "Fractions").await.unwrap().id;
    Math { course, unit }
}

async fn lesson(
    pool: &Pool,
    w: &Week,
    unit: &str,
    title: &str,
    student: Option<&str>,
    done_at: Option<&str>,
) -> String {
    let id = lessons::create(
        pool,
        &w.actor,
        LessonInput {
            unit_id: unit.into(),
            title: title.into(),
            student_id: student.map(Into::into),
            objectives: None,
            est_minutes: None,
        },
    )
    .await
    .unwrap()
    .id;
    if let Some(at) = done_at {
        sqlx::query("UPDATE lesson SET status='done', updated_at=$1 WHERE id=$2")
            .bind(at)
            .bind(&id)
            .execute(pool)
            .await
            .unwrap();
    }
    id
}

async fn done_block(
    pool: &Pool,
    w: &Week,
    category: &str,
    start: &str,
    minutes: i64,
    lesson_id: Option<&str>,
    student: &str,
) -> String {
    let b = blocks::create(
        pool,
        &w.actor,
        NewBlock {
            title: "Work".into(),
            category_id: category.into(),
            start_at: start.into(),
            duration_min: minutes,
            student_ids: vec![student.into()],
            lesson_id: lesson_id.map(Into::into),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    ops::set_status(pool, &w.actor, &b.row.id, start, "done").await.unwrap();
    b.row.id
}

fn now() -> DateTime<Utc> {
    time::parse_iso("2026-12-01T18:00:00Z").unwrap()
}

#[tokio::test]
async fn deleted_block_history_counts() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let m = math_course(&pool, &w).await;
    let l = lesson(&pool, &w, &m.unit, "4.3 Comparing fractions", None, None).await;
    let kept = done_block(&pool, &w, &w.cat_eli, "2026-11-10T15:00:00Z", 50, Some(&l), &w.eli).await;
    let b = load(&pool, &w.actor, &w.eli, Some(Y), now()).await.unwrap();
    assert_eq!(row(&b, "mathematics").unwrap().minutes, 50);

    blocks::delete(&pool, &w.actor, &kept).await.unwrap();
    let live = crate::scheduler::expand::occurrences(
        &pool,
        &w.actor.household_id,
        time::parse_iso("2026-08-01T00:00:00Z").unwrap(),
        time::parse_iso("2027-08-01T00:00:00Z").unwrap(),
    )
    .await
    .unwrap();
    assert!(live.is_empty(), "the block is gone from the schedule");
    let b = load(&pool, &w.actor, &w.eli, Some(Y), now()).await.unwrap();
    let m = row(&b, "mathematics").expect("its done history still counts");
    assert_eq!(m.minutes, 50);
    assert_eq!(kinds(m, EvidenceKind::Time), [kept.as_str()]);
}

#[tokio::test]
async fn load_reads_the_database() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let m = math_course(&pool, &w).await;
    // A course lesson (no student) done: Eli is enrolled, June is not.
    let shared = lesson(&pool, &w, &m.unit, "4.2 Equivalent fractions", None, Some("2026-11-10T16:00:00Z")).await;
    // A course lesson not done yet: no count.
    lesson(&pool, &w, &m.unit, "4.4 Ordering fractions", None, None).await;

    // Eli's assignment: submitted, returned, resubmitted and graded counts once, on its first turn-in.
    sqlx::query(
        "INSERT INTO assignment (id,course_id,student_id,title,steps_json,answer_mode,grading_mode,status,created_at,updated_at)
         VALUES ('a1',$1,$2,'Section 4.2 problems','[]','answer','parent','graded',$3,$3)",
    )
    .bind(&m.course)
    .bind(&w.eli)
    .bind("2026-11-01T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();
    for (i, (kind, at)) in [
        ("opened", "2026-11-09T15:00:00Z"),
        ("submitted", "2026-11-10T15:00:00Z"),
        ("returned", "2026-11-11T15:00:00Z"),
        ("submitted", "2026-11-12T15:00:00Z"),
        ("graded", "2026-11-13T15:00:00Z"),
    ]
    .iter()
    .enumerate()
    {
        sqlx::query("INSERT INTO assignment_event (id,assignment_id,student_id,kind,at) VALUES ($1,'a1',$2,$3,$4)")
            .bind(format!("e{i}"))
            .bind(&w.eli)
            .bind(kind)
            .bind(at)
            .execute(&pool)
            .await
            .unwrap();
    }

    // Done blocks: an unlinked learning block (academic), an unlinked life-skills block, and one
    // linked to the shared lesson at 2027-08-01T03:00Z, which is July 31 in America/Chicago.
    done_block(&pool, &w, &w.cat_eli, "2026-11-11T15:00:00Z", 60, None, &w.eli).await;
    done_block(&pool, &w, &w.cat_life, "2026-11-11T18:00:00Z", 30, None, &w.eli).await;
    let late = done_block(&pool, &w, &w.cat_eli, "2027-08-01T03:00:00Z", 45, Some(&shared), &w.eli).await;
    // A planned (not done) linked block adds nothing.
    blocks::create(
        &pool,
        &w.actor,
        NewBlock {
            title: "Later".into(),
            category_id: w.cat_eli.clone(),
            start_at: "2026-11-20T15:00:00Z".into(),
            duration_min: 90,
            student_ids: vec![w.eli.clone()],
            lesson_id: Some(shared.clone()),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let b = load(&pool, &w.actor, &w.eli, Some(Y), now()).await.unwrap();
    assert_eq!(b.school_year, Y);
    let r = row(&b, "mathematics").expect("Eli's Math row");
    assert_eq!(r.courses.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Math 5"]);
    assert_eq!(r.lessons_done, 1, "the course lesson with no student counts for an enrolled child");
    assert_eq!(kinds(r, EvidenceKind::Lesson), [shared.as_str()]);
    assert_eq!(r.assignments_done, 1, "a resubmitted assignment counts once");
    let a = r.evidence.iter().find(|e| e.kind == EvidenceKind::Assignment).unwrap();
    assert_eq!(a.on, Some(d("2026-11-10")), "dated by its first turn-in");
    assert_eq!(r.minutes, 45);
    let t = r.evidence.iter().find(|e| e.kind == EvidenceKind::Time).unwrap();
    assert_eq!(t.id, late);
    assert_eq!(t.on, Some(d("2027-07-31")), "a household date, so it belongs to 2026–27");
    assert_eq!(b.unlinked_minutes, 60, "the life-skills block is not learning time");
    assert_eq!(b.rows.len(), 1);

    // The default year is today's in the household time zone.
    assert_eq!(load(&pool, &w.actor, &w.eli, None, now()).await.unwrap(), b);

    // 2027–28 holds none of it: the 03:00Z block was July 31 at home.
    let next = load(&pool, &w.actor, &w.eli, Some("2027-28"), now()).await.unwrap();
    assert_eq!(next.school_year, "2027–28");
    assert!(next.rows.is_empty());
    assert_eq!(next.unlinked_minutes, 0);

    // June is not enrolled: the course lesson and Eli's blocks are not hers.
    let june = load(&pool, &w.actor, &w.june, Some(Y), now()).await.unwrap();
    assert!(june.rows.is_empty());
    assert_eq!(june.unlinked_minutes, 0);
    // Her own lesson in the course is hers (and only hers).
    lesson(&pool, &w, &m.unit, "June's page", Some(&w.june), Some("2026-11-12T16:00:00Z")).await;
    let june = load(&pool, &w.actor, &w.june, Some(Y), now()).await.unwrap();
    assert_eq!(row(&june, "mathematics").unwrap().lessons_done, 1);
    assert_eq!(
        row(&load(&pool, &w.actor, &w.eli, Some(Y), now()).await.unwrap(), "mathematics").unwrap().lessons_done,
        1
    );

    // A transcript line of the year links its course, so the course counts in its subject's area
    // (Eli is not enrolled and did nothing in it). A line of another year does not.
    let civics = courses::create_subject(
        &pool,
        &w.actor,
        SubjectInput { name: "History & civics".into(), area: Some("social_studies".into()), ..Default::default() },
    )
    .await
    .unwrap();
    let civ = courses::create(
        &pool,
        &w.actor,
        CourseInput {
            title: "Civics block".into(),
            subject_id: Some(civics.id),
            grading_scheme: "complete".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .row
    .id;
    let before = load(&pool, &w.actor, &w.eli, Some(Y), now()).await.unwrap();
    assert!(row(&before, "social_studies").is_none());
    for (id, year) in [("t1", "2025–26"), ("t2", Y)] {
        sqlx::query(
            "INSERT INTO transcript_entry (id,household_id,student_id,course_id,school_year,title,credits,created_at)
             VALUES ($1,$2,$3,$4,$5,'Civics',0.5,'2026-11-01T00:00:00Z')",
        )
        .bind(id)
        .bind(&w.actor.household_id)
        .bind(&w.eli)
        .bind(&civ)
        .bind(year)
        .execute(&pool)
        .await
        .unwrap();
    }
    let with_line = load(&pool, &w.actor, &w.eli, Some(Y), now()).await.unwrap();
    assert_eq!(row(&with_line, "social_studies").unwrap().courses[0].title, "Civics block");
    assert!(row(&load(&pool, &w.actor, &w.eli, Some("2024–25"), now()).await.unwrap(), "social_studies").is_none());

    // Guardians only; a bad year is refused.
    let co = Actor { role: Role::Coteacher, ..w.actor.clone() };
    assert!(matches!(load(&pool, &co, &w.eli, Some(Y), now()).await, Err(CoreError::Forbidden(_))));
    assert!(matches!(load(&pool, &w.actor, &w.eli, Some("soon"), now()).await, Err(CoreError::Invalid { .. })));
    let (_, other) = crate::testutil::guardian(&pool).await;
    assert!(load(&pool, &other, &w.eli, Some(Y), now()).await.is_err(), "another household's child");
}

/// S368: `load` reads each transcript line's own area, so the guardian's credits reach that area
/// (a past course with no course included); a line with no area adds credits nowhere.
#[tokio::test]
async fn load_reads_line_areas() {
    use crate::grading::transcript::{self, EntryInput};
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let line = |title: &str, area: Option<&str>, credits: f64| EntryInput {
        student_id: w.eli.clone(),
        school_year: Y.into(),
        title: title.into(),
        credits,
        area: Some(area.map(Into::into)),
        ..Default::default()
    };
    let chem = transcript::upsert(&pool, &w.actor, line("Chemistry", Some("science"), 1.0)).await.unwrap();
    let lab = transcript::upsert(&pool, &w.actor, line("Physics lab", Some("science"), 0.5)).await.unwrap();
    let art = transcript::upsert(&pool, &w.actor, line("Pottery", None, 0.5)).await.unwrap();
    transcript::upsert(
        &pool,
        &w.actor,
        EntryInput { school_year: "2025–26".into(), ..line("Earth science", Some("science"), 1.0) },
    )
    .await
    .unwrap();

    let b = load(&pool, &w.actor, &w.eli, Some(Y), now()).await.unwrap();
    let sci = row(&b, "science").expect("the lines' area");
    assert_eq!(sci.credits, 1.5, "only this year's lines");
    let mut ids = kinds(sci, EvidenceKind::Line);
    ids.sort();
    let mut want = vec![chem.id.as_str(), lab.id.as_str()];
    want.sort();
    assert_eq!(ids, want);
    assert!(b.rows.iter().all(|r| !kinds(r, EvidenceKind::Line).contains(&art.id.as_str())), "no area, no row");
    assert_eq!(b.rows.len(), 1);

    // Moving a line to another area moves its credits.
    transcript::upsert(&pool, &w.actor, EntryInput { id: Some(art.id.clone()), ..line("Pottery", Some("arts"), 0.5) })
        .await
        .unwrap();
    let b = load(&pool, &w.actor, &w.eli, Some(Y), now()).await.unwrap();
    assert_eq!(row(&b, "arts").unwrap().credits, 0.5);
    assert_eq!(row(&b, "science").unwrap().credits, 1.5);
}

#[test]
fn rows_keep_vocabulary_order_never_size() {
    // Science has far more than English or Math, yet the rows stay English, Math, Science.
    let input = BalanceInput {
        current_year: Y.into(),
        courses: vec![
            course("sci", "Biology", Some("Science"), Some("science"), false),
            math(),
            course("eng", "Writing", Some("English"), Some("english"), false),
        ],
        lessons: vec![
            done("s1", "sci", "2026-11-09"),
            done("s2", "sci", "2026-11-10"),
            done("s3", "sci", "2026-11-11"),
            done("m1", "math", "2026-11-09"),
            done("e1", "eng", "2026-11-09"),
        ],
        assignments: vec![],
        blocks: vec![
            block("sb", "Eli", true, "2026-11-10", 300, Some("sci")),
            block("mb", "Eli", true, "2026-11-10", 30, Some("math")),
            block("eb", "Eli", true, "2026-11-10", 10, Some("eng")),
        ],
        lines: vec![],
    };
    let b = balance(&input, Y);
    let order: Vec<&str> = b.rows.iter().map(|r| r.area.as_str()).collect();
    assert_eq!(order, ["english", "mathematics", "science"]);
}

/// S370 (COLLEGE_PREP §4.5): each counted course carries its college-prep tag, read from the
/// database, so the table and the evidence drawer can show the badge. The tag changes no number.
#[tokio::test]
async fn course_refs_carry_the_college_prep_tag() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let m = math_course(&pool, &w).await;
    let math = courses::find(&pool, &w.actor.household_id, &m.course).await.unwrap();
    let algebra = courses::create(
        &pool,
        &w.actor,
        CourseInput {
            title: "Algebra I".into(),
            subject_id: math.row.subject_id.clone(),
            grading_scheme: "points".into(),
            student_ids: vec![w.eli.clone()],
            college_prep: Some(true),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .row
    .id;
    let b = load(&pool, &w.actor, &w.eli, Some(Y), now()).await.unwrap();
    let r = row(&b, "mathematics").expect("both enrolled courses");
    let tags: Vec<(&str, bool)> = r.courses.iter().map(|c| (c.title.as_str(), c.college_prep)).collect();
    assert_eq!(tags, [("Algebra I", true), ("Math 5", false)]);
    let json = serde_json::to_value(&r.courses).unwrap();
    assert_eq!(json[0]["collegePrep"], serde_json::json!(true));
    assert_eq!(json[1]["collegePrep"], serde_json::json!(false));
    let (lessons, minutes) = (r.lessons_done, r.minutes);

    // Untagging is read back too, and nothing else moves.
    courses::update(
        &pool,
        &w.actor,
        &algebra,
        CourseInput {
            title: "Algebra I".into(),
            subject_id: math.row.subject_id.clone(),
            grading_scheme: "points".into(),
            student_ids: vec![w.eli.clone()],
            college_prep: Some(false),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let b = load(&pool, &w.actor, &w.eli, Some(Y), now()).await.unwrap();
    let r = row(&b, "mathematics").unwrap();
    assert!(r.courses.iter().all(|c| !c.college_prep));
    assert_eq!((r.lessons_done, r.minutes), (lessons, minutes));
}
