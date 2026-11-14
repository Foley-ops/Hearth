//! Photos for vision features (S335; S336 and S343 reuse it): checked bytes become a
//! `Part::Image` that rides with the feature's prompt (`Context::with_images`). Photos are never
//! stored by the AI path: the gateway hashes them for the cache key, the leak scan and the cost
//! estimate, and only the model gets the bytes (ADR-133).

use base64::Engine;
use hearth_core::ai::types::Part;
use hearth_core::attachments::{self, Attachment};
use hearth_core::{CoreError, CoreResult};

use crate::Ctx;

/// The largest photo sent: 5 MB once base64-encoded, Anthropic's per-image limit (grading C12).
/// The browser already downscales photos students take (long edge 2,400 px), so most are far
/// smaller.
pub const MAX_IMAGE_BYTES: usize = 3_750_000;

/// The photo types every vision model reads.
pub const VISION_MIME: [&str; 3] = ["image/jpeg", "image/png", "image/webp"];

fn unreadable(field: &str) -> CoreError {
    CoreError::invalid(field, "Hearth can read JPEG, PNG or WebP photos with AI. Take the photo again in one of those.")
}

/// Checked bytes → `Part::Image`. `field` names the request field in errors.
pub fn image(bytes: Vec<u8>, field: &str) -> CoreResult<Part> {
    let mime = attachments::sniff(&bytes, None).map_err(|_| unreadable(field))?;
    if !VISION_MIME.contains(&mime) {
        return Err(unreadable(field));
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(CoreError::invalid(field, "This photo is too large for AI reading (3.75 MB at most)."));
    }
    Ok(Part::Image { media_type: mime.to_string(), data: bytes })
}

/// An attachment the caller already read (household-scoped) → its checked photo.
pub async fn from_attachment(ctx: &Ctx, a: &Attachment, field: &str) -> CoreResult<Part> {
    let bytes = ctx.app.blobs_for(&a.household_id).get(&a.blob_hash)?;
    image(bytes, field)
}

/// A photo sent inline as base64 (never stored) → its checked photo.
pub fn from_base64(s: &str, field: &str) -> CoreResult<Part> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .map_err(|_| CoreError::invalid(field, "The photo could not be read"))?;
    image(bytes, field)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = include_bytes!("../../../../fixtures/uploads/tiny.png");

    #[test]
    fn only_readable_photos_of_a_sendable_size() {
        let p = image(PNG.to_vec(), "photo").unwrap();
        assert_eq!(p, Part::Image { media_type: "image/png".into(), data: PNG.to_vec() });
        let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic".to_vec();
        let e = image(heic, "attachmentIds").unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "attachmentIds" && message.contains("JPEG, PNG or WebP")),
            "{e:?}"
        );
        let pdf = include_bytes!("../../../../fixtures/uploads/tiny.pdf").to_vec();
        assert!(matches!(image(pdf, "photo"), Err(CoreError::Invalid { .. })));
        assert!(
            matches!(image(b"plain words".to_vec(), "photo"), Err(CoreError::Invalid { field, .. }) if field == "photo")
        );
        let mut big = PNG.to_vec();
        big.resize(MAX_IMAGE_BYTES + 1, 0);
        let e = image(big, "photo").unwrap_err();
        assert!(e.to_string().contains("too large"), "{e}");
        let ok = base64::engine::general_purpose::STANDARD.encode(PNG);
        assert!(from_base64(&ok, "photo").is_ok());
        assert!(from_base64("not base64!", "photo").unwrap_err().to_string().contains("could not be read"));
    }
}
