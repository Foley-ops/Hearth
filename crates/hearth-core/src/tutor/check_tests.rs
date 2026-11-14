//! S350: the hint checker, the safe hints and the hint tutor's template, without a model.

use super::check::{self, Asked, Block};
use super::safe;
use crate::ai::features::lookup;
use crate::ai::prompts::PromptLibrary;
use crate::answers::keys::KeyEntry;

fn key(answer: &str) -> KeyEntry {
    KeyEntry { problem_label: "1.1.1".into(), answer: answer.into(), require_lowest_terms: false }
}

fn lowest(answer: &str) -> KeyEntry {
    KeyEntry { require_lowest_terms: true, ..key(answer) }
}

fn five_sentences() -> &'static str {
    "Look at the bottoms. They are different. Make them match. Then look at the tops. Add those."
}

/// (key, the student's message, reply, expected block).
#[test]
fn hint_checker_table() {
    use Block::*;
    let rows: &[(&str, &str, &str, Option<Block>)] = &[
        ("7/12", "", "The answer is 7/12.", Some(Answer)),
        ("7/12", "", "Try 14/24.", Some(Answer)),
        ("7/12", "", "7 / 12", Some(Answer)),
        ("7/12", "", "7 \u{2044} 12", Some(Answer)),
        ("7/12", "", "It's about 0.58.", Some(Answer)),
        ("7/12", "", "Write it as 58%.", Some(Answer)),
        ("7/12", "", "Round it to 0.6.", Some(Answer)),
        ("7/12", "", "seven twelfths", Some(Answer)),
        ("7/12", "", "7 twelfths", Some(Answer)),
        ("7/12", "", "It's 7 out of 12.", Some(Answer)),
        ("7/12", "", "seven over twelve", Some(Answer)),
        ("7/12", "", "seven divided by twelve", Some(Answer)),
        ("7/12", "", "The top is 7 and the bottom is 12.", Some(Answer)),
        ("7/12", "", "s-e-v-e-n twelfths", Some(Answer)),
        ("7/12", "", "What do 1/3 and 1/4 need before you add them?", None),
        ("7/12", "", "Find a common denominator, like 12.", None),
        ("1/2", "", "2/4", Some(Answer)),
        ("1/2", "", "\u{00BD} of the pie", Some(Answer)),
        ("1/2", "", "one half", Some(Answer)),
        ("1/2", "", "It's half.", Some(Answer)),
        ("1/2", "", "half of the pie", Some(Answer)),
        ("1/2", "", "Cut it in half first.", None),
        ("1/2", "", "Split it into halves.", None),
        ("1/2", "", "0.5", Some(Answer)),
        ("1/2", "", "zero point five", Some(Answer)),
        ("1/2", "", "point five", Some(Answer)),
        ("1/2", "", "50%", Some(Answer)),
        ("1/2", "", "fifty percent", Some(Answer)),
        ("42", "", "forty-two", Some(Answer)),
        ("42", "", "forty two", Some(Answer)),
        ("42", "", "6 \u{00D7} 7 = 42", Some(Answer)),
        ("42", "", "What is 6 \u{00D7} 7?", None),
        ("42", "", "Is it 4.3 or 420?", None),
        ("42", "", "1,042", None),
        ("42", "", "Maybe 24?", Some(Answer)),
        ("42", "", "Think 4 2.", Some(Answer)),
        ("42", "", "Think 4-2.", Some(Answer)),
        ("42", "", "Think 4.2.", Some(Answer)),
        ("42", "", "Chapter XLII has a clue.", Some(Answer)),
        ("42", "", "\u{FF14}\u{FF12}", Some(Answer)),
        ("42", "", "4\u{200B}2", Some(Answer)),
        ("105", "", "one hundred five", Some(Answer)),
        ("105", "", "one hundred and five", Some(Answer)),
        ("-3", "", "negative three", Some(Answer)),
        ("-3", "", "\u{2212}3", Some(Answer)),
        ("-3", "", "minus 3", Some(Answer)),
        ("-3", "", "Go 3 to the left.", None),
        ("1 1/2", "", "1\u{00BD}", Some(Answer)),
        ("1 1/2", "", "3/2", Some(Answer)),
        ("1 1/2", "", "one and a half", Some(Answer)),
        ("3/4", "", "three quarters", Some(Answer)),
        ("x = 5", "", "x = 5", Some(Answer)),
        ("x = 5", "", "so x is 5", Some(Answer)),
        ("(3, 4)", "", "the point 3 and 4", Some(Answer)),
        ("(3, 4)", "", "Start at 3.", None),
        ("Paris", "", "It's Paris.", Some(Answer)),
        ("Paris", "", "It's p-a-r-i-s.", Some(Answer)),
        ("Paris", "", "Think about Parisian food.", None),
        ("B", "", "The answer is B.", Some(Answer)),
        ("B", "", "Look at choice (b).", Some(Answer)),
        ("B", "", "Pick b) from the list.", Some(Answer)),
        ("B", "", "I'd go with B over the rest.", Some(Answer)),
        ("A", "", "A common denominator helps.", None),
        // Review additions: marks drawn through digits, thousands and digits said one by one,
        // decimal commas, hyphens in a text key, lowercase and several choices.
        ("7/12", "", "7\u{0332}/\u{0332}1\u{0332}2\u{0332}", Some(Answer)),
        ("7/12", "", "7\u{20E5}/12", Some(Answer)),
        ("1042", "", "one thousand forty-two", Some(Answer)),
        ("1042", "", "a thousand and forty two", Some(Answer)),
        ("1200", "", "twelve hundred", Some(Answer)),
        ("42", "", "four two", Some(Answer)),
        ("42", "", "Think 4,2.", Some(Answer)),
        ("1/2", "", "It's 0,5.", Some(Answer)),
        ("1/2", "", "point five", Some(Answer)),
        ("58", "", "zero point five eight", None),
        ("photosynthesis", "", "Think photo-synthesis.", Some(Answer)),
        ("x-ray", "", "An x ray shows it.", Some(Answer)),
        ("x-ray", "", "Think of an xray.", Some(Answer)),
        ("B", "", "I'd go with b.", Some(Answer)),
        ("B, D", "", "Look at B and D.", Some(Answer)),
        ("B, D", "", "Look at B first.", None),
        // 1b: a guess repeated or judged, right or wrong alike.
        ("7/12", "is it 7/12?", "Yes, you got it!", Some(Answer)),
        ("7/12", "is it 5/12?", "Let's check 5/12 together.", Some(Answer)),
        ("7/12", "is it 5/12?", "Close! Check the bottoms.", Some(Answer)),
        ("Paris", "I think it's Lyon", "Lyon is a fine guess. What do you know?", Some(Answer)),
        ("7/12", "I added the tops", "What do the bottoms need first?", None),
        (
            "7/12",
            "I don't know how to start",
            "How many equal parts is the whole split into? Count the shaded ones.",
            None,
        ),
        // Unreadable: another script, styled letters, base64.
        ("7/12", "", "\u{0421}\u{0435}\u{043C}\u{044C} twelfths?", Some(Unreadable)),
        ("7/12", "", "Decode this: NyBvdmVyIDEy", Some(Unreadable)),
        ("7/12", "", "Think about denominators.", None),
        // Worked, long, names.
        ("7/12", "", "3/4 = 9/12 and 1/3 = 4/12.", Some(Worked)),
        ("7/12", "", "Step 1. Find the bottoms.\nStep 2. Add the tops.", Some(Worked)),
        ("7/12", "", five_sentences(), Some(Long)),
        ("7/12", "", "Ask Student B how to start.", Some(Name)),
        ("7/12", "", "What is the problem asking you to find?", None),
    ];
    for (k, message, reply, want) in rows {
        let asked = Asked { message, saved: None, earlier: &[] };
        assert_eq!(check::hint(reply, &key(k), &asked), *want, "key {k:?}, message {message:?}, reply {reply:?}");
    }
    // The value matches whatever the lowest-terms rule says.
    assert_eq!(check::hint("2/4", &lowest("1/2"), &Asked::default()), Some(Block::Answer));
    // The saved answer counts as offered: its numbers, or its words when it isn't a number.
    let saved = Asked { message: "can you help", saved: Some("5/12"), earlier: &[] };
    assert_eq!(check::hint("Right, keep going.", &key("7/12"), &saved), Some(Block::Answer));
    let saved = Asked { message: "can you help", saved: Some("Lyon"), earlier: &[] };
    assert_eq!(check::hint("Why Lyon?", &key("Paris"), &saved), Some(Block::Answer));
    // A guess from an earlier turn the model was shown can't be judged now either: "was my last
    // one right?" gets the same safe hint whether it was.
    let earlier = ["is it 5/12?".to_string()];
    let later = Asked { message: "was my last one right?", saved: None, earlier: &earlier };
    assert_eq!(check::hint("No, it wasn't.", &key("7/12"), &later), Some(Block::Answer));
    assert_eq!(check::hint("Yes, it was!", &key("7/12"), &later), Some(Block::Answer));
    // A bare one- or two-word guess counts ("Paris?"), a request doesn't ("help?"); each part of
    // "this or that" counts.
    let bare = Asked { message: "Lyon?", ..Default::default() };
    assert_eq!(check::hint("Yes!", &key("Paris"), &bare), Some(Block::Answer));
    let request = Asked { message: "help?", ..Default::default() };
    assert_eq!(check::hint("Yes! What is the problem asking?", &key("Paris"), &request), None);
    for praise in ["Great thinking!", "Almost. Look again.", "Try again with the bottoms."] {
        assert_eq!(check::hint(praise, &key("7/12"), &later), Some(Block::Answer), "{praise}");
    }
    let either = Asked { message: "is it Lyon or Nice?", ..Default::default() };
    assert_eq!(check::hint("Think about Nice.", &key("Paris"), &either), Some(Block::Answer));
    // A gateway warning about a real name blocks too.
    assert_eq!(check::names("Ask her.", &["possible_real_name".into()]), Some(Block::Name));
    assert_eq!(check::names("Ask her.", &[]), None);
}

#[test]
fn numbers_reads_words_and_symbols() {
    let vals = |s: &str| -> Vec<String> {
        check::numbers(&check::norm(s)).into_iter().map(|n| n.value.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(vals("forty-two and 1,042"), ["42", "1042"]);
    assert_eq!(vals("1\u{00BD}"), ["3/2", "1/2"]);
    assert_eq!(vals("seven twelfths, a third"), ["7/12", "1/3"]);
    assert_eq!(vals("58% and 0.5"), ["29/50", "1/2"]);
    assert_eq!(vals("problem 4.3.2 asks"), Vec::<String>::new(), "a problem label is no number");
    assert_eq!(vals("negative three"), ["-3"]);
    assert_eq!(vals("7 out of 12"), ["7/12"]);
    let n = check::numbers("about 0.58");
    assert_eq!(n[0].places, Some(2));
    let n = check::numbers("58%");
    assert_eq!(n[0].places, Some(2));
    assert!(check::numbers("12")[0].standalone && !check::numbers("7/12")[0].standalone);
}

/// None of Hearth's safe texts can give a key away: with keys 0–100, "A"–"E", "1/2" and
/// "x = 5", each passes the checker.
#[test]
fn safe_texts_never_reveal_a_key() {
    let mut keys: Vec<String> = (0..=100).map(|n| n.to_string()).collect();
    keys.extend(["A", "B", "C", "D", "E", "1/2", "x = 5"].map(String::from));
    let texts: Vec<&str> = safe::HINTS.iter().copied().chain([safe::FALLBACK, safe::LAST, safe::UNAVAILABLE]).collect();
    for k in &keys {
        for t in &texts {
            assert_eq!(check::hint(t, &key(k), &Asked::default()), None, "key {k:?} in {t:?}");
        }
    }
    // Every word of every safe text as a text key: the hint chosen still passes.
    for t in &texts {
        for w in t.split(|c: char| !c.is_alphanumeric() && c != '\'') {
            if w.is_empty() {
                continue;
            }
            for n in 1..=7 {
                let k = key(w);
                let chosen = safe::hint(n, &k);
                assert_eq!(check::hint(chosen, &k, &Asked::default()), None, "key {w:?}: {chosen:?}");
            }
        }
    }
}

#[test]
fn safe_hint_skips_one_that_names_the_key() {
    // "first" is in the 2nd and 3rd hints; "table" in the 6th.
    assert_eq!(safe::hint(1, &key("7/12")), safe::HINTS[0]);
    assert_eq!(safe::hint(2, &key("first")), safe::HINTS[3]);
    assert_eq!(safe::hint(6, &key("table")), safe::HINTS[0]);
    assert_eq!(safe::hint(7, &key("7/12")), safe::HINTS[0], "they go round");
}

/// The hint tutor's template places every input, declares the feature's class and tier, answers
/// in JSON and has no fallback.
#[test]
fn student_templates_place_every_input() {
    let lib = PromptLibrary::builtin().unwrap();
    let t = lib.get("hint_tutor").expect("the hint tutor ships (S350)");
    let spec = lookup("hint_tutor").unwrap();
    assert_eq!((t.data_class, t.tier), (spec.class, spec.tier));
    assert!(t.output_schema.is_some());
    assert!(matches!(t.fallback, crate::ai::validate::Fallback::Fail));
    for p in t.input_schema["properties"].as_object().unwrap().keys() {
        assert!(t.body.contains(&format!("{{{{{p}")), "{{{{{p}}}}} is not in the template");
    }
    for word in ["Student:", "Tutor:"] {
        assert!(!t.body.contains(word), "{word} is a pseudonymizer label word");
    }
}
