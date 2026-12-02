//! Shared pieces of the "creating materials" features (AI_INTEGRATION §5.2, S327 onwards): what a
//! material is about (a textbook part, resolved household-scoped), the level the prompt names,
//! the `round` that makes "ask again" give new material after a discard, the originality and
//! placeholder-name checks every generated item passes, and how a practice answer becomes drafts.
//!
//! Practice is stored as an existing record (ADR-125): an `assignments`/`create` draft whose item
//! labels are the original problems, plus a guardian-only `answer_sheet` document draft. The
//! answers are never on the assignment, so a student never sees them, and AI materials never carry
//! a `structureNodeId`, so the book's own section times, mastery and flags stay about the book's
//! own work. The part of the book is the drafts' `target_id` and `meta.section` only.

use hearth_core::ai::pseudo::leftover_label;
use hearth_core::books::{structure, textbooks};
use hearth_core::drafts;
use hearth_core::students::{self, Student};
use hearth_core::{CoreError, CoreResult, courses};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::cut;
use crate::Ctx;
use crate::commands::proposals::{self, Proposal, required_text};

/// The node kinds a material can be about (the Structure page shows the buttons on these rows).
pub(crate) const MATERIAL_KINDS: [&str; 3] = ["chapter", "section", "lesson_step"];

/// The longest structure text a prompt carries (input schemas: `"maxLength": 200`).
const TITLE_MAX: usize = 200;

/// What a material is about: one part of a textbook, resolved household-scoped.
pub(crate) struct Skill {
    pub student: Student,
    pub course_id: Option<String>,
    pub node_id: String,
    /// The book's title, as the family typed it.
    pub book: String,
    /// The nearest chapter's label ("Chapter 4 Fractions"), or `""` when the part has none.
    pub chapter: String,
    /// The part's own label ("4.3 Adding unlike denominators").
    pub label: String,
    /// Whether the part or its chapter has a title (a bare "1.1" tells the model nothing).
    pub titled: bool,
    /// The originality list: the book's title and every structure title and label in the book.
    pub forbidden: Vec<String>,
}

/// "4.3 Adding unlike denominators"; a chapter reads "Chapter 4 …"; "" when the node has neither.
fn node_label(n: &structure::Node) -> String {
    let number = n.number.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let title = n.title.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let number = match (n.kind.as_str(), number) {
        ("chapter", Some(x)) => Some(format!("Chapter {x}")),
        (_, x) => x.map(String::from),
    };
    [number, title.map(String::from)].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// The originality list for a book: its title and every structure title and label in it (the only
/// book content Hearth has; it never stores book text or problems).
pub(crate) fn originality_list(book_title: &str, all: &[structure::Node]) -> Vec<String> {
    let mut forbidden = vec![book_title.trim().to_string()];
    for n in all {
        if let Some(t) = n.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            forbidden.push(t.to_string());
        }
        let l = node_label(n);
        if !l.is_empty() {
            forbidden.push(l);
        }
    }
    forbidden
}

/// The textbook part `node_id`, read as the actor: `structure::get_node` checks the household
/// through the textbook (another household's node is NotFound), then the textbook, its student and
/// the book's structure (titles and numbers only; Hearth stores no book text).
pub(crate) async fn skill_from_node(ctx: &Ctx, node_id: &str) -> CoreResult<Skill> {
    let actor = ctx.actor()?;
    let pool = ctx.pool();
    let node = structure::get_node(pool, actor, node_id).await?;
    if !MATERIAL_KINDS.contains(&node.kind.as_str()) {
        return Err(CoreError::invalid("nodeId", "Pick a chapter, section or lesson step"));
    }
    let tb = textbooks::get(pool, actor, &node.textbook_id).await?;
    let student = students::get_in(pool, actor, &tb.row.student_id).await?;
    let all = structure::nodes(pool, &tb.row.id).await?;

    // The nearest chapter: the node itself, or its closest chapter ancestor.
    let mut chapter: Option<&structure::Node> = None;
    let mut cur = all.iter().find(|n| n.id == node.id);
    let mut guard = 0;
    while let Some(n) = cur {
        if n.kind == "chapter" {
            chapter = Some(n);
            break;
        }
        guard += 1;
        if guard > all.len() {
            break;
        }
        cur = n.parent_id.as_ref().and_then(|p| all.iter().find(|x| &x.id == p));
    }
    let has_title = |n: &structure::Node| n.title.as_deref().is_some_and(|t| !t.trim().is_empty());
    let titled = has_title(&node) || chapter.is_some_and(has_title);

    let book = cut(tb.book.title.trim(), TITLE_MAX);
    let label = match cut(&node_label(&node), TITLE_MAX) {
        l if l.is_empty() => "This part of the book".to_string(),
        l => l,
    };
    let forbidden = originality_list(&tb.book.title, &all);
    Ok(Skill {
        course_id: tb.row.course_id.clone(),
        node_id: node.id.clone(),
        book,
        chapter: chapter.map(|c| cut(&node_label(c), TITLE_MAX)).unwrap_or_default(),
        label,
        titled,
        forbidden,
        student,
    })
}

/// The longest topic a guardian may type for a material that isn't about a textbook.
pub(crate) const TOPIC_MAX: usize = 120;

/// What a material is about when the guardian types a topic instead of picking a textbook part.
pub(crate) struct Topic {
    pub student: Student,
    pub course_id: String,
    /// Trimmed, 1 to [`TOPIC_MAX`] characters.
    pub topic: String,
}

/// A typed topic for one of the household's students in one of its courses: the student through
/// `students::get_in` (another household's is NotFound), the course through `courses::find` scoped
/// to the actor's household (NotFound likewise), and the student must be enrolled in it.
pub(crate) async fn skill_from_topic(ctx: &Ctx, student_id: &str, course_id: &str, topic: &str) -> CoreResult<Topic> {
    let topic = topic.trim();
    if topic.is_empty() || topic.chars().count() > TOPIC_MAX {
        return Err(CoreError::invalid("topic", format!("Type a topic of 1 to {TOPIC_MAX} characters")));
    }
    let actor = ctx.actor()?;
    let student = students::get_in(ctx.pool(), actor, student_id).await?;
    let course = courses::find(ctx.pool(), &actor.household_id, course_id).await?;
    if !course.student_ids.contains(&student.id) {
        let name = student.display_name.split_whitespace().next().unwrap_or("This student");
        return Err(CoreError::invalid("courseId", format!("{name} isn't in that course")));
    }
    Ok(Topic { student, course_id: course.row.id, topic: topic.to_string() })
}

/// The level a prompt names: the student's grade label, or "school-age". Never a name, an age or
/// the date of birth.
pub(crate) fn level(s: &Student) -> String {
    match cut(s.grade_label.as_deref().unwrap_or_default().trim(), 40) {
        g if g.is_empty() => "school-age".to_string(),
        g => g,
    }
}

/// 1 + the number of earlier runs of `key` about `target_id` whose drafts the guardian discarded
/// (materials C8). It goes into the prompt, so after a discard the next request is a new prompt
/// (a new input hash, a real model call, new material), while a repeat with the drafts still
/// pending, or after they were accepted, is the same prompt and so a cache hit.
pub(crate) async fn round(ctx: &Ctx, key: &str, target_id: &str) -> CoreResult<i64> {
    round_where(ctx, key, target_id, |_| true).await
}

/// [`round`], counting only the discarded runs whose drafts' `meta` passes `about` (S329 counts a
/// reading entry's runs for one chapter only, so a discard on chapter 1 never changes chapter 9's
/// prompt and its cache entry; materials C8).
pub(crate) async fn round_where(
    ctx: &Ctx,
    key: &str,
    target_id: &str,
    about: impl Fn(&Value) -> bool,
) -> CoreResult<i64> {
    let h = &ctx.actor()?.household_id;
    let mut hashes: Vec<String> = vec![];
    for (hash, status, meta) in drafts::decided_runs(ctx.pool(), h, key, target_id).await? {
        if status == "discarded" && about(&meta) && !hashes.contains(&hash) {
            hashes.push(hash);
        }
    }
    Ok(1 + hashes.len() as i64)
}

/// Lowercase letters and digits, single spaces: "Adding  Unlike-Denominators!" → "adding unlike
/// denominators".
pub(crate) fn normalize(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The math symbols in `s`, in order: what `normalize` drops but tells problems apart ("Find 3/4 +
/// 1/8" and "Find 3/4 - 1/8" are two problems; "2 + 3" is not the section number "2.3"). A hyphen
/// or slash between two letters ("two-step", "and/or") is wording, not math, so it is left out.
pub(crate) fn symbols(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let joins_words =
        |i: usize| i > 0 && chars[i - 1].is_alphabetic() && chars.get(i + 1).is_some_and(|n| n.is_alphabetic());
    chars
        .iter()
        .enumerate()
        .filter_map(|(i, &c)| match c {
            '-' | '\u{2212}' | '\u{2013}' if !joins_words(i) => Some('-'),
            '/' if !joins_words(i) => Some('/'),
            '+' | '\u{00D7}' | '\u{00F7}' | '*' | '^' | '=' | '<' | '>' | '\u{2264}' | '\u{2265}' | '\u{2260}'
            | '%' | '\u{221A}' | '(' | ')' | '[' | ']' => Some(c),
            _ => None,
        })
        .collect()
}

const COPIED: &str =
    "This repeats the book's titles or your request word for word. Hearth only keeps original practice";

/// The originality check (the S327 Check). Each item, normalized, must not be empty, must not equal
/// a normalized `forbidden` string of 3 or more characters (a structure title, the book's title,
/// the guardian's note), must not contain a `forbidden` string of 6 or more words, and must not
/// equal another item. "Equal" also compares the math symbols (`symbols`), so problems that differ
/// only by an operator are different problems. Hearth stores no book text, so the structure and the
/// request are all there is to compare with. All or nothing: one copied item refuses the answer.
pub(crate) fn original(field: &str, items: &[&str], forbidden: &[String]) -> CoreResult<()> {
    let banned: Vec<(String, String)> =
        forbidden.iter().map(|f| (normalize(f), symbols(f))).filter(|(f, _)| f.chars().count() >= 3).collect();
    let mut seen: Vec<(String, String)> = vec![];
    for (i, item) in items.iter().enumerate() {
        let key = (normalize(item), symbols(item));
        let n = &key.0;
        let at = format!("{field}[{i}].text");
        if n.is_empty() {
            return Err(CoreError::invalid(at, "This can't be blank"));
        }
        let padded = format!(" {n} ");
        let copied = banned.iter().any(|(f, s)| {
            (*f == key.0 && *s == key.1) || (f.split(' ').count() >= 6 && padded.contains(&format!(" {f} ")))
        });
        if copied {
            return Err(CoreError::invalid(at, COPIED));
        }
        if seen.contains(&key) {
            return Err(CoreError::invalid(at, "This repeats another problem in the set"));
        }
        seen.push(key);
    }
    Ok(())
}

/// Student-facing text never carries a placeholder name: the prompt sends no student name, so a
/// "Student A" the model writes would reach the child unrestored (materials C1).
pub(crate) fn no_labels(field: &str, items: &[&str]) -> CoreResult<()> {
    for (i, item) in items.iter().enumerate() {
        if let Some(l) = leftover_label(item) {
            return Err(CoreError::invalid(
                format!("{field}[{i}].text"),
                format!("The AI used a placeholder name ({l})"),
            ));
        }
    }
    Ok(())
}

/// A practice answer as the output schema shapes it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PracticeOut {
    pub title: String,
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Problem {
    pub text: String,
    pub answer: String,
}

/// What `practice_drafts` takes from code, never from the answer.
pub(crate) struct PracticeKeep<'a> {
    pub student_id: &'a str,
    pub course_id: &'a str,
    /// `practice` (S327) or `review` (S328).
    pub category: &'static str,
    pub due: Option<String>,
    /// The record the material is about (the drafts' `target_id`; never applied).
    pub target_id: &'a str,
    /// The part's label, for the inbox (`meta.section`).
    pub section: &'a str,
}

const STEP: &str = "Work each problem. Show your work.";
const SHEET_NOTE: &str = "Written by AI for you. Check each answer before marking.";

/// A practice answer (already checked for originality and names) → one group of two drafts about
/// `k.target_id`: an `assignments`/`create` (the problems as items, 1 point each, graded by the
/// parent, no structure node), checked now as `assignment.create` will check it, and a
/// guardian-only `answer_sheet` document listing each problem with its answer (accepting it
/// writes nothing).
pub(crate) async fn practice_drafts(ctx: &Ctx, out: &PracticeOut, k: &PracticeKeep<'_>) -> CoreResult<Vec<Proposal>> {
    let title = cut(&required_text("title", &out.title)?, 120);
    let mut items: Vec<Value> = vec![];
    let mut lines: Vec<String> = vec![];
    for (i, p) in out.problems.iter().enumerate() {
        let text = required_text("text", &p.text).map_err(|e| proposals::at("problems", i, e))?;
        let answer = required_text("answer", &p.answer).map_err(|e| proposals::at("problems", i, e))?;
        lines.push(format!("{}. {text}\n   Answer: {answer}", i + 1));
        items.push(json!({ "label": text, "points": 1 }));
    }
    let data = json!({
        "courseId": k.course_id,
        "studentId": k.student_id,
        "title": title,
        "steps": [{ "id": "work", "label": STEP }],
        "answerMode": "answer",
        "gradingMode": "parent",
        "category": k.category,
        "pointsPossible": items.len(),
        "dueDate": k.due,
        "items": items,
    });
    let section = json!({ "section": { "label": k.section } });
    let mut work = proposals::assignment_create(ctx, data, section.clone()).await?;
    work.target_id = Some(k.target_id.to_string());
    let body = format!("{SHEET_NOTE}\n\n{}", lines.join("\n"));
    let mut sheet = Proposal::document(
        "answer_sheet",
        &format!("Answers: {title}"),
        &body,
        json!({ "studentIds": [k.student_id], "courseId": k.course_id }),
    );
    sheet.target_id = Some(k.target_id.to_string());
    sheet.meta = section;
    Ok(vec![work, sheet])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn normalizing_keeps_letters_and_digits() {
        assert_eq!(normalize("  Adding  Unlike-Denominators! "), "adding unlike denominators");
        assert_eq!(normalize("4.3 Fractions"), "4 3 fractions");
        assert_eq!(normalize("?!"), "");
    }

    #[test]
    fn original_refuses_titles_requests_and_repeats() {
        let banned = f(&["Adding unlike denominators", "1.1", "Use pizza slices to show every fraction please"]);
        // A structure title, in any case or punctuation, is refused, with the item's place.
        let e = original("problems", &["Find 1/2 + 1/3.", "adding UNLIKE denominators!"], &banned).unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "problems[1].text" && message.contains("word for word")),
            "{e:?}"
        );
        // A short title is only refused when it is the whole item; a 6+ word request is refused
        // anywhere in an item.
        assert!(original("problems", &["Adding unlike denominators is fun: find 1/2 + 1/3."], &banned).is_ok());
        assert!(original("problems", &["12"], &f(&["12"])).is_ok(), "under 3 characters is not compared");
        assert!(original("problems", &["1.1"], &f(&["1.1"])).is_err(), "a bare section number is");
        let e = original("problems", &["Now use pizza slices to show every fraction, please: 1/4 + 1/8"], &banned)
            .unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "problems[0].text"), "{e:?}");
        // Two identical problems, or a blank one, are refused.
        let e = original("problems", &["Find 2/5 + 1/10.", "find 2/5 + 1/10"], &banned).unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "problems[1].text" && message.contains("repeats another")),
            "{e:?}"
        );
        assert!(original("problems", &["..."], &banned).is_err());
        assert!(original("problems", &["Find 2/5 + 1/10.", "Find 3/5 + 1/10."], &banned).is_ok());
    }

    #[test]
    fn problems_that_differ_by_an_operator_are_different() {
        // Same words and numbers, another operation: two problems, not a repeat.
        let set = ["Find 3/4 + 1/8.", "Find 3/4 - 1/8.", "Find 3/4 \u{00D7} 1/8.", "Find 3/4 \u{00F7} 1/8."];
        assert!(original("problems", &set, &[]).is_ok());
        assert!(original("problems", &["Solve x + 3 = 7.", "Solve x - 3 = 7."], &[]).is_ok());
        assert!(original("problems", &["Is 7 > 5?", "Is 7 < 5?"], &[]).is_ok());
        // A sum is not the bare section number it shares digits with; the number itself is.
        let numbers = f(&["2.3", "Chapter 2"]);
        assert!(original("problems", &["2 + 3"], &numbers).is_ok());
        assert!(original("problems", &["2.3"], &numbers).is_err());
        // Wording hyphens and slashes don't hide a copied title.
        let titles = f(&["Two step equations", "Rates and ratios"]);
        assert!(original("problems", &["Two-step equations"], &titles).is_err());
        assert!(original("problems", &["Find 2 + 3", "find 2+3"], &[]).is_err(), "spacing alone is a repeat");
        assert_eq!(symbols("Two-step x-3, and/or 3/4 \u{2212} 1"), "-/-");
    }

    #[test]
    fn no_labels_refuses_placeholder_names() {
        assert!(no_labels("problems", &["You pour 1/3 cup."]).is_ok());
        let e = no_labels("problems", &["You pour 1/3 cup.", "Student A has 3/4 of a pie."]).unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "problems[1].text" && message.contains("Student A")),
            "{e:?}"
        );
    }
}
