//! Assessment pack format (PROJECT §8.6). A pack is a manifest (`assessment.yaml`) that may point at
//! a skills map file and per-section item globs (`items/s1/*.yaml`). Loading inlines those files,
//! validates the result against `schemas/assessment-pack.schema.json`, then checks what a schema
//! cannot: references, unique ids, answer ranges and forward-only routes (so delivery always ends).

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SCHEMA: &str = include_str!("../../schemas/assessment-pack.schema.json");
/// The manifest file name inside a pack directory or `.hpack`.
pub const MANIFEST: &str = "assessment.yaml";
/// Route target that ends the assessment.
pub const STOP: &str = "stop";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssessmentPack {
    pub id: String,
    pub version: String,
    pub title: String,
    pub authors: Vec<Author>,
    pub subject: String,
    pub grade_band: Vec<String>,
    #[serde(default)]
    pub status: PackStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    pub license: String,
    pub skills: Vec<Skill>,
    pub sections: Vec<Section>,
    pub scoring: Scoring,
    /// Adaptive delivery (IRT). Only used when every item carries calibrated `irt` parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adaptive: Option<Adaptive>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Adaptive {
    pub model: super::irt::Model,
    #[serde(default = "se_target")]
    pub se_target: f64,
    #[serde(default = "min_items")]
    pub min_items: usize,
    #[serde(default = "max_items")]
    pub max_items: usize,
}

fn se_target() -> f64 {
    0.3
}
fn min_items() -> usize {
    5
}
fn max_items() -> usize {
    30
}

impl Adaptive {
    pub fn stop_rule(&self) -> super::irt::StopRule {
        super::irt::StopRule { se_target: self.se_target, min_items: self.min_items, max_items: self.max_items }
    }
}

/// A placement band on the ability scale (adaptive packs).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AbilityBand {
    pub min_theta: f64,
    pub label: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackStatus {
    #[default]
    Published,
    /// Shown everywhere as "Demo only, not for placement".
    Demo,
    Draft,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Author {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credentials: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Skill {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub prerequisites: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Section {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub skill: String,
    pub items: Vec<Item>,
    pub route: Route,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Route {
    pub pass_if: String,
    pub on_pass: String,
    pub on_fail: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ItemType {
    MultipleChoice,
    Numeric,
    /// Scored by the parent (or against the rubric).
    ShortText,
    /// Scored by the parent.
    Upload,
    /// The parent listens and records words correct per minute.
    ReadAloud,
}

impl ItemType {
    /// Items Hearth scores itself; the rest wait for the parent.
    pub fn auto_scored(self) -> bool {
        matches!(self, ItemType::MultipleChoice | ItemType::Numeric)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Item {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: ItemType,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    #[serde(default = "one")]
    pub points: u32,
    pub skills: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standards: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rubric: Vec<RubricLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_wcpm: Option<u32>,
    /// Calibrated item parameters (difficulty `b`, discrimination `a` for 2PL).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub irt: Option<super::irt::Params>,
}

fn one() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RubricLevel {
    pub points: u32,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Scoring {
    pub report: String,
    pub placement_rule: String,
    /// Section id → placement wording, e.g. `s3: "Ready for Grade 2 math"`.
    #[serde(default)]
    pub placements: BTreeMap<String, String>,
    /// Wording when no section was passed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub none_passed: Option<String>,
    /// `ability_band` placement: bands by estimated ability, lowest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ability_bands: Vec<AbilityBand>,
}

/// A parsed `pass_if` rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PassRule {
    /// At least `n` of the section's `of` items correct.
    Count { n: u32, of: u32 },
    /// At least this percentage of the section's points.
    Percent(u32),
}

impl PassRule {
    pub fn parse(s: &str) -> Option<PassRule> {
        let s = s.trim().strip_prefix(">=")?.trim();
        if let Some(p) = s.strip_suffix('%') {
            return p.trim().parse().ok().filter(|p| *p <= 100).map(PassRule::Percent);
        }
        let (n, of) = s.split_once('/')?;
        Some(PassRule::Count { n: n.trim().parse().ok()?, of: of.trim().parse().ok()? })
    }

    /// Whether `correct` items (or `earned` of `possible` points) pass.
    pub fn passes(self, correct: u32, earned: f64, possible: f64) -> bool {
        match self {
            PassRule::Count { n, .. } => correct >= n,
            PassRule::Percent(p) => possible > 0.0 && earned * 100.0 >= possible * f64::from(p),
        }
    }
}

impl Section {
    pub fn pass_rule(&self) -> PassRule {
        PassRule::parse(&self.route.pass_if).unwrap_or(PassRule::Percent(100))
    }
}

impl AssessmentPack {
    /// Adaptive delivery is on only when the pack asks for it and ships calibration for every item.
    pub fn adaptive_enabled(&self) -> bool {
        self.adaptive.is_some() && self.sections.iter().all(|s| s.items.iter().all(|i| i.irt.is_some()))
    }

    /// Every item, in pack order.
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.sections.iter().flat_map(|s| s.items.iter())
    }

    pub fn section(&self, id: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.id == id)
    }
    pub fn item(&self, id: &str) -> Option<(&Section, &Item)> {
        self.sections.iter().find_map(|s| s.items.iter().find(|i| i.id == id).map(|i| (s, i)))
    }
}

/// Load a pack from a directory on disk.
pub fn load_dir(dir: &std::path::Path) -> Result<AssessmentPack, Vec<String>> {
    let mut files = BTreeMap::new();
    collect(dir, dir, &mut files).map_err(|e| vec![format!("Could not read the pack: {e}")])?;
    load(&files)
}

fn collect(root: &std::path::Path, dir: &std::path::Path, out: &mut BTreeMap<String, String>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        if p.is_dir() {
            collect(root, &p, out)?;
        } else if p.extension().is_some_and(|x| x == "yaml" || x == "yml") {
            let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            out.insert(rel, std::fs::read_to_string(&p)?);
        }
    }
    Ok(())
}

/// Load a pack from its files (relative path → text), as found in a directory or an `.hpack`.
pub fn load(files: &BTreeMap<String, String>) -> Result<AssessmentPack, Vec<String>> {
    let resolved = resolve(files)?;
    validate_value(&resolved)?;
    let pack: AssessmentPack = serde_json::from_value(resolved).map_err(|e| vec![e.to_string()])?;
    check(&pack)?;
    Ok(pack)
}

fn yaml(files: &BTreeMap<String, String>, path: &str) -> Result<Value, Vec<String>> {
    let text = files.get(path).ok_or_else(|| vec![format!("{path}: file not found in the pack")])?;
    serde_yaml_ng::from_str(text).map_err(|e| vec![format!("{path}: {e}")])
}

/// `items/s1/*.yaml` matches files directly in `items/s1/` ending in `.yaml`.
fn glob<'a>(files: &'a BTreeMap<String, String>, pattern: &str) -> Vec<&'a String> {
    let (dir, name) = pattern.rsplit_once('/').unwrap_or(("", pattern));
    let (pre, post) = name.split_once('*').unwrap_or((name, ""));
    files
        .keys()
        .filter(|k| {
            let (kd, kn) = k.rsplit_once('/').unwrap_or(("", k));
            kd == dir
                && if name.contains('*') {
                    kn.len() >= pre.len() + post.len() && kn.starts_with(pre) && kn.ends_with(post)
                } else {
                    kn == name
                }
        })
        .collect()
}

/// Inline `skills_map` and item globs so the whole pack is one JSON value.
fn resolve(files: &BTreeMap<String, String>) -> Result<Value, Vec<String>> {
    let mut m = yaml(files, MANIFEST)?;
    let obj = m.as_object_mut().ok_or_else(|| vec![format!("{MANIFEST}: expected a mapping")])?;
    if let Some(Value::String(path)) = obj.remove("skills_map") {
        let v = yaml(files, &path)?;
        let skills = match v {
            Value::Object(mut o) => o.remove("skills").unwrap_or(Value::Null),
            other => other,
        };
        obj.insert("skills".into(), skills);
    }
    if let Some(Value::Array(sections)) = obj.get_mut("sections") {
        for s in sections {
            if let Some(Value::String(pattern)) = s.get("items").cloned() {
                let paths = glob(files, &pattern);
                if paths.is_empty() {
                    return Err(vec![format!("{pattern}: no item files match")]);
                }
                let mut items = Vec::new();
                for p in paths {
                    match yaml(files, p)? {
                        Value::Array(v) => items.extend(v),
                        one => items.push(one),
                    }
                }
                s["items"] = Value::Array(items);
            }
        }
    }
    Ok(m)
}

/// Validate a resolved pack against the JSON Schema; errors read "/sections/0/route: …".
pub fn validate_value(v: &Value) -> Result<(), Vec<String>> {
    let schema: Value = serde_json::from_str(SCHEMA).expect("schema is valid JSON");
    let validator = jsonschema::validator_for(&schema).expect("schema compiles");
    let errs: Vec<String> = validator
        .iter_errors(v)
        .map(|e| {
            let at = e.instance_path().to_string();
            format!("{}: {e}", if at.is_empty() { "/" } else { &at })
        })
        .collect();
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

/// Checks a schema cannot express.
pub fn check(p: &AssessmentPack) -> Result<(), Vec<String>> {
    let mut errs = Vec::new();
    let skills: HashSet<&str> = p.skills.iter().map(|s| s.id.as_str()).collect();
    if skills.len() != p.skills.len() {
        errs.push("skills: ids must be unique".to_string());
    }
    for s in &p.skills {
        for pre in &s.prerequisites {
            if !skills.contains(pre.as_str()) {
                errs.push(format!("skill {}: unknown prerequisite {pre}", s.id));
            }
        }
    }
    let order: BTreeMap<&str, usize> = p.sections.iter().enumerate().map(|(i, s)| (s.id.as_str(), i)).collect();
    if order.len() != p.sections.len() {
        errs.push("sections: ids must be unique".to_string());
    }
    let mut items = HashSet::new();
    for (i, s) in p.sections.iter().enumerate() {
        if !skills.contains(s.skill.as_str()) {
            errs.push(format!("section {}: unknown skill {}", s.id, s.skill));
        }
        for target in [&s.route.on_pass, &s.route.on_fail] {
            if target != STOP && order.get(target.as_str()).is_none_or(|j| *j <= i) {
                errs.push(format!("section {}: route to {target} must name a later section or \"stop\"", s.id));
            }
        }
        match PassRule::parse(&s.route.pass_if) {
            Some(PassRule::Count { n, of }) if of as usize != s.items.len() || n > of => errs.push(format!(
                "section {}: pass_if {} must count out of the section's {} items",
                s.id,
                s.route.pass_if,
                s.items.len()
            )),
            None => errs.push(format!("section {}: cannot read pass_if {}", s.id, s.route.pass_if)),
            _ => {}
        }
        for it in &s.items {
            if !items.insert(it.id.as_str()) {
                errs.push(format!("item {}: ids must be unique across the pack", it.id));
            }
            for sk in &it.skills {
                if !skills.contains(sk.as_str()) {
                    errs.push(format!("item {}: unknown skill {sk}", it.id));
                }
            }
            if it.kind == ItemType::MultipleChoice
                && it.answer.is_none_or(|a| a < 0.0 || a.fract() != 0.0 || a as usize >= it.choices.len())
            {
                errs.push(format!("item {}: answer must be the index of one of its choices", it.id));
            }
        }
    }
    if let Some(ad) = &p.adaptive {
        for it in p.items() {
            match it.irt {
                None => {
                    errs.push(format!("item {}: adaptive packs need calibrated irt parameters on every item", it.id))
                }
                Some(prm) => {
                    if !prm.b.is_finite() || prm.b.abs() > 6.0 {
                        errs.push(format!("item {}: irt.b must be between -6 and 6", it.id));
                    }
                    match (ad.model, prm.a) {
                        (super::irt::Model::Rasch, Some(a)) if (a - 1.0).abs() > 1e-9 => {
                            errs.push(format!("item {}: Rasch items have no discrimination (a)", it.id))
                        }
                        (super::irt::Model::TwoPl, Some(a)) if !(0.1..=4.0).contains(&a) => {
                            errs.push(format!("item {}: irt.a must be between 0.1 and 4", it.id))
                        }
                        _ => {}
                    }
                }
            }
            if !it.kind.auto_scored() {
                errs.push(format!("item {}: adaptive items must be multiple choice or numeric", it.id));
            }
        }
        if !(0.05..=1.0).contains(&ad.se_target) || ad.min_items == 0 || ad.max_items < ad.min_items {
            errs.push("adaptive: se_target 0.05–1, min_items ≥ 1, max_items ≥ min_items".to_string());
        }
    }
    if p.scoring.placement_rule == "ability_band" && (p.adaptive.is_none() || p.scoring.ability_bands.is_empty()) {
        errs.push("scoring: ability_band placement needs adaptive and ability_bands".to_string());
    }
    for k in p.scoring.placements.keys() {
        if !order.contains_key(k.as_str()) {
            errs.push(format!("scoring.placements: unknown section {k}"));
        }
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn fixture_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/assessment/math-sample")
    }

    pub fn fixture() -> AssessmentPack {
        load_dir(&fixture_dir()).unwrap()
    }

    fn files() -> BTreeMap<String, String> {
        let mut f = BTreeMap::new();
        collect(&fixture_dir(), &fixture_dir(), &mut f).unwrap();
        f
    }

    fn with_manifest(edit: impl FnOnce(&mut Value)) -> Result<AssessmentPack, Vec<String>> {
        let mut f = files();
        let mut m: Value = serde_yaml_ng::from_str(&f[MANIFEST]).unwrap();
        edit(&mut m);
        f.insert(MANIFEST.into(), serde_yaml_ng::to_string(&m).unwrap());
        load(&f)
    }

    #[test]
    fn the_fixture_pack_loads_with_globs_and_skills_map() {
        let p = fixture();
        assert_eq!(p.sections.len(), 3);
        assert_eq!(p.sections[0].items.len(), 5);
        assert_eq!(p.skills.len(), 3);
        assert_eq!(p.sections[0].pass_rule(), PassRule::Count { n: 4, of: 5 });
        let kinds: HashSet<_> = p.sections.iter().flat_map(|s| s.items.iter().map(|i| i.kind)).collect();
        assert_eq!(kinds.len(), 5, "every item type is exercised");
    }

    #[test]
    fn schema_errors_name_the_path() {
        let e = with_manifest(|m| m["version"] = "1.2".into()).unwrap_err();
        assert!(e.iter().any(|x| x.starts_with("/version")), "{e:?}");
        let e = with_manifest(|m| m["sections"][0]["route"]["pass_if"] = "most".into()).unwrap_err();
        assert!(e.iter().any(|x| x.starts_with("/sections/0/route/pass_if")), "{e:?}");
        let e = with_manifest(|m| m["grade_band"] = serde_json::json!(["K"])).unwrap_err();
        assert!(e.iter().any(|x| x.starts_with("/grade_band")), "{e:?}");
        let e = with_manifest(|m| m["surprise"] = true.into()).unwrap_err();
        assert!(!e.is_empty());
    }

    #[test]
    fn semantic_errors() {
        let e = with_manifest(|m| m["sections"][1]["route"]["on_fail"] = "s1".into()).unwrap_err();
        assert!(e.iter().any(|x| x.contains("must name a later section")), "{e:?}");
        let e = with_manifest(|m| m["sections"][0]["route"]["pass_if"] = ">=4/6".into()).unwrap_err();
        assert!(e.iter().any(|x| x.contains("out of the section's 5 items")), "{e:?}");
        let e = with_manifest(|m| m["sections"][0]["skill"] = "flying".into()).unwrap_err();
        assert!(e.iter().any(|x| x.contains("unknown skill flying")), "{e:?}");
        let e = with_manifest(|m| m["sections"][0]["items"] = "items/none/*.yaml".into()).unwrap_err();
        assert!(e[0].contains("no item files match"), "{e:?}");
        let e = with_manifest(|m| {
            m["scoring"]["placements"] = serde_json::json!({ "s9": "x" });
        })
        .unwrap_err();
        assert!(e.iter().any(|x| x.contains("unknown section s9")), "{e:?}");
    }

    #[test]
    fn item_rules() {
        let mut f = files();
        let k = f.keys().find(|k| k.starts_with("items/s1/")).unwrap().clone();
        f.insert(
            k.clone(),
            "id: bad\ntype: multiple_choice\nprompt: Pick\nchoices: [a, b]\nanswer: 2\nskills: [count-to-20]\n".into(),
        );
        let e = load(&f).unwrap_err();
        assert!(e.iter().any(|x| x.contains("index of one of its choices")), "{e:?}");
        f.insert(k, "id: bad\ntype: read_aloud\nprompt: Read\nskills: [count-to-20]\n".into());
        let e = load(&f).unwrap_err();
        assert!(e.iter().any(|x| x.contains("passage")), "{e:?}");
    }

    #[test]
    fn pass_rules() {
        assert_eq!(PassRule::parse(">=80%"), Some(PassRule::Percent(80)));
        assert_eq!(PassRule::parse(">= 4 / 5"), Some(PassRule::Count { n: 4, of: 5 }));
        assert_eq!(PassRule::parse("4/5"), None);
        assert!(PassRule::Count { n: 4, of: 5 }.passes(4, 0.0, 0.0));
        assert!(!PassRule::Percent(80).passes(0, 3.0, 4.0));
        assert!(PassRule::Percent(75).passes(0, 3.0, 4.0));
    }
}
