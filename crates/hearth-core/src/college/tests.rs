use serde_json::Value;

use super::*;
use crate::assessment::external::{self, NewResult};
use crate::auth::Role;
use crate::courses::{self, CourseInput};
use crate::db::open_in_memory;
use crate::grading::transcript::{self, EntryInput};
use crate::scheduler::testkit::{Week, week};

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
}

fn target(w: &Week) -> TargetInput {
    TargetInput {
        student_id: w.eli.clone(),
        name: "Sample State University".into(),
        entry_term: "Fall 2029".into(),
        source_url: "https://admissions.example.edu/homeschool".into(),
        checked_on: "2026-11-30".into(),
        cds_year: "2025–26".into(),
        notes: "Essay due Jan 15.".into(),
        ..Default::default()
    }
}

fn area(key: &str, required: Option<f64>, recommended: Option<f64>) -> RequirementInput {
    RequirementInput {
        kind: "area".into(),
        area: Some(key.into()),
        required_units: required,
        recommended_units: recommended,
        ..Default::default()
    }
}

fn named(kind: &str, label: &str, policy: Option<&str>) -> RequirementInput {
    RequirementInput { kind: kind.into(), label: label.into(), policy: policy.map(Into::into), ..Default::default() }
}

async fn count(pool: &Pool, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}"))).fetch_one(pool).await.unwrap()
}

/// A course with the given children enrolled.
async fn course(pool: &Pool, w: &Week, title: &str, kids: Vec<String>) -> String {
    courses::create(
        pool,
        &w.actor,
        CourseInput { title: title.into(), grading_scheme: "points".into(), student_ids: kids, ..Default::default() },
    )
    .await
    .unwrap()
    .row
    .id
}

async fn line(pool: &Pool, w: &Week, student: &str, title: &str) -> String {
    transcript::upsert(
        pool,
        &w.actor,
        EntryInput {
            student_id: student.into(),
            school_year: "2026–27".into(),
            title: title.into(),
            counts_for_hs: Some(true),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id
}

async fn result(pool: &Pool, w: &Week, student: &str, name: &str, score: Option<f64>) -> String {
    external::create(
        pool,
        &w.actor,
        NewResult {
            student_id: student.into(),
            test_name: name.into(),
            taken_on: "2026-10-03".into(),
            scale_score: score,
            percentile: score.map(|_| 87),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id
}

fn link_to(requirement: &str) -> LinkInput {
    LinkInput { requirement_id: requirement.into(), ..Default::default() }
}

/// COLLEGE_PREP §4.2 and drift question 16: every target says where it came from and when it was
/// checked. A missing address or date, an address that isn't a web page and a date after today are
/// refused, and nothing is stored; a row's own source is held to the same rules.
#[tokio::test]
async fn target_needs_source_and_date() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let save_with = |t: TargetInput| SaveInput { target: t, requirements: vec![area("english", Some(4.0), None)] };
    let refused = |r: CoreResult<TargetRecord>| match r {
        Err(CoreError::Invalid { field, message }) => (field, message),
        other => panic!("expected a refusal, got {other:?}"),
    };
    for (what, t) in [
        ("no address", TargetInput { source_url: String::new(), ..target(&w) }),
        ("blank address", TargetInput { source_url: "   ".into(), ..target(&w) }),
        ("no date", TargetInput { checked_on: String::new(), ..target(&w) }),
    ] {
        let (field, message) = refused(save(&pool, &w.actor, save_with(t), today()).await);
        assert_eq!(message, NEED_SOURCE, "{what}");
        assert!(field == "sourceUrl", "{what}: {field}");
    }
    for bad in [
        "ftp://example.edu/admissions",
        "javascript:alert(1)",
        "file:///C:/notes.html",
        "admissions.example.edu",
        "https://",
        "https:///path",
        "https://example.edu/a b",
    ] {
        let (field, message) = refused(
            save(&pool, &w.actor, save_with(TargetInput { source_url: bad.into(), ..target(&w) }), today()).await,
        );
        assert_eq!(field, "sourceUrl", "{bad}");
        assert!(message.contains("http://") && message.contains("https://"), "{bad}: {message}");
    }
    let tomorrow = "2026-12-02";
    let (field, message) = refused(
        save(&pool, &w.actor, save_with(TargetInput { checked_on: tomorrow.into(), ..target(&w) }), today()).await,
    );
    assert_eq!(field, "checkedOn");
    assert!(message.contains("future"), "{message}");
    for bad in ["2026-13-01", "Nov 30, 2026", "yesterday"] {
        let r = save(&pool, &w.actor, save_with(TargetInput { checked_on: bad.into(), ..target(&w) }), today()).await;
        assert_eq!(refused(r).0, "checkedOn", "{bad}");
    }
    // A row's own source: a web address, a date not in the future.
    for row in [
        RequirementInput { source_url: Some("ftp://x.edu/c5".into()), ..area("english", Some(4.0), None) },
        RequirementInput { checked_on: Some(tomorrow.into()), ..area("english", Some(4.0), None) },
    ] {
        let r = save(&pool, &w.actor, SaveInput { target: target(&w), requirements: vec![row] }, today()).await;
        assert!(matches!(r, Err(CoreError::Invalid { .. })), "{r:?}");
    }
    // The rest of §4.2's validation: unknown area keys and policies, units outside 0–8.
    for (what, row) in [
        ("unknown area", area("history", Some(2.0), None)),
        ("no area", RequirementInput { kind: "area".into(), required_units: Some(1.0), ..Default::default() }),
        ("unknown kind", named("essay", "Essay", None)),
        ("units above 8", area("english", Some(8.5), None)),
        ("negative units", area("english", None, Some(-1.0))),
        ("units not a number", area("english", Some(f64::NAN), None)),
        ("unknown course policy", named("course", "Algebra II", Some("optional"))),
        ("unknown test policy", named("test", "SAT or ACT", Some("recommended"))),
        ("made-up policy", named("test", "SAT or ACT", Some("preferred"))),
    ] {
        let r = save(&pool, &w.actor, SaveInput { target: target(&w), requirements: vec![row] }, today()).await;
        assert!(matches!(r, Err(CoreError::Invalid { .. })), "{what}: {r:?}");
    }
    assert_eq!(count(&pool, "college_target").await, 0, "nothing refused is stored");
    assert_eq!(count(&pool, "college_requirement").await, 0);

    // The same target with its source and today's date is kept as typed; 0 and 8 units are fine.
    let ok = SaveInput {
        target: TargetInput { checked_on: "2026-12-01".into(), ..target(&w) },
        requirements: vec![area("english", Some(4.0), Some(8.0)), area("arts", Some(0.0), None)],
    };
    let saved = save(&pool, &w.actor, ok, today()).await.unwrap();
    assert_eq!(saved.target.source_url, "https://admissions.example.edu/homeschool");
    assert_eq!(saved.target.checked_on, "2026-12-01");
    assert_eq!(saved.requirements.len(), 2);
    // Only a guardian saves; a co-teacher is refused.
    let co = Actor { role: Role::Coteacher, ..w.actor.clone() };
    let r = save(&pool, &co, SaveInput { target: target(&w), requirements: vec![] }, today()).await;
    assert!(matches!(r, Err(CoreError::Forbidden(_))), "{r:?}");
}

/// COLLEGE_PREP §4.2 and ADR-191: the Total academic units row holds 0–40 (a real C5 total is
/// often 16–24), every other C5 row 0–8, all in steps of 0.5. The refusal names the row's maximum,
/// and what is accepted is stored (the database takes it too).
#[tokio::test]
async fn units_limits_and_half_steps() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let total =
        |units: f64| RequirementInput { kind: "total".into(), required_units: Some(units), ..Default::default() };
    let total_rec =
        |units: f64| RequirementInput { kind: "total".into(), recommended_units: Some(units), ..Default::default() };
    let lab = |units: f64| RequirementInput { lab: true, ..area("science", Some(units), None) };
    let try_rows = |rows: Vec<RequirementInput>| {
        let pool = pool.clone();
        let actor = w.actor.clone();
        let t = target(&w);
        async move { save(&pool, &actor, SaveInput { target: t, requirements: rows }, today()).await }
    };
    for (what, row, max) in [
        ("a total above 40", total(40.5), "40"),
        ("a total of 41", total(41.0), "40"),
        ("a recommended total above 40", total_rec(40.5), "40"),
        ("an area above 8", area("english", Some(8.5), None), "8"),
        ("an area at 16", area("english", None, Some(16.0)), "8"),
        ("the lab row above 8", lab(8.5), "8"),
        ("an area not in half units", area("english", Some(2.3), None), "8"),
        ("a total not in half units", total(16.25), "40"),
        ("a recommended area not in half units", area("mathematics", None, Some(0.1)), "8"),
    ] {
        match try_rows(vec![row]).await {
            Err(CoreError::Invalid { field, message }) => {
                assert_eq!(field, "units", "{what}");
                assert_eq!(message, format!("Units are between 0 and {max}, in steps of 0.5."), "{what}");
            }
            other => panic!("{what}: expected a refusal, got {other:?}"),
        }
    }
    assert_eq!(count(&pool, "college_target").await, 0, "nothing refused is stored");
    for (what, rows) in [
        ("a total of 16", vec![total(16.0)]),
        ("a total of 40", vec![total(40.0)]),
        ("a recommended total of 16", vec![total_rec(16.0)]),
        ("a recommended total of 40", vec![total_rec(40.0)]),
        (
            "a total of 16 required, 23.5 recommended",
            vec![RequirementInput { recommended_units: Some(23.5), ..total(16.0) }],
        ),
        ("an area of 8 and a lab row of 8", vec![area("science", Some(8.0), Some(7.5)), lab(8.0)]),
        ("half units", vec![area("english", Some(0.5), Some(3.5)), total(23.5)]),
    ] {
        let saved = try_rows(rows.clone()).await.unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let got: Vec<_> = saved.requirements.iter().map(|r| (r.required_units, r.recommended_units)).collect();
        let want: Vec<_> = rows.iter().map(|r| (r.required_units, r.recommended_units)).collect();
        assert_eq!(got, want, "{what}");
    }
}

/// `college.save` replaces the rows: a row sent back with its id is updated in place and keeps its
/// links, a row left out goes with its links, a new row is added, and the order is the order sent.
#[tokio::test]
async fn save_replaces_rows_and_keeps_links_of_kept_rows() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let algebra = course(&pool, &w, "Algebra II", vec![w.eli.clone()]).await;
    let english9 = line(&pool, &w, &w.eli, "English 9").await;
    let sat = result(&pool, &w, &w.eli, "SAT", None).await;
    let first = save(
        &pool,
        &w.actor,
        SaveInput {
            target: target(&w),
            requirements: vec![
                area("english", Some(4.0), None),
                named("course", "Algebra II", Some("required")),
                named("test", "SAT or ACT", Some("required")),
                area("science", None, None), // both columns empty: not saved
            ],
        },
        today(),
    )
    .await
    .unwrap();
    let rows = &first.requirements;
    assert_eq!(rows.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(), ["area", "course", "test"]);
    let (english, alg_row, test_row) = (rows[0].id.clone(), rows[1].id.clone(), rows[2].id.clone());
    let line_link =
        link(&pool, &w.actor, LinkInput { transcript_entry_id: Some(english9.clone()), ..link_to(&english) })
            .await
            .unwrap();
    link(&pool, &w.actor, LinkInput { course_id: Some(algebra.clone()), ..link_to(&alg_row) }).await.unwrap();
    link(&pool, &w.actor, LinkInput { external_result_id: Some(sat.clone()), ..link_to(&test_row) }).await.unwrap();
    assert_eq!(count(&pool, "college_link").await, 3);

    // Keep the English row (changed), drop the course and test rows, add a document row first.
    let second = save(
        &pool,
        &w.actor,
        SaveInput {
            target: TargetInput {
                id: Some(first.target.id.clone()),
                name: "Sample State University (Honors)".into(),
                ..target(&w)
            },
            requirements: vec![
                RequirementInput { ready: true, ..named("document", "Course descriptions", None) },
                RequirementInput {
                    id: Some(english.clone()),
                    note: "Four years".into(),
                    ..area("english", Some(3.0), Some(4.0))
                },
            ],
        },
        today(),
    )
    .await
    .unwrap();
    assert_eq!(second.target.id, first.target.id, "the same target");
    assert_eq!(second.target.name, "Sample State University (Honors)");
    let rows = &second.requirements;
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].kind.as_str(), rows[0].label.as_str(), rows[0].ready),
        ("document", "Course descriptions", true)
    );
    assert_eq!(rows[1].id, english, "the kept row keeps its id");
    assert_eq!((rows[1].required_units, rows[1].recommended_units), (Some(3.0), Some(4.0)));
    assert_eq!(rows[1].note, "Four years");
    assert_eq!((rows[0].position, rows[1].position), (0, 1), "in the order sent");
    let listing = list(&pool, &w.actor, &w.eli).await.unwrap();
    assert_eq!(listing.links, vec![line_link], "the kept row's link stays; the dropped rows' links go");
    let gone: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM college_requirement WHERE id=$1 OR id=$2")
        .bind(&alg_row)
        .bind(&test_row)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(gone, 0);
    // The course, line and result themselves are untouched.
    assert_eq!(count(&pool, "course").await, 1);
    assert_eq!(count(&pool, "external_result").await, 1);

    // A row id of another target, or a row changing kind, is refused and changes nothing.
    let other = save(
        &pool,
        &w.actor,
        SaveInput {
            target: TargetInput { name: "Example College".into(), ..target(&w) },
            requirements: vec![area("mathematics", Some(3.0), None)],
        },
        today(),
    )
    .await
    .unwrap();
    assert_eq!(other.target.position, 1, "a new target goes after the first");
    let foreign =
        RequirementInput { id: Some(other.requirements[0].id.clone()), ..area("mathematics", Some(4.0), None) };
    let switched = RequirementInput { id: Some(english.clone()), ..named("course", "English", Some("required")) };
    for bad in [foreign, switched] {
        let r = save(
            &pool,
            &w.actor,
            SaveInput {
                target: TargetInput { id: Some(first.target.id.clone()), ..target(&w) },
                requirements: vec![bad],
            },
            today(),
        )
        .await;
        assert!(matches!(r, Err(CoreError::Invalid { .. })), "{r:?}");
    }
    assert_eq!(get(&pool, &w.actor, &first.target.id).await.unwrap(), second, "a refused save changes nothing");
    // A target can't move to another child.
    let r = save(
        &pool,
        &w.actor,
        SaveInput {
            target: TargetInput { id: Some(first.target.id.clone()), student_id: w.june.clone(), ..target(&w) },
            requirements: vec![],
        },
        today(),
    )
    .await;
    assert!(matches!(r, Err(CoreError::Invalid { .. })), "{r:?}");

    // Deleting a target takes its rows and links, never the other target's.
    delete(&pool, &w.actor, &first.target.id).await.unwrap();
    assert_eq!(count(&pool, "college_target").await, 1);
    assert_eq!(count(&pool, "college_requirement").await, 1);
    assert_eq!(count(&pool, "college_link").await, 0);
    assert!(matches!(delete(&pool, &w.actor, &first.target.id).await, Err(CoreError::NotFound(_))));
}

/// "Counts toward" links only the target's own child's work: June's line, a course Eli isn't
/// enrolled in and June's result are refused on Eli's target, as is a link naming no id or two.
#[tokio::test]
async fn link_only_the_childs_own_lines_courses_and_results() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let saved = save(
        &pool,
        &w.actor,
        SaveInput {
            target: target(&w),
            requirements: vec![
                area("mathematics", Some(4.0), None),
                named("course", "Algebra II", Some("required")),
                named("test", "SAT or ACT", Some("required")),
                named("document", "Transcript", None),
            ],
        },
        today(),
    )
    .await
    .unwrap();
    let (math, alg, test, doc) = (
        saved.requirements[0].id.clone(),
        saved.requirements[1].id.clone(),
        saved.requirements[2].id.clone(),
        saved.requirements[3].id.clone(),
    );
    let june_line = line(&pool, &w, &w.june, "June's Algebra").await;
    let june_only = course(&pool, &w, "Phonics", vec![w.june.clone()]).await;
    let june_result = result(&pool, &w, &w.june, "MAP Growth", None).await;
    let eli_line = line(&pool, &w, &w.eli, "Algebra II").await;
    let eli_course = course(&pool, &w, "Algebra II", vec![w.eli.clone(), w.june.clone()]).await;
    let eli_result = result(&pool, &w, &w.eli, "SAT", None).await;

    let refused = [
        ("June's line", LinkInput { transcript_entry_id: Some(june_line), ..link_to(&math) }),
        ("a course Eli isn't in", LinkInput { course_id: Some(june_only), ..link_to(&alg) }),
        ("June's result", LinkInput { external_result_id: Some(june_result), ..link_to(&test) }),
        ("no id", link_to(&math)),
        ("an empty id", LinkInput { course_id: Some(String::new()), ..link_to(&math) }),
        (
            "two ids",
            LinkInput {
                course_id: Some(eli_course.clone()),
                transcript_entry_id: Some(eli_line.clone()),
                ..link_to(&alg)
            },
        ),
        ("a missing line", LinkInput { transcript_entry_id: Some("missing".into()), ..link_to(&math) }),
        ("a missing requirement", LinkInput { course_id: Some(eli_course.clone()), ..link_to("missing") }),
        // A result counts toward a test row; a line or course toward an area or course row.
        ("a result on an area row", LinkInput { external_result_id: Some(eli_result.clone()), ..link_to(&math) }),
        ("a line on a test row", LinkInput { transcript_entry_id: Some(eli_line.clone()), ..link_to(&test) }),
        ("a course on a document row", LinkInput { course_id: Some(eli_course.clone()), ..link_to(&doc) }),
    ];
    for (what, input) in refused {
        let r = link(&pool, &w.actor, input).await;
        assert!(matches!(r, Err(CoreError::Invalid { .. } | CoreError::NotFound(_))), "{what}: {r:?}");
    }
    assert_eq!(count(&pool, "college_link").await, 0, "nothing refused is linked");
    // Two ids are refused by `one_id` itself, before any query (not by the table's CHECK later).
    let one_id_refusal = |r: CoreResult<Link>| match r {
        Err(CoreError::Invalid { field, message }) => {
            assert_eq!(field, "link");
            assert_eq!(message, "Link exactly one course, transcript line or result");
        }
        other => panic!("two ids: expected one_id's refusal, got {other:?}"),
    };
    one_id_refusal(
        link(
            &pool,
            &w.actor,
            LinkInput {
                course_id: Some(eli_course.clone()),
                transcript_entry_id: Some(eli_line.clone()),
                ..link_to(&alg)
            },
        )
        .await,
    );
    one_id_refusal(
        link(
            &pool,
            &w.actor,
            LinkInput {
                transcript_entry_id: Some(eli_line.clone()),
                external_result_id: Some(eli_result.clone()),
                ..link_to(&math)
            },
        )
        .await,
    );

    // Eli's own line, an enrolled course and his result are linked.
    let l = link(&pool, &w.actor, LinkInput { transcript_entry_id: Some(eli_line.clone()), ..link_to(&math) })
        .await
        .unwrap();
    assert_eq!((l.transcript_entry_id.as_deref(), l.course_id.as_deref()), (Some(eli_line.as_str()), None));
    let c = link(&pool, &w.actor, LinkInput { course_id: Some(eli_course.clone()), ..link_to(&alg) }).await.unwrap();
    assert_eq!(c.course_id.as_deref(), Some(eli_course.as_str()));
    let res = link(&pool, &w.actor, LinkInput { external_result_id: Some(eli_result.clone()), ..link_to(&test) })
        .await
        .unwrap();
    assert_eq!(res.external_result_id.as_deref(), Some(eli_result.as_str()));
    assert_eq!(count(&pool, "college_link").await, 3);

    // Another household's guardian can't link to, or unlink from, Eli's target.
    let (_, b) = crate::testutil::guardian(&pool).await;
    let r = link(&pool, &b, LinkInput { course_id: Some(eli_course.clone()), ..link_to(&alg) }).await;
    assert!(matches!(r, Err(CoreError::NotFound(_))), "{r:?}");
    let r = unlink(&pool, &b, LinkInput { course_id: Some(eli_course.clone()), ..link_to(&alg) }).await;
    assert!(matches!(r, Err(CoreError::NotFound(_))), "{r:?}");
    assert_eq!(count(&pool, "college_link").await, 3);
    // Unlink removes exactly the one named; it needs exactly one id too, and two ids are refused
    // by `one_id` without removing either link.
    assert!(unlink(&pool, &w.actor, link_to(&alg)).await.is_err());
    let two = LinkInput {
        course_id: Some(eli_course.clone()),
        transcript_entry_id: Some(eli_line.clone()),
        ..link_to(&math)
    };
    match unlink(&pool, &w.actor, two).await {
        Err(CoreError::Invalid { field, message }) => {
            assert_eq!(field, "link");
            assert_eq!(message, "Link exactly one course, transcript line or result");
        }
        other => panic!("unlink with two ids: expected one_id's refusal, got {other:?}"),
    }
    assert_eq!(count(&pool, "college_link").await, 3, "unlink with two ids removes nothing");
    let n = unlink(&pool, &w.actor, LinkInput { course_id: Some(eli_course.clone()), ..link_to(&alg) }).await.unwrap();
    assert_eq!(n, 1);
    let left = list(&pool, &w.actor, &w.eli).await.unwrap().links;
    assert_eq!(left, vec![l, res]);
    // A co-teacher gets nothing of the college data.
    let co = Actor { role: Role::Coteacher, ..w.actor.clone() };
    assert!(matches!(list(&pool, &co, &w.eli).await, Err(CoreError::Forbidden(_))));
    let r = link(&pool, &co, LinkInput { course_id: Some(eli_course), ..link_to(&alg) }).await;
    assert!(matches!(r, Err(CoreError::Forbidden(_))));
}

/// Linking the same line, course or result to a row twice leaves one link (the partial unique
/// indexes and `ON CONFLICT DO NOTHING`), and returns that one link both times.
#[tokio::test]
async fn link_twice_is_one_link() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let saved = save(
        &pool,
        &w.actor,
        SaveInput {
            target: target(&w),
            requirements: vec![
                area("english", Some(4.0), None),
                named("course", "English 10", Some("recommended")),
                named("test", "SAT or ACT", Some("optional")),
            ],
        },
        today(),
    )
    .await
    .unwrap();
    let (eng, course_row, test) =
        (saved.requirements[0].id.clone(), saved.requirements[1].id.clone(), saved.requirements[2].id.clone());
    let english = course(&pool, &w, "English 10", vec![w.eli.clone()]).await;
    let english10 = line(&pool, &w, &w.eli, "English 10").await;
    let act = result(&pool, &w, &w.eli, "ACT", None).await;
    let kinds = [
        ("line", LinkInput { transcript_entry_id: Some(english10.clone()), ..link_to(&eng) }),
        ("course", LinkInput { course_id: Some(english.clone()), ..link_to(&course_row) }),
        ("result", LinkInput { external_result_id: Some(act.clone()), ..link_to(&test) }),
        // The same course on another row is a second link, not a repeat.
        ("course on the area row", LinkInput { course_id: Some(english.clone()), ..link_to(&eng) }),
    ];
    for (n, (what, input)) in kinds.into_iter().enumerate() {
        let first = link(&pool, &w.actor, input.clone()).await.unwrap();
        let again = link(&pool, &w.actor, input).await.unwrap();
        assert_eq!(first, again, "{what}: the same link");
        assert_eq!(count(&pool, "college_link").await, n as i64 + 1, "{what}: one link");
    }
    // The database itself holds one per kind, whatever inserts it.
    for (col, id, row) in [
        ("course_id", &english, &course_row),
        ("transcript_entry_id", &english10, &eng),
        ("external_result_id", &act, &test),
    ] {
        let sql =
            format!("INSERT INTO college_link (id, household_id, requirement_id, {col}) VALUES ('dup', $1, $2, $3)");
        let r =
            sqlx::query(sqlx::AssertSqlSafe(sql)).bind(&w.actor.household_id).bind(row).bind(id).execute(&pool).await;
        assert!(r.is_err(), "{col}: a second identical link is refused by the index");
    }
}

/// `college.courseLinks` (COLLEGE_PREP §4.5): each link from a row to a course, with the target's
/// child, the target's name and the row's name; a line or result link is not a course link; an
/// unlinked course is gone; another household's links never show; a co-teacher is refused.
#[tokio::test]
async fn course_links_list() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let eli_target = save(
        &pool,
        &w.actor,
        SaveInput {
            target: target(&w),
            requirements: vec![
                area("mathematics", Some(4.0), None),
                RequirementInput { lab: true, ..area("science", Some(2.0), None) },
                named("course", "Algebra II", Some("required")),
                named("test", "SAT or ACT", Some("required")),
            ],
        },
        today(),
    )
    .await
    .unwrap();
    let june_target = save(
        &pool,
        &w.actor,
        SaveInput {
            target: TargetInput { student_id: w.june.clone(), name: "Example College".into(), ..target(&w) },
            requirements: vec![named("course", "Algebra II", Some("recommended"))],
        },
        today(),
    )
    .await
    .unwrap();
    let (math, lab, alg_row, test_row) = (
        eli_target.requirements[0].id.clone(),
        eli_target.requirements[1].id.clone(),
        eli_target.requirements[2].id.clone(),
        eli_target.requirements[3].id.clone(),
    );
    let june_row = june_target.requirements[0].id.clone();
    let algebra = course(&pool, &w, "Algebra II", vec![w.eli.clone(), w.june.clone()]).await;
    let chem = course(&pool, &w, "Chemistry", vec![w.eli.clone()]).await;
    let math5 = course(&pool, &w, "Math 5", vec![w.eli.clone()]).await;
    let eli_line = line(&pool, &w, &w.eli, "Geometry").await;
    let sat = result(&pool, &w, &w.eli, "SAT", Some(1400.0)).await;
    for input in [
        LinkInput { course_id: Some(algebra.clone()), ..link_to(&alg_row) },
        LinkInput { course_id: Some(algebra.clone()), ..link_to(&math) },
        LinkInput { course_id: Some(algebra.clone()), ..link_to(&june_row) },
        LinkInput { course_id: Some(chem.clone()), ..link_to(&lab) },
        LinkInput { course_id: Some(math5.clone()), ..link_to(&math) },
        // Not course links: never in the list.
        LinkInput { transcript_entry_id: Some(eli_line.clone()), ..link_to(&math) },
        LinkInput { external_result_id: Some(sat.clone()), ..link_to(&test_row) },
    ] {
        link(&pool, &w.actor, input).await.unwrap();
    }
    // Math 5 is unlinked again: it is gone from the list.
    let removed =
        unlink(&pool, &w.actor, LinkInput { course_id: Some(math5.clone()), ..link_to(&math) }).await.unwrap();
    assert_eq!(removed, 1);
    let got = course_links(&pool, &w.actor).await.unwrap();
    let as_tuples: Vec<(&str, &str, &str, &str, &str)> = got
        .iter()
        .map(|l| {
            (l.course_id.as_str(), l.student_id.as_str(), l.requirement_id.as_str(), l.target.as_str(), l.row.as_str())
        })
        .collect();
    let mut want = vec![
        (algebra.as_str(), w.eli.as_str(), math.as_str(), "Sample State University", "Math"),
        (algebra.as_str(), w.eli.as_str(), alg_row.as_str(), "Sample State University", "Algebra II"),
        (algebra.as_str(), w.june.as_str(), june_row.as_str(), "Example College", "Algebra II"),
        (chem.as_str(), w.eli.as_str(), lab.as_str(), "Sample State University", "Lab science"),
    ];
    let mut sorted = as_tuples.clone();
    sorted.sort();
    want.sort();
    assert_eq!(sorted, want, "each course link with its child, target and row");
    assert!(got.iter().all(|l| l.course_id != math5), "an unlinked course is gone");
    // The JSON carries the chip's fields and nothing of the line or the result.
    let v = serde_json::to_value(&got).unwrap();
    let keys: Vec<String> = v[0].as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys.len(), 5, "{keys:?}");
    for k in ["courseId", "studentId", "requirementId", "target", "row"] {
        assert!(keys.iter().any(|x| x == k), "{k} in {keys:?}");
    }
    let text = v.to_string();
    assert!(!text.contains(&eli_line) && !text.contains(&sat) && !text.contains("1400"));
    // Another household sees none of them; a co-teacher is refused.
    let (_, other) = crate::testutil::guardian(&pool).await;
    assert_eq!(course_links(&pool, &other).await.unwrap(), vec![]);
    let co = Actor { role: Role::Coteacher, ..w.actor.clone() };
    assert!(matches!(course_links(&pool, &co).await, Err(CoreError::Forbidden(_))));
    // Deleting the target takes its links with it.
    delete(&pool, &w.actor, &june_target.target.id).await.unwrap();
    let after = course_links(&pool, &w.actor).await.unwrap();
    assert_eq!(after.len(), 3);
    assert!(after.iter().all(|l| l.student_id == w.eli));
}

/// The targets see a result as its id, test name and date: `college.list` carries no score, no
/// percentile and none of their numbers, even for a linked result.
#[tokio::test]
async fn list_never_carries_a_score() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let saved = save(
        &pool,
        &w.actor,
        SaveInput { target: target(&w), requirements: vec![named("test", "SAT or ACT", Some("required"))] },
        today(),
    )
    .await
    .unwrap();
    let sat = result(&pool, &w, &w.eli, "SAT", Some(1437.0)).await;
    link(&pool, &w.actor, LinkInput { external_result_id: Some(sat.clone()), ..link_to(&saved.requirements[0].id) })
        .await
        .unwrap();
    let listing = list(&pool, &w.actor, &w.eli).await.unwrap();
    assert_eq!(
        listing.results,
        vec![ResultRef { id: sat.clone(), test_name: "SAT".into(), taken_on: "2026-10-03".into() }]
    );
    let json = serde_json::to_value(&listing).unwrap();
    /// Every key, and every value that isn't an id (ids are ULIDs, whose digits could be anything).
    fn walk(v: &Value, key: &str, keys: &mut Vec<String>, values: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    keys.push(k.to_lowercase());
                    walk(x, &k.to_lowercase(), keys, values);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, key, keys, values)),
            Value::String(s) if key.ends_with("id") => {
                assert_eq!(s.len(), 26, "{key} is an id");
            }
            other => values.push(other.to_string()),
        }
    }
    let (mut keys, mut values) = (vec![], vec![]);
    walk(&json, "", &mut keys, &mut values);
    for k in &keys {
        assert!(!k.contains("score") && !k.contains("percentile"), "college.list carries {k}");
    }
    for v in &values {
        assert!(!v.contains("1437") && !v.contains("87"), "a score or percentile number in college.list: {v}");
    }
    assert!(values.iter().any(|v| v.contains("SAT")), "the walk saw the result's name");
    // The query itself selects no score column.
    for sql in [RESULTS_SQL, TARGETS_SQL, REQUIREMENTS_SQL, LINKS_SQL] {
        assert!(!sql.contains("scale_score") && !sql.contains("percentile"), "{sql}");
    }
}

/// Drift question 16 (COLLEGE_PREP §4.6, §7.3): Hearth ships no college's requirements. A fresh
/// database (with a household set up) holds no `college_*` rows, there is no `packs/college`, and
/// the plugin content kinds are still exactly v0.8.0's ten.
#[tokio::test]
async fn ships_no_requirements() {
    let pool = open_in_memory().await.unwrap();
    crate::auth::users::setup_guardian(
        &pool,
        crate::auth::users::SetupGuardian {
            guardian_name: "Sam".into(),
            login: "sam".into(),
            password: "a long password".into(),
            household_name: "Home".into(),
            jurisdiction_id: "US-TX".into(),
            timezone: "America/Chicago".into(),
        },
    )
    .await
    .unwrap();
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type='table' AND name LIKE 'college%' ORDER BY name")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(tables, ["college_link", "college_requirement", "college_target"]);
    for t in &tables {
        assert_eq!(count(&pool, t).await, 0, "{t} ships empty");
    }
    let packs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    assert!(packs.is_dir(), "the packs directory is where it was");
    assert!(!packs.join("college").exists(), "no packs/college");
    let mut stack = vec![packs];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            assert!(!name.contains("college"), "a shipped pack file names colleges: {}", e.path().display());
            if e.path().is_dir() {
                stack.push(e.path());
            }
        }
    }
    let kinds: Vec<&str> = crate::plugins::content::KINDS.iter().map(|(k, _)| *k).collect();
    assert_eq!(
        kinds,
        [
            "courses",
            "templates",
            "resources",
            "studies",
            "calendar_overlay",
            "compliance",
            "structure",
            "block_categories",
            "report_layouts",
            "ai_prompts"
        ]
    );
}

/// Drift question 18 (COLLEGE_PREP §4.4, §7.3): the gap view never reads a score. Through
/// `college.gaps`' own loader on the database, Eli's linked SAT with scale score 400 and then 1600
/// gives the same output, which holds no score key and neither number; the queries select no
/// score column.
#[tokio::test]
async fn gaps_never_read_a_score() {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let saved = save(
        &pool,
        &w.actor,
        SaveInput {
            target: target(&w),
            requirements: vec![area("english", Some(1.0), None), named("test", "SAT or ACT", Some("required"))],
        },
        today(),
    )
    .await
    .unwrap();
    let english = line(&pool, &w, &w.eli, "English 9").await;
    link(&pool, &w.actor, LinkInput { transcript_entry_id: Some(english), ..link_to(&saved.requirements[0].id) })
        .await
        .unwrap();
    let sat = result(&pool, &w, &w.eli, "SAT", Some(400.0)).await;
    link(&pool, &w.actor, LinkInput { external_result_id: Some(sat.clone()), ..link_to(&saved.requirements[1].id) })
        .await
        .unwrap();
    let low = serde_json::to_value(gap_view(&pool, &w.actor, &w.eli, today()).await.unwrap()).unwrap();
    sqlx::query("UPDATE external_result SET scale_score=$1 WHERE id=$2")
        .bind(1600.0)
        .bind(&sat)
        .execute(&pool)
        .await
        .unwrap();
    let high = serde_json::to_value(gap_view(&pool, &w.actor, &w.eli, today()).await.unwrap()).unwrap();
    assert_eq!(low, high, "the score changed and the gap view did not");
    let test = &high["targets"][0]["cells"][1];
    assert_eq!(test["state"], "recorded", "the linked result was read: {test}");
    assert_eq!(test["text"], "Recorded · SAT Oct 3, 2026");
    // The linked line (no credits entered yet) is read and counted.
    assert_eq!(high["targets"][0]["cells"][0]["evidence"]["counted"][0]["title"], "English 9");
    fn walk(v: &Value, key: &str, keys: &mut Vec<String>, values: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    keys.push(k.clone());
                    walk(x, &k.to_lowercase(), keys, values);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, key, keys, values)),
            Value::String(s) if key.ends_with("id") => assert_eq!(s.len(), 26, "{key} is an id"),
            other => values.push(other.to_string()),
        }
    }
    let (mut keys, mut values) = (vec![], vec![]);
    walk(&high, "", &mut keys, &mut values);
    assert!(keys.iter().any(|k| k == "results"), "the walk saw the linked results");
    for k in &keys {
        assert!(k != "scaleScore" && !k.to_lowercase().contains("score"), "college.gaps carries {k}");
    }
    for v in &values {
        assert!(!v.contains("400") && !v.contains("1600"), "a score in college.gaps: {v}");
    }
    for sql in [GAP_LINES_SQL, GAP_LINKS_SQL, RESULTS_SQL] {
        assert!(!sql.contains("scale_score") && !sql.contains("percentile"), "{sql}");
    }
}
