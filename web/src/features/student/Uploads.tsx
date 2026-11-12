import { upload, type ApiError } from '../../api/call';
import { useToast } from '../../components';
import { t } from '../../i18n';

/** Per-problem photo upload ("Add photo" → "Photo added"). */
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
      {count > 0 ? t('student.photoAdded') : t('student.addPhoto')}
      <span className="visually-hidden"> {t('student.forProblem', { label })}</span>
      <input
        className="visually-hidden"
        type="file"
        accept="image/*,application/pdf"
        disabled={disabled}
        onChange={async (e) => {
          const f = e.target.files?.[0];
          if (!f) return;
          try {
            await upload('submission', ownerId, f, `${label} · ${f.name}`);
            onDone();
          } catch (err) {
            toast.show((err as ApiError).message, { tone: 'error' });
          }
        }}
      />
    </label>
  );
}
