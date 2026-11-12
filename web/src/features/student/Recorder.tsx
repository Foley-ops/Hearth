import { upload } from '../../api/call';
import { t } from '../../i18n';

/** Audio narration (recording arrives with the audio step); file upload works everywhere. */
export function Recorder({ ownerId, disabled, onDone }: { ownerId: string; disabled?: boolean; onDone: () => void }) {
  return (
    <label className="btn">
      {t('student.uploadAudio')}
      <input
        className="visually-hidden"
        type="file"
        accept="audio/*"
        disabled={disabled}
        onChange={async (e) => {
          const f = e.target.files?.[0];
          if (f) {
            await upload('submission', ownerId, f, f.name);
            onDone();
          }
        }}
      />
    </label>
  );
}
