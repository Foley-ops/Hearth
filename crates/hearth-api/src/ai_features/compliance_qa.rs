//! S341 · Compliance Q&A (`compliance_qa`, D1, guardian): "Ask (AI)" on the Compliance page. A
//! question about the household's state rules is answered **only from its verified pack**: the
//! pack's summary, its requirements and its program windows (dates only from the signed program
//! feed), each given to the model by ref (`j1`, `q1`, `pw1`). No task, evidence, student or id is
//! sent. A household whose pack isn't verified gets no answer and nothing is sent: draft packs are
//! never used.
//!
//! The answer must cite the pack parts it used. A ref Hearth never handed out refuses the answer
//! (nothing is stored). When the model says the pack doesn't answer the question, cites nothing,
//! or states a legal duty the pack text doesn't ([`compliance_guard::extra_requirements`], the
//! S338 guard), the model's words are dropped and the draft says, in code's words, that it isn't in
//! the pack and where the official sources are. The draft's sources are the cited parts' own pack
//! links, built by code: a URL never comes from the model. It is one pending `documents` draft;
//! accepting it writes nothing.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::Utc;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::compliance::evaluate;
use hearth_core::programs::window;
use hearth_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::{cut, host};
use super::compliance_guard::extra_requirements;
use super::{AiFeature, Context, Refs, kind_name};
use crate::Ctx;
use crate::commands::proposals::Proposal;
use crate::registry::parse;

pub struct ComplianceQa;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("compliance_qa").expect("compliance_qa is in FEATURES"));

/// The question's length limits (the form's too).
const MIN_QUESTION: usize = 3;
const MAX_QUESTION: usize = 500;
/// The most requirements and program windows the prompt carries (input schema `maxItems`).
const MAX_REQUIREMENTS: usize = 40;
const MAX_WINDOWS: usize = 10;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    question: String,
}

/// A published source as the draft lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Source {
    title: String,
    url: String,
}

/// What the mapper needs besides the answer (never sent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Keep {
    question: String,
    state: String,
    pack_version: String,
    last_verified: Option<String>,
    /// Every pack text the model was given, for the requirement guard.
    allowed: String,
    /// The pack's own sources (the "not in the pack" answer points to them).
    pack_sources: Vec<Source>,
    /// Each ref's sources: the pack's, a requirement's, a program window's.
    sources: BTreeMap<String, Vec<Source>>,
    /// Each program window ref's feed last-checked time (`pw<n>` → RFC 3339): window dates are
    /// labelled with the feed's check, not the pack's verification (IDEA principle 6).
    #[serde(default)]
    checked: BTreeMap<String, String>,
}

fn no_pack() -> CoreError {
    CoreError::invalid(
        "question",
        "Hearth doesn't have a verified pack for your state yet, so it can't answer compliance questions.",
    )
}

fn sources_of(urls: &[String]) -> Vec<Source> {
    urls.iter().map(|u| Source { title: host(u), url: u.clone() }).collect()
}

/// A citation's record kind in words (the inbox's `drafts.kind.*`).
fn citation_type(kind: &str) -> &'static str {
    match kind {
        "pw" => "program window",
        k => kind_name(k),
    }
}

impl ComplianceQa {
    async fn build(&self, ctx: &Ctx, req: Req) -> CoreResult<Context> {
        let question = req.question.trim().to_string();
        let n = question.chars().count();
        if n < MIN_QUESTION {
            return Err(CoreError::invalid("question", "Ask a question about your state's rules"));
        }
        if n > MAX_QUESTION {
            return Err(CoreError::invalid("question", "Keep the question to 500 characters"));
        }
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // The household's pack, as the Compliance page shows it (due tasks are created, ADR-104).
        // Only a verified pack answers; a draft pack is never sent.
        let status = match evaluate::evaluate(pool, &actor.household_id).await {
            Err(CoreError::NotFound(_)) => return Err(no_pack()),
            other => other?,
        };
        let j = &status.jurisdiction;
        if !j.verified {
            return Err(no_pack());
        }

        let mut refs = Refs::default();
        let mut sources = BTreeMap::new();
        let mut allowed = vec![j.name.clone(), j.summary.clone().unwrap_or_default()];
        let jref = refs.add("j", &j.id);
        refs.set_title(&jref, &format!("{} pack", j.name));
        sources.insert(jref.clone(), sources_of(&j.sources));
        let pack = json!({
            "ref": jref,
            "name": cut(&j.name, 60),
            "summary": cut(j.summary.as_deref().unwrap_or_default(), 1000),
            "lastVerified": j.last_verified.clone().unwrap_or_default(),
        });

        let mut requirements = vec![];
        for r in status.requirements.iter().take(MAX_REQUIREMENTS) {
            let q = refs.add("q", &r.key);
            refs.set_title(&q, &r.title);
            sources.insert(q.clone(), sources_of(&r.sources));
            allowed.extend([r.title.clone(), r.body.clone(), r.level.clone()]);
            requirements.push(json!({
                "ref": q,
                "title": cut(&r.title, 300),
                "body": cut(&r.body, 1000),
                "level": cut(&r.level, 20),
                "kind": cut(&r.kind, 20),
                "subjects": r.subjects.iter().take(20).map(|s| cut(s, 40)).collect::<Vec<_>>(),
                "hasLetter": r.template.is_some(),
            }));
        }

        // Program dates only from the signed feed, as the feed gave them.
        let mut windows = vec![];
        let mut checked = BTreeMap::new();
        for w in window::list(pool, &j.id, Utc::now()).await?.into_iter().take(MAX_WINDOWS) {
            let pw = refs.add("pw", &w.id);
            refs.set_title(&pw, &format!("{} · {}", w.program, w.cycle));
            sources.insert(
                pw.clone(),
                w.sources.iter().map(|s| Source { title: s.name.clone(), url: s.url.clone() }).collect(),
            );
            checked.insert(pw.clone(), w.last_checked_at.clone());
            allowed.extend([w.program.clone(), w.cycle.clone(), w.headline.clone(), w.sub.clone()]);
            windows.push(json!({
                "ref": pw,
                "program": cut(&w.program, 120),
                "cycle": cut(&w.cycle, 80),
                "headline": cut(&w.headline, 300),
                "sub": cut(&w.sub, 1000),
                "status": cut(&w.status, 20),
                "opensAt": w.opens_at.clone().unwrap_or_default(),
                "closesAt": w.closes_at.clone().unwrap_or_default(),
                "timezone": cut(&w.timezone, 60),
                "official": w.official,
            }));
        }

        let prompt = json!({
            "state": cut(&j.name, 60),
            "pack": pack,
            "requirements": requirements,
            "windows": windows,
            "question": question,
        });
        let keep = Keep {
            question,
            state: j.name.clone(),
            pack_version: j.pack_version.clone(),
            last_verified: j.last_verified.clone(),
            allowed: allowed.join("\n"),
            pack_sources: sources_of(&j.sources),
            sources,
            checked,
        };
        let keep = serde_json::to_value(keep).map_err(CoreError::internal)?;
        Ok(Context::new(prompt, DataClass::D1, vec![], refs).with_keep(keep))
    }
}

/// Code's answer when the pack doesn't answer: the model's words are dropped.
fn not_in_pack(k: &Keep) -> String {
    let urls: Vec<&str> = k.pack_sources.iter().map(|s| s.url.as_str()).collect();
    let check = if urls.is_empty() {
        "Check your state's official sources.".to_string()
    } else {
        format!("Check the official sources: {}.", urls.join(", "))
    };
    format!(
        "That isn't in the {} pack. Hearth answers compliance questions only from the pack and its sources. {check}",
        k.state
    )
}

#[async_trait]
impl AiFeature for ComplianceQa {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    /// What the asker typed (or said), checked against the sensitive-terms list (ADR-179).
    fn typed_fields(&self) -> &'static [&'static str] {
        &["question"]
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req).await
    }

    /// One `documents` draft: the answer with the pack parts it cites and their sources, or code's
    /// "not in the pack" text. A ref Hearth never handed out refuses the answer.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k: Keep = serde_json::from_value(c.keep.clone()).map_err(CoreError::internal)?;
        let in_pack = out["inPack"].as_bool().unwrap_or(false);
        let answer = out["answer"].as_str().unwrap_or("").trim();
        let mut cited: Vec<(String, &'static str, String)> = vec![];
        for (i, r) in out["citations"].as_array().into_iter().flatten().enumerate() {
            let r = r.as_str().unwrap_or("").trim().to_string();
            let (kind, id) = c.refs.get(&r).ok_or_else(|| {
                CoreError::invalid(format!("citations[{i}]"), "That isn't one of the pack parts Hearth gave the AI")
            })?;
            if !cited.iter().any(|(x, _, _)| *x == r) {
                cited.push((r, kind, id.to_string()));
            }
        }
        // Hearth never invents a legal requirement: a duty the pack text doesn't state drops the
        // whole answer.
        let invented = !extra_requirements(answer, &k.allowed).is_empty();
        let answered = in_pack && !cited.is_empty() && !answer.is_empty() && !invented;

        // The latest feed check among the cited program windows: their dates are the feed's.
        let feed_checked =
            if answered { cited.iter().filter_map(|(r, _, _)| k.checked.get(r)).max().cloned() } else { None };
        let (body, citations, sources) = if answered {
            let verified = k.last_verified.as_deref().map(|d| format!(" (last verified {d})")).unwrap_or_default();
            let feed = feed_checked
                .as_deref()
                .map(|t| {
                    format!("; program dates from the signed program feed, last checked {}", t.get(..10).unwrap_or(t))
                })
                .unwrap_or_default();
            let body = format!("{answer}\n\nFrom the {} pack{verified}{feed}. Not legal advice.", k.state);
            let mut citations = vec![];
            let mut sources: Vec<Source> = vec![];
            for (r, kind, id) in &cited {
                let mut item = json!({ "type": citation_type(kind), "key": id });
                if let Some(t) = c.refs.title(r) {
                    item["title"] = json!(t);
                }
                if let Some(t) = k.checked.get(r) {
                    item["checkedAt"] = json!(t);
                }
                citations.push(item);
                for s in k.sources.get(r).into_iter().flatten() {
                    if !sources.iter().any(|x| x.url == s.url) {
                        sources.push(s.clone());
                    }
                }
            }
            (body, citations, sources)
        } else {
            (not_in_pack(&k), vec![], k.pack_sources.clone())
        };
        let title = format!("Compliance: {}", cut(&k.question, 80));
        let mut p = Proposal::document(
            "compliance_qa",
            &title,
            &body,
            json!({ "question": k.question, "inPack": answered, "citations": citations, "sources": sources }),
        );
        p.meta = json!({
            "summary": title,
            "state": k.state,
            "packVersion": k.pack_version,
            "lastVerified": k.last_verified,
        });
        if let Some(t) = &feed_checked {
            p.meta["feedCheckedAt"] = json!(t);
        }
        if !answered {
            // Code's text only: the dropped answer's numbers and names aren't in the draft.
            p.meta["answerDropped"] = json!(true);
        }
        if invented && in_pack && !cited.is_empty() {
            // The guard, not the model, said it isn't in the pack.
            p.meta["refused"] = json!("extra_requirements");
        }
        Ok(vec![p])
    }

    fn numbers_from_evidence(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use hearth_core::ai::mock::MockReply;
    use hearth_core::programs::{client, verify};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::ai_features::testing::{AiKit, warnings};

    const KEY: &str = "compliance_qa@1";

    fn ask(q: &str) -> Value {
        json!({ "question": q })
    }

    fn reply(in_pack: bool, answer: &str, citations: &[&str]) -> MockReply {
        MockReply::Json(json!({ "inPack": in_pack, "answer": answer, "citations": citations }))
    }

    fn body(d: &Value) -> &str {
        d["payload"]["data"]["body"].as_str().unwrap()
    }

    /// The signed TEFA feed fixture (`fixtures/feeds/us-tx.announced.json`, official dates) synced
    /// from a tiny local server with the fixture key, as the poller would: never the network.
    async fn load_feed(a: &AiKit) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/feeds");
        let read = |n: &str| std::fs::read(dir.join(n)).unwrap();
        let files: HashMap<String, Vec<u8>> = HashMap::from([
            ("/us-tx.json".to_string(), read("us-tx.announced.json")),
            ("/us-tx.json.sig".to_string(), read("us-tx.announced.json.sig")),
        ]);
        let files = Arc::new(Mutex::new(files));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let files = files.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let (status, body) = match files.lock().unwrap().get(&path).cloned() {
                        Some(b) => ("200 OK", b),
                        None => ("404 Not Found", b"missing".to_vec()),
                    };
                    let head =
                        format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                });
            }
        });
        let key = verify::parse_key(&String::from_utf8(read("test.pub")).unwrap()).unwrap();
        let feed = client::FeedClient::with_key(&format!("http://{addr}"), key).unwrap();
        let st = client::sync(&a.k.app.pool, Some(&feed), "US-TX").await.unwrap();
        assert_eq!(st.last_error, None, "the fixture feed verifies");
    }

    /// The Check: the answer comes from the pack, cites it, and lands in the drafts inbox as a
    /// `documents` draft whose sources are the pack's own links (code's, not the model's). Nothing
    /// changes before or after accept; the model saw the pack and the question, never the household.
    #[tokio::test]
    async fn compliance_qa_lands_in_the_drafts_inbox() {
        let a = AiKit::new("compliance_qa").await;
        let before = a.live_counts().await;
        let q = "Do we have to do state testing?";
        let out = a.run(&a.k.guardian, "compliance_qa", ask(q)).await.unwrap();
        let drafts = a.pending("compliance_qa").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some(KEY)));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "compliance_qa");
        assert_eq!(data["title"], format!("Compliance: {q}"));
        assert_eq!(data["question"], q);
        assert_eq!(data["inPack"], true);
        assert!(body(d).starts_with("No. The Texas pack says Texas treats a homeschool as a private school"));
        assert!(body(d).ends_with("From the Texas pack (last verified 2026-11-12). Not legal advice."), "{}", body(d));
        assert_eq!(data["citations"], json!([{ "type": "jurisdiction pack", "key": "US-TX", "title": "Texas pack" }]));
        assert!(d["payload"]["meta"].get("feedCheckedAt").is_none(), "no window cited: {}", d["payload"]["meta"]);
        let urls: Vec<&str> = data["sources"].as_array().unwrap().iter().map(|s| s["url"].as_str().unwrap()).collect();
        assert!(urls.iter().any(|u| u.starts_with("https://tea.texas.gov/")), "{urls:?}");
        assert_eq!(data["sources"][0]["title"], "tea.texas.gov");
        assert!(d["payload"]["meta"].get("warnings").is_none(), "{}", d["payload"]["meta"]);
        assert_eq!(d["payload"]["meta"]["packVersion"], "2026.11.0");
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        let sent = a.sent();
        for want in ["private school", q, r#"\"ref\": \"j1\""#, "Curriculum in visual form"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        for never in ["Eli", "June", "Demo Homeschool", "Nick", a.k.eli.as_str(), a.k.june.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!((r["draft"]["status"].as_str(), &r["result"]), (Some("accepted"), &Value::Null));
        assert_eq!(a.live_counts().await, before, "accepting an answer writes nothing");
    }

    /// When the pack doesn't answer (the model says so, or cites nothing), the model's words are
    /// dropped: code says it isn't in the pack and points to the official sources.
    #[tokio::test]
    async fn compliance_qa_says_not_in_the_pack() {
        let mut a = AiKit::new("compliance_qa").await;
        for (n, r) in [
            reply(false, "You must register by May 1.", &[]),
            reply(true, "You must register by May 1.", &[]),
            // A date nothing sent holds: dropped with the answer, so no "Check numbers".
            reply(false, "You must register by May 19, 2029.", &[]),
        ]
        .into_iter()
        .enumerate()
        {
            a.mock_with(|m| m.on(KEY, [r]));
            // A new question each time, so the first answer isn't served from the cache.
            a.run(&a.k.guardian, "compliance_qa", ask(&format!("Is there a sign-up deadline? ({n})"))).await.unwrap();
        }
        let drafts = a.pending("compliance_qa").await;
        assert_eq!(drafts.len(), 3);
        for d in &drafts {
            let b = body(d);
            assert!(b.starts_with("That isn't in the Texas pack."), "{b}");
            assert!(b.contains("https://tea.texas.gov/"), "{b}");
            assert!(!b.contains("register") && !b.contains("May 1"), "{b}");
            assert_eq!(d["payload"]["data"]["inPack"], false);
            assert_eq!(d["payload"]["data"]["citations"], json!([]));
            assert!(d["payload"]["data"]["sources"].as_array().unwrap().iter().any(|s| s["url"] == "https://thsc.org"));
            // The dropped "May 1" isn't in code's text, so no "Check numbers" on it; the model,
            // not the guard, said it isn't in the pack.
            let meta = &d["payload"]["meta"];
            assert_eq!(meta["answerDropped"], true, "{meta}");
            assert!(meta.get("warnings").is_none() && meta.get("unsourced").is_none(), "{meta}");
            assert!(meta.get("refused").is_none(), "{meta}");
        }
    }

    /// An answer that states a legal duty the pack doesn't (C-24) is dropped the same way, even
    /// when it says it is from the pack and cites it.
    #[tokio::test]
    async fn compliance_qa_refuses_requirements_not_in_the_pack() {
        let mut a = AiKit::new("compliance_qa").await;
        a.mock_with(|m| m.on(KEY, [reply(true, "You must register with the district by May 1.", &["j1"])]));
        a.run(&a.k.guardian, "compliance_qa", ask("Do I register with the district?")).await.unwrap();
        let d = &a.pending("compliance_qa").await[0];
        let b = body(d);
        assert!(b.starts_with("That isn't in the Texas pack."), "{b}");
        assert!(!b.contains("register") && !b.contains("May 1"), "{b}");
        assert_eq!(d["payload"]["data"]["inPack"], false);
        assert_eq!(d["payload"]["meta"]["refused"], "extra_requirements");
        assert!(d["payload"]["meta"].get("warnings").is_none(), "{}", d["payload"]["meta"]);
        // A duty word the pack does state is fine: the withdrawal letter is "required" (requirements
        // go by level, then key, so q2 is the withdrawal letter).
        a.mock_with(|m| {
            m.on(
                KEY,
                [reply(
                    true,
                    "Yes. A written withdrawal letter is required if your child left a public school.",
                    &["q2"],
                )],
            )
        });
        a.run(&a.k.guardian, "compliance_qa", ask("Do I need a withdrawal letter?")).await.unwrap();
        let d = a.pending("compliance_qa").await.into_iter().find(|d| d["payload"]["data"]["inPack"] == true).unwrap();
        assert!(body(&d).starts_with("Yes. A written withdrawal letter is required"));
        assert!(d["payload"]["meta"].get("answerDropped").is_none());
        let cite = &d["payload"]["data"]["citations"][0];
        assert_eq!(
            (cite["type"].as_str(), cite["key"].as_str()),
            (Some("compliance requirement"), Some("tx-withdrawal-letter"))
        );
    }

    /// S345: the Texas pack says "no registration, no testing" and its levels say "required", so
    /// every word of "Registration ... testing are required" is in the pack text, but the pack only
    /// denies registration and testing. The answer is refused; the pack's own denial still passes.
    #[tokio::test]
    async fn compliance_qa_refuses_a_duty_the_pack_denies() {
        let mut a = AiKit::new("compliance_qa").await;
        let asserted = "Registration with your district and annual testing are required.";
        a.mock_with(|m| m.on(KEY, [reply(true, asserted, &["j1"])]));
        a.run(&a.k.guardian, "compliance_qa", ask("Do I have to register or test?")).await.unwrap();
        let d = &a.pending("compliance_qa").await[0];
        let b = body(d);
        assert!(b.starts_with("That isn't in the Texas pack."), "{b}");
        assert!(!b.contains("Registration") && !b.contains("testing"), "{b}");
        assert_eq!(d["payload"]["data"]["inPack"], false);
        assert_eq!(d["payload"]["meta"]["refused"], "extra_requirements");
        // The other direction: denying what the pack denies is the pack's answer.
        let denied = "No. Texas has no registration and no testing for homeschools.";
        a.mock_with(|m| m.on(KEY, [reply(true, denied, &["j1"])]));
        a.run(&a.k.guardian, "compliance_qa", ask("Is there testing or registration?")).await.unwrap();
        let d = a.pending("compliance_qa").await.into_iter().find(|d| d["payload"]["data"]["inPack"] == true).unwrap();
        assert!(body(&d).starts_with(denied), "{}", body(&d));
        assert!(d["payload"]["meta"].get("refused").is_none(), "{}", d["payload"]["meta"]);
    }

    /// A ref Hearth never handed out refuses the answer: nothing is stored or cached.
    #[tokio::test]
    async fn compliance_qa_unknown_citation_stores_nothing() {
        let mut a = AiKit::new("compliance_qa").await;
        a.mock_with(|m| m.on(KEY, [reply(true, "Yes.", &["q9"])]));
        let e = a.run(&a.k.guardian, "compliance_qa", ask("Is attendance required?")).await.unwrap_err();
        assert!(e.to_string().contains("citations[0]"), "{e}");
        assert_eq!(a.count("ai_draft").await, 0);
        assert_eq!(a.count("ai_cache").await, 0, "a refused answer is not kept");
    }

    /// No verified pack, no answer: a draft pack is never sent, and nothing reaches a model. A
    /// question that is too short is refused first, too.
    #[tokio::test]
    async fn compliance_qa_needs_a_verified_pack() {
        let a = AiKit::new("compliance_qa").await;
        let e = a.run(&a.k.guardian, "compliance_qa", ask("hi")).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "question"), "{e:?}");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/compliance/_drafts");
        hearth_core::compliance::packs::load_dir(&a.k.app.pool, &dir).await.unwrap();
        sqlx::query("UPDATE household SET jurisdiction_id='US-CA'").execute(&a.k.app.pool).await.unwrap();
        let e = a.run(&a.k.guardian, "compliance_qa", ask("Do we need to file anything?")).await.unwrap_err();
        assert!(e.to_string().contains("doesn't have a verified pack"), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Program dates reach the model only from the signed feed; an answer may cite the window and
    /// its sources, and a date the pack and feed never gave is marked "Check numbers".
    #[tokio::test]
    async fn compliance_qa_window_dates_come_from_the_feed() {
        let mut a = AiKit::new("compliance_qa").await;
        load_feed(&a).await;
        let w = window::list(&a.k.app.pool, "US-TX", Utc::now()).await.unwrap().remove(0);
        let opens = w.opens_at.clone().expect("the announced feed has official dates");

        a.mock_with(|m| m.on(KEY, [reply(true, &format!("The application window: {}", w.headline), &["pw1"])]));
        a.run(&a.k.guardian, "compliance_qa", ask("When does the TEFA application open?")).await.unwrap();
        let sent = a.sent();
        assert!(sent.contains(&opens) && sent.contains(&w.headline), "the feed's dates were sent: {sent}");
        assert!(sent.contains(r#"\"ref\": \"pw1\""#));
        let d = &a.pending("compliance_qa").await[0];
        assert!(d["payload"]["meta"].get("warnings").is_none(), "the feed's own dates: {}", d["payload"]["meta"]);
        let data = &d["payload"]["data"];
        assert_eq!(data["citations"][0]["type"], "program window");
        assert_eq!(data["citations"][0]["key"], "us-tx/tefa/2027-28");
        assert!(data["sources"].as_array().unwrap().iter().any(|s| s["url"] == "https://educationfreedom.texas.gov"));
        // S345 (q1_10): the window's dates carry the feed's last-checked time, not the pack's date.
        assert_eq!(data["citations"][0]["checkedAt"], json!(w.last_checked_at));
        assert_eq!(d["payload"]["meta"]["feedCheckedAt"], json!(w.last_checked_at));
        let want = format!(
            "From the Texas pack (last verified 2026-11-12); program dates from the signed program feed, last checked {}. Not legal advice.",
            &w.last_checked_at[..10]
        );
        assert!(body(d).ends_with(&want), "{}", body(d));

        a.mock_with(|m| m.on(KEY, [reply(true, "It opens on September 27, 2031.", &["pw1"])]));
        a.run(&a.k.guardian, "compliance_qa", ask("When does it open next time?")).await.unwrap();
        let d = a
            .pending("compliance_qa")
            .await
            .into_iter()
            .find(|d| d["payload"]["data"]["question"] == "When does it open next time?")
            .unwrap();
        assert_eq!(d["payload"]["meta"]["warnings"], json!(["number_not_in_evidence"]));
        assert!(d["payload"]["meta"]["unsourced"].as_array().unwrap().contains(&json!("2031")));
    }

    /// The request carries no ids, so household B can only ask about its own pack: B's answer goes
    /// to B's inbox, never A's (FC4).
    #[tokio::test]
    async fn compliance_qa_stays_in_the_household() {
        let mut a = AiKit::new("compliance_qa").await;
        let b = a.other_household("compliance_qa").await;
        a.run(&b, "compliance_qa", ask("Do we have to do state testing?")).await.unwrap();
        assert!(a.pending("compliance_qa").await.is_empty(), "nothing in A's inbox");
        let theirs = a.k.as_actor(&b, "draft.list", json!({ "status": "pending" })).await.unwrap();
        assert_eq!(theirs.as_array().unwrap().len(), 1);
        assert!(!a.sent().contains("Eli") && !a.sent().contains(&a.k.eli));
    }

    #[test]
    fn not_in_pack_points_to_the_official_sources() {
        let k = Keep {
            question: "q".into(),
            state: "Texas".into(),
            pack_version: "1".into(),
            last_verified: None,
            allowed: String::new(),
            pack_sources: vec![],
            sources: BTreeMap::new(),
            checked: BTreeMap::new(),
        };
        assert!(not_in_pack(&k).ends_with("Check your state's official sources."));
        assert_eq!(citation_type("q"), "compliance requirement");
        assert_eq!(citation_type("j"), "jurisdiction pack");
        assert_eq!(citation_type("pw"), "program window");
    }

    /// ADR-179: a question that mentions an IEP and dyslexia is answered as before, and the draft
    /// records D3, also when the answer was dropped ("That isn't in the pack"): the warning is
    /// about the question, not the answer.
    #[tokio::test]
    async fn compliance_qa_records_a_sensitive_question_without_blocking() {
        let mut a = AiKit::new("compliance_qa").await;
        let q = "Do we have to do state testing? My son has dyslexia and an IEP.";
        a.run(&a.k.guardian, "compliance_qa", ask(q)).await.unwrap();
        assert!(a.sent().contains("dyslexia and an IEP"), "sent as typed");
        let d = &a.pending("compliance_qa").await[0];
        assert_eq!(d["payload"]["data"]["inPack"], true);
        assert_eq!(warnings(d), ["sensitive_d3"]);

        a.mock_with(|m| m.on(KEY, [reply(false, "You must register by May 1.", &[])]));
        a.run(&a.k.guardian, "compliance_qa", ask("Is there a sign-up deadline? He takes Ritalin.")).await.unwrap();
        let drafts = a.pending("compliance_qa").await;
        let dropped = drafts.iter().find(|d| d["payload"]["data"]["inPack"] == false).unwrap();
        assert_eq!(dropped["payload"]["meta"]["answerDropped"], true);
        assert_eq!(warnings(dropped), ["sensitive_d3"]);
    }
}
