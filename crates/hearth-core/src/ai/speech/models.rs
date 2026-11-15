//! Speech models (ADR-146). Models are files in `<data_dir>/speech/models`. A guardian gets one by
//! downloading it from a fixed catalog (never a typed URL) or by importing a file on this computer.
//! A download is checked for the ggml magic, its exact size and its pinned SHA-256 (ADR-174), an
//! import for the ggml magic; both actions are audited. A hosted server refuses them all: its models are the operator's.
//!
//! Kokoro folders (S347) are imported from a path on this computer into `<models>/kokoro/<name>`;
//! there is no in-app download (the official package is `.tar.bz2`, and Hearth has no bz2 decoder).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde::Serialize;
use serde_json::json;

use super::SpeechEngines;
use super::tts::KokoroCli;
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit};

/// What a model is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Stt,
}

/// A model Hearth offers to download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogModel {
    pub id: &'static str,
    pub kind: Kind,
    pub label: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    /// The file's size: exact when `sha256` is pinned, otherwise within 5%.
    pub approx_bytes: u64,
    /// The file's SHA-256, pinned from the official repository (ADR-174). A pinned download must
    /// have exactly `approx_bytes` bytes and this SHA-256, or it is deleted.
    pub sha256: Option<&'static str>,
    pub license: &'static str,
}

const fn whisper(
    id: &'static str,
    label: &'static str,
    file: &'static str,
    url: &'static str,
    bytes: u64,
    sha256: &'static str,
) -> CatalogModel {
    CatalogModel { id, kind: Kind::Stt, label, file, url, approx_bytes: bytes, sha256: Some(sha256), license: "MIT" }
}

/// The commit of <https://huggingface.co/ggerganov/whisper.cpp> the catalog's files and
/// fingerprints come from (ADR-174). The URLs name it instead of `main`, so a file can never
/// change under its pinned SHA-256.
pub const WHISPER_REVISION: &str = "5359861c739e955e79d9a303bcbc70fb988958b1";

/// A file of whisper.cpp's Hugging Face repository at [`WHISPER_REVISION`] (a test checks they agree).
macro_rules! whisper_url {
    ($file:literal) => {
        concat!("https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/", $file)
    };
}

/// whisper.cpp's ggml models (MIT: whisper.cpp and the OpenAI weights), from its Hugging Face repo.
/// Each size and SHA-256 is the repository's published LFS size and oid at [`WHISPER_REVISION`],
/// checked against a downloaded copy (ADR-174).
pub static CATALOG: &[CatalogModel] = &[
    whisper(
        "whisper-tiny.en",
        "English · tiny (fast, less accurate)",
        "ggml-tiny.en.bin",
        whisper_url!("ggml-tiny.en.bin"),
        77_704_715,
        "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f",
    ),
    whisper(
        "whisper-base.en",
        "English · base (recommended)",
        "ggml-base.en.bin",
        whisper_url!("ggml-base.en.bin"),
        147_964_211,
        "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002",
    ),
    whisper(
        "whisper-small.en",
        "English · small (slower, better)",
        "ggml-small.en.bin",
        whisper_url!("ggml-small.en.bin"),
        487_614_201,
        "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d",
    ),
    whisper(
        "whisper-base",
        "Many languages · base",
        "ggml-base.bin",
        whisper_url!("ggml-base.bin"),
        147_951_465,
        "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
    ),
];

/// `fixtures/speech/fake-ggml.bin`'s SHA-256.
#[cfg(test)]
pub const FAKE_GGML_SHA256: &str = "253271a9de36d516ec04e3b407be34414ee2b0d9ff04877a612757951312c9d5";

/// Catalog entries for the core tests, like `features::TEST_FEATURES`.
#[cfg(test)]
pub static TEST_CATALOG: &[CatalogModel] = &[
    CatalogModel {
        id: "test-pinned",
        kind: Kind::Stt,
        label: "Test · pinned",
        file: "ggml-test.bin",
        url: "https://models.example.test/ggml-test.bin",
        approx_bytes: 64,
        sha256: Some(FAKE_GGML_SHA256),
        license: "MIT",
    },
    CatalogModel {
        id: "test-pinned-size",
        kind: Kind::Stt,
        label: "Test · pinned, another size",
        file: "ggml-size.bin",
        url: "https://models.example.test/ggml-size.bin",
        // Within 5% of the fixture's 64 bytes, but a pinned file must have exactly its size.
        approx_bytes: 65,
        sha256: Some(FAKE_GGML_SHA256),
        license: "MIT",
    },
    CatalogModel {
        id: "test-pinned-small",
        kind: Kind::Stt,
        label: "Test · pinned, one byte less",
        file: "ggml-small-pin.bin",
        url: "https://models.example.test/ggml-small-pin.bin",
        // The fixture is 64 bytes: its last byte runs past this pin and stops the download.
        approx_bytes: 63,
        sha256: Some(FAKE_GGML_SHA256),
        license: "MIT",
    },
    CatalogModel {
        id: "test-unpinned",
        kind: Kind::Stt,
        label: "Test · unpinned",
        file: "ggml-unpinned.bin",
        url: "https://models.example.test/ggml-unpinned.bin",
        approx_bytes: 64,
        sha256: None,
        license: "MIT",
    },
    CatalogModel {
        id: "test-wrong-hash",
        kind: Kind::Stt,
        label: "Test · wrong fingerprint",
        file: "ggml-wrong.bin",
        url: "https://models.example.test/ggml-wrong.bin",
        approx_bytes: 64,
        sha256: Some("0000000000000000000000000000000000000000000000000000000000000000"),
        license: "MIT",
    },
];

/// Every model a guardian may download here.
pub fn catalog() -> Vec<&'static CatalogModel> {
    let all: Vec<&'static CatalogModel> = CATALOG.iter().collect();
    #[cfg(test)]
    let all = all.into_iter().chain(TEST_CATALOG.iter()).collect();
    all
}

/// "huggingface.co" from a catalog URL.
pub fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or_default().to_string()
}

/// A catalog entry as Settings shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogView {
    pub id: &'static str,
    pub kind: Kind,
    pub label: &'static str,
    pub file: &'static str,
    pub approx_bytes: u64,
    pub host: String,
    /// Its SHA-256 is known, so the download is compared with it.
    pub pinned: bool,
    pub installed: bool,
}

/// A model file in the models folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledModel {
    pub file: String,
    pub bytes: u64,
    /// Taken when it was installed (`<file>.sha256` beside it).
    pub sha256: Option<String>,
    /// The catalog's label, or the file name.
    pub label: String,
}

/// What a [`ModelSource`] says when a download runs past its `max_bytes`.
pub const TOO_BIG: &str = "The download is much larger than expected";

/// Where catalog downloads come from.
#[async_trait]
pub trait ModelSource: Send + Sync {
    /// Stream `url` into `to`, reporting (bytes so far, total if known); refuse more than `max_bytes`
    /// with `Unavailable(TOO_BIG)`.
    async fn fetch(
        &self,
        url: &str,
        to: &Path,
        max_bytes: u64,
        progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
    ) -> CoreResult<()>;
}

/// The internet (the app only).
pub struct HttpSource;

#[async_trait]
impl ModelSource for HttpSource {
    async fn fetch(
        &self,
        url: &str,
        to: &Path,
        max_bytes: u64,
        progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
    ) -> CoreResult<()> {
        let failed = |e: reqwest::Error| CoreError::Unavailable(format!("The download failed: {e}"));
        let client = reqwest::Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(30 * 60))
            .build()
            .map_err(failed)?;
        let mut resp = client.get(url).send().await.map_err(failed)?.error_for_status().map_err(failed)?;
        let total = resp.content_length();
        let too_big = || CoreError::Unavailable(TOO_BIG.into());
        if total.is_some_and(|t| t > max_bytes) {
            return Err(too_big());
        }
        let mut f = std::fs::File::create(to).map_err(CoreError::internal)?;
        let mut n = 0u64;
        while let Some(chunk) = resp.chunk().await.map_err(failed)? {
            n += chunk.len() as u64;
            if n > max_bytes {
                return Err(too_big());
            }
            f.write_all(&chunk).map_err(CoreError::internal)?;
            progress(n, total);
        }
        f.flush().map_err(CoreError::internal)
    }
}

/// No downloads (every test app, and [`SpeechEngines::none`]).
pub struct NoNetwork;

#[async_trait]
impl ModelSource for NoNetwork {
    async fn fetch(&self, _: &str, _: &Path, _: u64, _: &(dyn Fn(u64, Option<u64>) + Send + Sync)) -> CoreResult<()> {
        Err(CoreError::Unavailable("Downloads are off here".into()))
    }
}

/// Files by URL (tests). `seen` keeps every URL asked for, and `limits` each `max_bytes` given.
#[derive(Default)]
pub struct FixtureSource {
    pub files: std::collections::BTreeMap<String, PathBuf>,
    pub seen: Mutex<Vec<String>>,
    pub limits: Mutex<Vec<u64>>,
}

#[async_trait]
impl ModelSource for FixtureSource {
    async fn fetch(
        &self,
        url: &str,
        to: &Path,
        max_bytes: u64,
        progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
    ) -> CoreResult<()> {
        self.seen.lock().expect("seen").push(url.to_string());
        self.limits.lock().expect("limits").push(max_bytes);
        let from = self.files.get(url).ok_or_else(|| CoreError::Unavailable("The download failed: 404".into()))?;
        let bytes = std::fs::read(from).map_err(CoreError::internal)?;
        if bytes.len() as u64 > max_bytes {
            return Err(CoreError::Unavailable(TOO_BIG.into()));
        }
        std::fs::write(to, &bytes).map_err(CoreError::internal)?;
        progress(bytes.len() as u64, Some(bytes.len() as u64));
        Ok(())
    }
}

/// The ggml magic: the first 4 bytes are `lmgg` (0x67676d6c little-endian).
pub fn is_ggml(first: &[u8]) -> bool {
    first.starts_with(b"lmgg")
}

fn starts_with_magic(path: &Path) -> bool {
    let mut head = [0u8; 4];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && is_ggml(&head)
}

/// SHA-256 of a file, read in pieces.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use sha2::Digest;
    let mut f = std::fs::File::open(path)?;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

async fn sha256_of(path: PathBuf) -> CoreResult<String> {
    tokio::task::spawn_blocking(move || sha256_file(&path))
        .await
        .map_err(CoreError::internal)?
        .map_err(CoreError::internal)
}

/// A model's file name inside the models folder: `[A-Za-z0-9._-]` only, never starting with a dot,
/// so a name can never leave the folder.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// An imported file's name made safe: other characters become `_`, leading dots go, `.bin` is added.
pub fn sanitize(name: &str) -> String {
    let s: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' }).collect();
    let s = s.trim_start_matches('.').chars().take(120).collect::<String>();
    let s = if s.is_empty() { "model".to_string() } else { s };
    if s.ends_with(".bin") { s } else { format!("{s}.bin") }
}

fn sidecar(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".sha256");
    PathBuf::from(p)
}

/// The speech-to-text models in the models folder, by file name.
pub fn installed(engines: &SpeechEngines) -> Vec<InstalledModel> {
    let dir = &engines.models_dir;
    if dir.as_os_str().is_empty() {
        return vec![];
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<InstalledModel> = entries
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_str()?.to_string();
            let meta = e.metadata().ok()?;
            if !meta.is_file() || !file.ends_with(".bin") || !valid_name(&file) || !starts_with_magic(&e.path()) {
                return None;
            }
            let sha256 = std::fs::read_to_string(sidecar(&e.path())).ok().map(|s| s.trim().to_string());
            let label = catalog().iter().find(|m| m.file == file).map(|m| m.label.to_string()).unwrap_or(file.clone());
            Some(InstalledModel { file, bytes: meta.len(), sha256, label })
        })
        .collect();
    out.sort_by(|a, b| a.file.cmp(&b.file));
    out
}

fn message(e: &CoreError) -> String {
    match e {
        CoreError::Invalid { message, .. } => message.clone(),
        CoreError::NotFound(m)
        | CoreError::Forbidden(m)
        | CoreError::Conflict(m)
        | CoreError::Unavailable(m)
        | CoreError::Internal(m) => m.clone(),
    }
}

/// Start downloading a catalog model (guardians; refused on a hosted server or when downloads are
/// off). Returns at once; `status().downloading` shows the progress, and the handle lets tests wait.
pub async fn download(
    engines: Arc<SpeechEngines>,
    pool: Pool,
    actor: &Actor,
    id: &str,
) -> CoreResult<tokio::task::JoinHandle<()>> {
    actor.require_guardian()?;
    engines.refuse_if_managed()?;
    if !engines.allow_download {
        return Err(CoreError::Forbidden(super::MANAGED.into()));
    }
    let m = *catalog()
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| CoreError::invalid("id", "That speech model isn't in Hearth's list"))?;
    if installed(&engines).iter().any(|i| i.file == m.file) {
        return Err(CoreError::Conflict("That speech model is already installed".into()));
    }
    {
        let mut d = engines.downloads.lock().expect("downloads");
        if d.get(m.id).is_some_and(|p| p.error.is_none()) {
            return Err(CoreError::Conflict("That speech model is already downloading".into()));
        }
        d.insert(m.id.into(), super::Progress { id: m.id.into(), bytes: 0, total: Some(m.approx_bytes), error: None });
    }
    let actor = actor.clone();
    Ok(tokio::spawn(async move {
        let r = fetch_and_install(&engines, &pool, &actor, &m).await;
        let mut d = engines.downloads.lock().expect("downloads");
        match r {
            Ok(()) => {
                d.remove(m.id);
            }
            Err(e) => {
                tracing::warn!("speech model download {} failed: {e}", m.id);
                if let Some(p) = d.get_mut(m.id) {
                    p.error = Some(message(&e));
                }
            }
        }
    }))
}

async fn fetch_and_install(engines: &SpeechEngines, pool: &Pool, actor: &Actor, m: &CatalogModel) -> CoreResult<()> {
    std::fs::create_dir_all(&engines.models_dir).map_err(CoreError::internal)?;
    let dest = engines.models_dir.join(m.file);
    let part = engines.models_dir.join(format!("{}.part", m.file));
    let progress = |bytes: u64, total: Option<u64>| {
        if let Some(p) = engines.downloads.lock().expect("downloads").get_mut(m.id) {
            p.bytes = bytes;
            p.total = total.or(p.total);
        }
    };
    let checked = async {
        // A pinned file has an exact size, so a download that runs past it stops there.
        // Going one byte past it is as wrong as being short, and says so in the same words.
        let wrong_size = || CoreError::Unavailable("The file wasn't the expected size".into());
        let max_bytes = if m.sha256.is_some() { m.approx_bytes } else { m.approx_bytes * 2 };
        match engines.source.fetch(m.url, &part, max_bytes, &progress).await {
            Err(CoreError::Unavailable(e)) if e == TOO_BIG && m.sha256.is_some() => return Err(wrong_size()),
            r => r?,
        }
        let len = std::fs::metadata(&part).map_err(CoreError::internal)?.len();
        let size_ok = match m.sha256 {
            Some(_) => len == m.approx_bytes,
            None => len.abs_diff(m.approx_bytes) * 20 <= m.approx_bytes,
        };
        if !size_ok {
            return Err(wrong_size());
        }
        if !starts_with_magic(&part) {
            return Err(CoreError::Unavailable("That isn't a whisper.cpp model file (ggml)".into()));
        }
        let sha = sha256_of(part.clone()).await?;
        if m.sha256.is_some_and(|want| want != sha) {
            return Err(CoreError::Unavailable("The file doesn't match its known fingerprint".into()));
        }
        Ok(sha)
    };
    let sha = match checked.await {
        Ok(sha) => sha,
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
    };
    std::fs::rename(&part, &dest).map_err(CoreError::internal)?;
    std::fs::write(sidecar(&dest), &sha).map_err(CoreError::internal)?;
    audit::record(pool, Some(actor), "speech.model.download", m.id, json!({ "file": m.file, "sha256": sha })).await
}

/// The largest model file Hearth imports.
pub const MAX_IMPORT_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Copy a whisper.cpp model from a path on this computer into the models folder (guardians; refused
/// on a hosted server).
pub async fn import_file(
    engines: &SpeechEngines,
    pool: &Pool,
    actor: &Actor,
    path: &str,
) -> CoreResult<InstalledModel> {
    actor.require_guardian()?;
    engines.refuse_if_managed()?;
    let not_model = || CoreError::invalid("path", "That isn't a whisper.cpp model file (ggml)");
    let from = Path::new(path.trim());
    if !from.is_absolute() {
        return Err(CoreError::invalid("path", "Give the full path to the model file"));
    }
    let meta = std::fs::metadata(from).map_err(|_| not_model())?;
    if !meta.is_file() || meta.len() > MAX_IMPORT_BYTES || !starts_with_magic(from) {
        return Err(not_model());
    }
    let name = sanitize(&from.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    if engines.models_dir.as_os_str().is_empty() {
        return Err(CoreError::Unavailable("Speech isn't set up on this Hearth".into()));
    }
    std::fs::create_dir_all(&engines.models_dir).map_err(CoreError::internal)?;
    let dest = engines.models_dir.join(&name);
    if dest.exists() {
        return Err(CoreError::invalid("path", "A model with that file name is already installed"));
    }
    let part = engines.models_dir.join(format!("{name}.part"));
    let (src, tmp) = (from.to_path_buf(), part.clone());
    let copied = tokio::task::spawn_blocking(move || std::fs::copy(&src, &tmp)).await.map_err(CoreError::internal)?;
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&part);
        return Err(CoreError::internal(e));
    }
    let sha = match sha256_of(part.clone()).await {
        Ok(s) => s,
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
    };
    std::fs::rename(&part, &dest).map_err(CoreError::internal)?;
    std::fs::write(sidecar(&dest), &sha).map_err(CoreError::internal)?;
    audit::record(pool, Some(actor), "speech.model.import", &name, json!({ "sha256": sha })).await?;
    installed(engines)
        .into_iter()
        .find(|i| i.file == name)
        .ok_or_else(|| CoreError::Internal("The model was copied but can't be read".into()))
}

/// Delete an installed model (guardians; refused on a hosted server, where every household shares
/// the operator's models).
pub async fn remove(engines: &SpeechEngines, pool: &Pool, actor: &Actor, file: &str) -> CoreResult<()> {
    actor.require_guardian()?;
    engines.refuse_if_managed()?;
    if !valid_name(file) {
        return Err(CoreError::invalid("file", "That isn't a speech model file name"));
    }
    let path = engines.models_dir.join(file);
    // Only an installed model: never a fingerprint file, a download in progress or anything else
    // that happens to be in the folder.
    if engines.models_dir.as_os_str().is_empty() || !installed(engines).iter().any(|m| m.file == file) {
        return Err(CoreError::not_found("speech model"));
    }
    std::fs::remove_file(&path).map_err(CoreError::internal)?;
    let _ = std::fs::remove_file(sidecar(&path));
    audit::record(pool, Some(actor), "speech.model.remove", file, json!({})).await
}

// ---- Kokoro voice folders (S347, ADR-147)

/// The most a Kokoro folder may hold: 1.5 GB in 5,000 files.
pub const MAX_VOICE_BYTES: u64 = 1_536 * 1024 * 1024;
pub const MAX_VOICE_FILES: usize = 5_000;

/// A Kokoro folder's name inside `<models>/kokoro`: `[A-Za-z0-9._-]`, never starting with a dot.
pub fn sanitize_dir(name: &str) -> String {
    let s: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' }).collect();
    let s = s.trim_start_matches('.').chars().take(120).collect::<String>();
    if s.is_empty() { "kokoro".to_string() } else { s }
}

/// Every file in `dir` (recursively) with its size, refusing symlinks and anything over the limits.
fn walk(dir: &Path) -> CoreResult<Vec<(PathBuf, u64)>> {
    let too_big = || CoreError::invalid("dir", "That Kokoro folder is too big (1.5 GB and 5,000 files at most)");
    let mut out = vec![];
    let mut total = 0u64;
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).map_err(CoreError::internal)? {
            let e = e.map_err(CoreError::internal)?;
            let meta = std::fs::symlink_metadata(e.path()).map_err(CoreError::internal)?;
            if meta.file_type().is_symlink() {
                return Err(CoreError::invalid("dir", "That Kokoro folder has a shortcut (symlink) in it"));
            }
            if meta.is_dir() {
                dirs.push(e.path());
            } else if meta.is_file() {
                total += meta.len();
                out.push((e.path(), meta.len()));
                if out.len() > MAX_VOICE_FILES || total > MAX_VOICE_BYTES {
                    return Err(too_big());
                }
            }
        }
    }
    Ok(out)
}

fn folder_bytes(dir: &Path) -> u64 {
    walk(dir).map(|f| f.iter().map(|(_, n)| n).sum()).unwrap_or(0)
}

/// The Kokoro folders in `<models>/kokoro`, by name (each one passes `KokoroCli::check_dir`).
pub fn installed_voices(engines: &SpeechEngines) -> Vec<InstalledModel> {
    let dir = engines.kokoro_dir();
    if dir.as_os_str().is_empty() {
        return vec![];
    }
    let Ok(entries) = std::fs::read_dir(&dir) else { return vec![] };
    let mut out: Vec<InstalledModel> = entries
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_str()?.to_string();
            let meta = std::fs::symlink_metadata(e.path()).ok()?;
            if !meta.is_dir() || !valid_name(&file) || KokoroCli::check_dir(&e.path()).is_err() {
                return None;
            }
            Some(InstalledModel { bytes: folder_bytes(&e.path()), sha256: None, label: file.clone(), file })
        })
        .collect();
    out.sort_by(|a, b| a.file.cmp(&b.file));
    out
}

/// Copy a Kokoro model folder from a path on this computer into `<models>/kokoro/<name>`
/// (guardians; refused on a hosted server). The folder must hold `model.onnx`, `voices.bin`,
/// `tokens.txt`, and `espeak-ng-data/` or `lexicon-us-en.txt` (ADR-175); no symlinks; 1.5 GB and
/// 5,000 files at most. Audited.
pub async fn import_dir(engines: &SpeechEngines, pool: &Pool, actor: &Actor, dir: &str) -> CoreResult<InstalledModel> {
    actor.require_guardian()?;
    engines.refuse_if_managed()?;
    let from = Path::new(dir.trim());
    if !from.is_absolute() {
        return Err(CoreError::invalid("dir", "Give the full path to the Kokoro folder"));
    }
    if std::fs::symlink_metadata(from).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(CoreError::invalid("dir", "That Kokoro folder has a shortcut (symlink) in it"));
    }
    KokoroCli::check_dir(from)?;
    let files = walk(from)?;
    let name = sanitize_dir(&from.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    let root = engines.kokoro_dir();
    if root.as_os_str().is_empty() {
        return Err(CoreError::Unavailable("Speech isn't set up on this Hearth".into()));
    }
    std::fs::create_dir_all(&root).map_err(CoreError::internal)?;
    let dest = root.join(&name);
    if dest.exists() {
        return Err(CoreError::invalid("dir", "A Kokoro folder with that name is already installed"));
    }
    // Copied beside the destination under a dot name (never listed), then renamed into place.
    let part = root.join(format!(".{name}.part"));
    // A copy a crash left half done would otherwise be merged into this one.
    let _ = std::fs::remove_dir_all(&part);
    let (src, tmp) = (from.to_path_buf(), part.clone());
    let copied = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        for (f, _) in &files {
            let rel = f.strip_prefix(&src).map_err(std::io::Error::other)?;
            let to = tmp.join(rel);
            if let Some(p) = to.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::copy(f, &to)?;
        }
        Ok(())
    })
    .await
    .map_err(CoreError::internal)?;
    if let Err(e) = copied {
        let _ = std::fs::remove_dir_all(&part);
        return Err(CoreError::internal(e));
    }
    if let Err(e) = std::fs::rename(&part, &dest) {
        let _ = std::fs::remove_dir_all(&part);
        return Err(CoreError::internal(e));
    }
    let bytes = folder_bytes(&dest);
    audit::record(pool, Some(actor), "speech.voice.import", &name, json!({ "bytes": bytes })).await?;
    installed_voices(engines)
        .into_iter()
        .find(|i| i.file == name)
        .ok_or_else(|| CoreError::Internal("The Kokoro folder was copied but can't be read".into()))
}
