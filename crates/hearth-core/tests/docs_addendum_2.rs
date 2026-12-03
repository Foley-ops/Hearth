//! Addendum 2 documentation (BUILD_PLAN_3 S384): the user guide, DEFERRED.md, DECISIONS.md and
//! the v0.8.1 release notes say what COLLEGE_PREP.md asks them to.

use std::path::PathBuf;

fn doc(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display())).replace("\r\n", "\n")
}

/// The `## ` headings of a Markdown file, in order (lines inside code fences are skipped).
fn headings(text: &str) -> Vec<&str> {
    let mut fenced = false;
    text.lines()
        .filter(|l| {
            if l.starts_with("```") {
                fenced = !fenced;
            }
            !fenced && l.starts_with("## ")
        })
        .collect()
}

/// The text of the `## ` section whose heading line is exactly `heading`, up to the next `## `.
fn section<'a>(text: &'a str, heading: &str) -> &'a str {
    let start = text.find(&format!("\n{heading}\n")).unwrap_or_else(|| panic!("no heading {heading:?}")) + 1;
    let body = &text[start + heading.len()..];
    let end = body.find("\n## ").map_or(body.len(), |i| i + 1);
    &body[..end]
}

const S14: &str = "## 14. Subject balance, the high-school record and college targets";
const S15: &str = "## 15. Getting help";

#[test]
fn user_guide_covers_addendum_2() {
    let guide = doc("USER_GUIDE.md");
    let hs = headings(&guide);

    // §14 is new and sits right before Getting help, which is now §15 and the last section.
    let i14 = hs.iter().position(|h| *h == S14).expect("§14 heading");
    let i15 = hs.iter().position(|h| *h == S15).expect("§15 heading");
    assert_eq!(i15, i14 + 1, "§14 comes right before §15: {hs:?}");
    assert_eq!(i15, hs.len() - 1, "Getting help stays the last section: {hs:?}");
    assert_eq!(hs[i14 - 1], "## 13. Connecting an AI app", "§14 follows §13: {hs:?}");
    assert!(!guide.contains("## 14. Getting help"), "the old number is gone");
    // Every numbered section is numbered in order, 1 to 15, once.
    let numbers: Vec<u32> =
        hs.iter().filter_map(|h| h[3..].split_once(". ").and_then(|(n, _)| n.parse().ok())).collect();
    assert_eq!(numbers, (1..=15).collect::<Vec<_>>(), "sections are numbered 1–15 in order");

    // "About me" is in §6, the student portal section.
    let s6 = section(&guide, "## 6. Student sign-in on a tablet or browser");
    assert!(s6.contains("About me"), "§6 names About me");
    assert!(s6.contains("My goals"), "§6 says what About me holds");

    // §14 says Hearth knows no college's requirements, and covers every topic S384 lists.
    let s14 = section(&guide, S14);
    assert!(
        s14.contains("Hearth doesn't know any college's requirements"),
        "§14 has the sentence \"Hearth doesn't know any college's requirements\""
    );
    for topic in [
        "Settings → Courses → Subjects", // areas
        "Never guesses one",             // areas are never guessed
        "Progress → Subject balance",    // the balance section
        "Add a past course",             // past courses
        "**Files**",                     // files on a line
        "two areas is entered as two lines",
        "High-school credits by area",
        "exactly as you type them", // GPA as typed
        "It doesn't calculate a GPA",
        "Build transcript PDF",
        "Export record",
        "Find a college's requirements", // finding a target
        "Add a target",                  // entering a target
        "source address",
        "The gap view",
        "Counts toward",
        "Settings → Students", // reading a child's goals
    ] {
        assert!(s14.to_lowercase().contains(&topic.to_lowercase()), "§14 covers {topic:?}");
    }
}

#[test]
fn deferred_and_decisions_are_logged() {
    let deferred = doc("DEFERRED.md");
    // COLLEGE_PREP §8's four rows, each a table row with an item, why a person, and what stands in.
    for item in [
        "Wording of the \"Find a college's requirements\" helper",
        "Default `college.search_url`",
        "Plugin courses carrying an area",
        "Word documents as attachments",
    ] {
        let rows: Vec<&str> = deferred.lines().filter(|l| l.starts_with(&format!("| {item}"))).collect();
        assert_eq!(rows.len(), 1, "DEFERRED.md has one row for {item:?}");
        let cells = rows[0].trim_end().trim_matches('|').split(" | ").count();
        assert_eq!(cells, 3, "the {item:?} row has three cells: {}", rows[0]);
        assert!(rows[0].contains("COLLEGE_PREP §8"), "the {item:?} row cites COLLEGE_PREP §8");
    }

    let decisions = doc("DECISIONS.md");
    let adrs: Vec<&str> = headings(&decisions).into_iter().filter(|h| h.starts_with("## ADR-")).collect();
    for (n, words) in [
        (186, "Addendum 2 scope"),
        (187, "Subject balance is built on course links"),
        (188, "College targets are household-entered only"),
        (189, "Search link only; Hearth fetches nothing"),
    ] {
        let found: Vec<&&str> = adrs.iter().filter(|h| h.starts_with(&format!("## ADR-{n}:"))).collect();
        assert_eq!(found.len(), 1, "DECISIONS.md has ADR-{n} once");
        assert!(found[0].contains(words), "ADR-{n} is {words:?}: {}", found[0]);
    }
    // The narrower decisions COLLEGE_PREP §8 names are recorded too, each in an ADR after ADR-185.
    let after = &decisions[decisions.find("## ADR-186:").expect("ADR-186")..];
    for words in [
        "labels that mirror CDS C5",
        "never guessed",
        "copied once",
        "`completed`, not the grade",
        "`course.get` for the long texts",
        "Counts toward links count through lines",
        "never a score",
        "`goals.*` commands, not `student.*`",
        "carries `household_id`",
        "`$N` placeholders",
    ] {
        assert!(after.contains(words), "DECISIONS.md records {words:?}");
    }
}

#[test]
fn release_notes_have_v0_8_1() {
    let notes = doc("RELEASE_NOTES.md");
    // Changes after the newest release sit under "## Unreleased" above it.
    let all = headings(&notes);
    let hs: Vec<_> = all.iter().copied().filter(|h| *h != "## Unreleased").collect();
    assert!(all.iter().position(|h| *h == "## Unreleased").is_none_or(|i| i == 0), "Unreleased comes first: {all:?}");
    assert_eq!(hs.first(), Some(&"## v0.8.1"), "v0.8.1 is the newest release: {hs:?}");
    assert_eq!(hs.iter().filter(|h| **h == "## v0.8.1").count(), 1, "one v0.8.1 section");
    assert_eq!(hs.get(1), Some(&"## v0.8.0"), "v0.8.0 follows it");
    let v081 = section(&notes, "## v0.8.1");
    for words in [
        "Subject balance",
        "Add a past course",
        "Export record",
        "College targets",
        "Hearth doesn't know any college's requirements",
        "Counts toward",
        "About me",
        "Hearth never awards a credit or calculates a GPA",
        "DEFERRED.md",
    ] {
        assert!(v081.contains(words), "the v0.8.1 notes mention {words:?}");
    }
}
