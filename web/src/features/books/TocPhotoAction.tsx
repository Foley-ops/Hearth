import { useRef, useState } from 'react';
import { useAiFeatures } from '../../api/ai';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import { fileToBase64 } from '../../lib/download';
import { downscale } from '../student/Uploads';
import './books.css';

/** The photo types every vision model reads (the server checks again). */
const VISION_MIME = ['image/jpeg', 'image/png', 'image/webp'];
/** The most photos of a contents page one run reads (`toc_to_structure::MAX_PHOTOS`). */
export const MAX_PHOTOS = 4;
/** The largest photo sent to a model (`images::MAX_IMAGE_BYTES`). */
export const MAX_PHOTO_BYTES = 3_750_000;

/** Bytes a base64 string decodes to. */
function decodedSize(b64: string): number {
  const pad = b64.endsWith('==') ? 2 : b64.endsWith('=') ? 1 : 0;
  return Math.floor((b64.length * 3) / 4) - pad;
}

/** "Draft the structure from photos (AI)" for a textbook with no structure yet (S343). The photos of
 * its contents page are shrunk in the browser and sent inline with the run; Hearth never stores
 * them. The structure waits in the drafts inbox until the guardian accepts it. Renders nothing
 * unless the feature is on. */
export function TocPhotoAction({ textbookId }: { textbookId: string }) {
  const { isOn } = useAiFeatures();
  const [photos, setPhotos] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [reading, setReading] = useState(false);
  // Only the latest pick counts: an earlier, slower one finishing later never replaces it.
  const latest = useRef(0);
  if (!isOn('toc_to_structure')) return null;

  const pick = async (list: FileList | null) => {
    const files = Array.from(list ?? []);
    const seq = ++latest.current;
    const current = () => seq === latest.current;
    setPhotos([]);
    setError(null);
    setReading(false);
    if (files.length === 0) return;
    if (files.length > MAX_PHOTOS) {
      setError(t('structure.tocTooMany', { n: MAX_PHOTOS }));
      return;
    }
    setReading(true);
    try {
      const out: string[] = [];
      for (const f of files) {
        // Photos are shrunk (long edge 2,400 px, JPEG) as student uploads are, which also converts
        // HEIC wherever the browser can read it.
        const blob = await downscale(f);
        if (!current()) return;
        if (!VISION_MIME.includes(blob.type)) {
          setError(t('structure.tocNotPhoto', { name: f.name }));
          return;
        }
        const b64 = await fileToBase64(blob);
        if (!current()) return;
        if (decodedSize(b64) > MAX_PHOTO_BYTES) {
          setError(t('structure.tocTooLarge', { name: f.name }));
          return;
        }
        out.push(b64);
      }
      setPhotos(out);
    } catch {
      if (current()) setError(t('structure.tocUnreadable'));
    } finally {
      if (current()) setReading(false);
    }
  };

  return (
    <div className="stack toc-photos">
      <div className="row wrap">
        <label className="btn">
          {t('structure.tocPhotos')}
          <input
            className="visually-hidden"
            type="file"
            multiple
            accept="image/jpeg,image/png,image/webp"
            onChange={(e) => void pick(e.target.files)}
          />
        </label>
        {photos.length > 0 && <span className="small">{t('structure.tocChosen', { n: photos.length })}</span>}
      </div>
      <p className="small muted">{t('structure.tocHint')}</p>
      {error && (
        <p className="small ai-error" role="alert">
          {error}
        </p>
      )}
      <AiAction
        feature="toc_to_structure"
        input={{ textbookId, photos }}
        label={t('structure.fromPhotoAI')}
        disabled={photos.length === 0 || reading}
      />
    </div>
  );
}
