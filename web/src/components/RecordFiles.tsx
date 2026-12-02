import { attachmentUrl, call, upload, type ApiError } from '../api/call';
import { useCommand } from '../api/hooks';
import { sizeText } from '../api/levels';
import { t } from '../i18n';
import { Button, useToast } from './index';

export interface FileRow {
  id: string;
  mime: string;
  bytes: number;
  originalName: string | null;
}

/** The file chooser of a record's Files: PDF, images or plain text (`ALLOWED_MIME`). */
export function AddFileInput({ onFile }: { onFile: (f: File) => void | Promise<void> }) {
  return (
    <>
      <label className="btn btn-small record-file-add">
        {t('courses.addFile')}
        <input
          className="visually-hidden"
          type="file"
          accept="image/*,application/pdf,text/plain"
          onChange={async (e) => {
            const input = e.target;
            const f = input.files?.[0];
            if (!f) return;
            try {
              await onFile(f);
            } finally {
              input.value = '';
            }
          }}
        />
      </label>
      <span className="muted small">{t('courses.wordAsPdf')}</span>
    </>
  );
}

/**
 * A course's or a transcript line's Files (COLLEGE_PREP §3.3): list with name and size, and, unless
 * `readOnly`, upload and remove (guardians only). A read-only list with no files renders nothing.
 */
export function RecordFiles({
  ownerType,
  ownerId,
  label = t('courses.files'),
  readOnly = false,
}: {
  ownerType: 'course' | 'transcript_entry';
  ownerId: string;
  label?: string;
  readOnly?: boolean;
}) {
  const toast = useToast();
  const files = useCommand<FileRow[]>('attachment.list', { ownerType, ownerId });
  const fail = (err: unknown) => toast.show((err as ApiError).message, { tone: 'error' });
  const rows = files.data ?? [];
  if (readOnly && rows.length === 0) return null;
  return (
    <div className="record-files" role="group" aria-label={label}>
      <span className="record-files-label">{label}</span>
      {rows.map((f) => (
        <div key={f.id} className="record-file">
          <a href={attachmentUrl(f.id)} target="_blank" rel="noreferrer">
            {f.originalName ?? f.mime}
          </a>
          <span className="muted small">
            {sizeText(f.bytes)}
            {!readOnly && (
              <>
                {' · '}
                <Button
                  variant="link"
                  size="small"
                  aria-label={t('courses.removeFileNamed', { name: f.originalName ?? f.mime })}
                  onClick={async () => {
                    try {
                      await call('attachment.delete', { id: f.id });
                      await files.refetch();
                    } catch (err) {
                      fail(err);
                    }
                  }}
                >
                  {t('courses.removeFile')}
                </Button>
              </>
            )}
          </span>
        </div>
      ))}
      {!readOnly && (
        <AddFileInput
          onFile={async (f) => {
            try {
              await upload(ownerType, ownerId, f, f.name);
              await files.refetch();
            } catch (err) {
              fail(err);
            }
          }}
        />
      )}
    </div>
  );
}
