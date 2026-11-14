//! a11y.* commands (AI_INTEGRATION §5.8, ADR-155): accessibility preferences, translation of
//! guardian pages and voice typing. Registered with `r.add`, never `add_mcp`: connected AI apps
//! never reach them.
//!
//! | Command | Who |
//! |---|---|
//! | `a11y.get`, `a11y.set` | every member, for themselves (a student: display and Hear it only) |
//! | `a11y.setStudent` | guardians, for a student of the household |
//! | `a11y.translate`, `a11y.voiceType` | adults (students are Forbidden by role) |

use hearth_core::CoreResult;
use hearth_core::a11y::{self, PrefsPatch};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::a11y::{translate, voice};
use crate::registry::{Ctx, MinRole, Registry, ok, parse};

/// `{}` → `{prefs, voice, languages?, translate?: {available}, voiceTyping?: {featureOn,
/// speechReady, available, on}}`.
async fn get(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    crate::a11y::get(&ctx).await
}

/// `{display?, showReadAloud?, voiceTyping?, translateTo?}` → `{prefs}`.
async fn set(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let patch: PrefsPatch = parse(v)?;
    ok(json!({ "prefs": a11y::set_own(ctx.pool(), &actor, &patch).await? }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudentReq {
    student_id: String,
    #[serde(flatten)]
    patch: Value,
}

/// `{studentId, display?, showReadAloud?}` → `{prefs}`; `{studentId}` alone reads them.
async fn set_student(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    let patch: PrefsPatch = parse(r.patch)?;
    ok(json!({ "prefs": a11y::set_student(ctx.pool(), &actor, &r.student_id, &patch).await? }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StudentGetReq {
    student_id: String,
}

/// `{studentId}` → `{prefs}`: a student's preferences, for the Students settings.
async fn get_student(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentGetReq = parse(v)?;
    ok(json!({ "prefs": a11y::get_student(ctx.pool(), &actor, &r.student_id).await? }))
}

/// `{language, segments: [string]}` → `{segments: [{i, text, kept}]}`.
async fn translate_page(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: translate::TranslateReq = parse(v)?;
    ok(translate::translate(&ctx, &r).await?)
}

/// `{audioBase64, field}` → `{text}`.
async fn voice_type(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: voice::VoiceReq = parse(v)?;
    ok(voice::voice_type(&ctx, &r).await?)
}

pub fn register(r: &mut Registry) {
    r.add("a11y.get", MinRole::Member, get);
    r.add("a11y.set", MinRole::Member, set);
    r.add("a11y.getStudent", MinRole::Guardian, get_student);
    r.add("a11y.setStudent", MinRole::Guardian, set_student);
    r.add("a11y.translate", MinRole::Adult, translate_page);
    r.add("a11y.voiceType", MinRole::Adult, voice_type);
}

#[cfg(test)]
mod tests {
    use hearth_core::CoreError;
    use serde_json::json;

    use crate::testkit::Kit;

    #[tokio::test]
    async fn preferences_round_trip_per_person() {
        let k = Kit::new().await;
        let g = k.guardian("a11y.get", json!({})).await.unwrap();
        assert_eq!(
            g["prefs"],
            json!({ "display": "standard", "showReadAloud": false, "voiceTyping": false, "translateTo": null })
        );
        assert_eq!(g["voice"], "device");
        assert_eq!(g["languages"][0], json!({ "code": "es", "name": "Español", "rtl": false }));
        assert_eq!(g["translate"]["available"], false);
        let p = k.guardian("a11y.set", json!({ "display": "easier", "translateTo": "ar" })).await.unwrap();
        assert_eq!((p["prefs"]["display"].as_str(), p["prefs"]["translateTo"].as_str()), (Some("easier"), Some("ar")));
        // The co-teacher's are their own.
        let c = k.as_actor(&k.coteacher, "a11y.get", json!({})).await.unwrap();
        assert_eq!(c["prefs"]["display"], "standard");
        // A student sees only her prefs and who reads aloud: no languages, no translation.
        let e = k.as_student(&k.eli, "a11y.get", json!({})).await.unwrap();
        assert!(e.get("languages").is_none() && e.get("translate").is_none() && e.get("voiceTyping").is_none(), "{e}");
        k.guardian("student.update", json!({ "id": k.june, "simplifiedMode": true })).await.unwrap();
        let june = k.as_student(&k.june, "a11y.get", json!({})).await.unwrap();
        assert_eq!(june["prefs"]["showReadAloud"], true, "younger-student mode reads aloud by default");
        assert!(matches!(
            k.as_student(&k.eli, "a11y.set", json!({ "translateTo": "es" })).await,
            Err(CoreError::Invalid { .. })
        ));
        assert!(k.as_student(&k.eli, "a11y.set", json!({ "display": "easier" })).await.is_ok());
    }

    #[tokio::test]
    async fn guardians_set_a_students_display() {
        let k = Kit::new().await;
        let p = k.guardian("a11y.setStudent", json!({ "studentId": k.eli, "display": "easier" })).await.unwrap();
        assert_eq!(p["prefs"]["display"], "easier");
        let p = k.guardian("a11y.getStudent", json!({ "studentId": k.eli })).await.unwrap();
        assert_eq!(p["prefs"]["display"], "easier");
        assert_eq!(k.as_student(&k.eli, "a11y.get", json!({})).await.unwrap()["prefs"]["display"], "easier");
        assert!(k.guardian("a11y.setStudent", json!({ "studentId": k.eli, "font": "x" })).await.is_err());
        assert!(matches!(
            k.as_actor(&k.coteacher, "a11y.setStudent", json!({ "studentId": k.eli, "display": "easier" })).await,
            Err(CoreError::Forbidden(_))
        ));
        assert!(matches!(
            k.guardian("a11y.setStudent", json!({ "studentId": "missing", "display": "easier" })).await,
            Err(CoreError::NotFound(_))
        ));
    }
}
