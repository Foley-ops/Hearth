import { attachmentUrl, call, upload, type ApiError } from '../../api/call';
import { Button, useToast } from '../../components';
import { t } from '../../i18n';
import type { Attachment } from './AssignmentDetail';

export const MAX_EDGE = 2400;

/** Target size keeping the aspect ratio, so the long edge is at most `max`. */
export function fitWithin(w: number, h: number, max = MAX_EDGE): { w: number; h: number } {
  const long = Math.max(w, h);
  if (long <= max) return { w, h };
  const k = max / long;
  return { w: Math.round(w * k), h: Math.round(h * k) };
}

/** Downscale photos in the browser before upload; anything else passes through unchanged. */
export async function downscale(file: File, max = MAX_EDGE): Promise<Blob> {
  if (!file.type.startsWith('image/') || typeof createImageBitmap !== 'function') return file;
  try {
    const bmp = await createImageBitmap(file);
    const size = fitWithin(bmp.width, bmp.height, max);
    if (size.w === bmp.width && size.h === bmp.height) return file;
    const canvas = document.createElement('canvas');
    canvas.width = size.w;
    canvas.height = size.h;
    const ctx = canvas.getContext('2d');
    if (!ctx) return file;
    ctx.drawImage(bmp, 0, 0, size.w, size.h);
    return await new Promise<Blob>((resolve) => canvas.toBlob((b) => resolve(b ?? file), 'image/jpeg', 0.88));
  } catch {
    return file;
  }
}

export function isTouch(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia('(pointer: coarse)').matches;
}

export async function uploadPhoto(ownerId: string, file: File, name: string) {
  const blob = await downscale(file);
  const finalName = blob === file ? name : name.replace(/\.(png|heic|webp|jpe?g)$/i, '') + '.jpg';
  return upload<Attachment>('submission', ownerId, blob, finalName);
}

/** Per-problem photo upload ("Add photo" → "Photo added"), camera first on tablets. */
export function PhotoButton({
  ownerId,
  label,
  count,
  disabled,
  onDone,
}: {
  ownerId: string;
  label: string;
  count: number;
  disabled?: boolean;
  onDone: () => void;
}) {
  const toast = useToast();
  return (
    <label className={disabled ? 'btn btn-small btn-disabled' : 'btn btn-small'}>
      {count > 0 ? t('student.photoAdded') : t('student.addPhoto')}{' '}
      <span className="visually-hidden">{t('student.forProblem', { label })}</span>
      <input
        className="visually-hidden"
        type="file"
        accept="image/*,application/pdf"
        {...(isTouch() ? { capture: 'environment' as const } : {})}
        disabled={disabled}
        onChange={async (e) => {
          const f = e.target.files?.[0];
          if (!f) return;
          try {
            await uploadPhoto(ownerId, f, `${label} · ${f.name}`);
            onDone();
          } catch (err) {
            toast.show((err as ApiError).message, { tone: 'error' });
          }
        }}
      />
    </label>
  );
}

/** Thumbnails of what's attached, removable until the work is turned in. */
export function Thumbs({
  files,
  editable,
  onChange,
}: {
  files: Attachment[];
  editable: boolean;
  onChange: () => void;
}) {
  const toast = useToast();
  if (files.length === 0) return null;
  return (
    <ul className="thumbs" aria-label={t('student.attached')}>
      {files.map((f) => (
        <li key={f.id}>
          {f.mime.startsWith('image/') ? (
            <img src={attachmentUrl(f.id)} alt={f.originalName ?? t('student.photo')} />
          ) : (
            <span className="file-chip">{f.originalName ?? f.mime}</span>
          )}
          {editable && (
            <Button
              size="small"
              aria-label={t('student.removeFile', { name: f.originalName ?? '' })}
              onClick={async () => {
                try {
                  await call('attachment.delete', { id: f.id });
                  onChange();
                } catch (err) {
                  toast.show((err as ApiError).message, { tone: 'error' });
                }
              }}
            >
              {t('common.delete')}
            </Button>
          )}
        </li>
      ))}
    </ul>
  );
}
