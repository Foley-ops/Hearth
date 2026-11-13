import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Card, Checkbox } from '../../components';
import { t } from '../../i18n';

interface Options {
  enabled: boolean;
  showGrades: boolean;
  younger: boolean;
}

function Row({ s }: { s: Student }) {
  const opts = useCommand<Options>('progress.studentOptions', { studentId: s.id });
  const save = useMutationCommand('progress.setStudentOptions', ['progress.']);
  const o = opts.data;
  if (!o) return null;
  const set = (patch: Partial<Options>) => save.mutate({ studentId: s.id, ...o, ...patch });
  return (
    <fieldset className="stack">
      <legend>{s.displayName}</legend>
      <Checkbox
        label={t('studentProgress.enabled', { name: s.displayName })}
        checked={o.enabled}
        onChange={(e) => set({ enabled: e.target.checked })}
      />
      <Checkbox
        label={t('studentProgress.showGrades')}
        checked={o.showGrades}
        disabled={!o.enabled}
        onChange={(e) => set({ showGrades: e.target.checked })}
      />
      <Checkbox
        label={t('studentProgress.younger')}
        checked={o.younger}
        disabled={!o.enabled}
        onChange={(e) => set({ younger: e.target.checked })}
      />
    </fieldset>
  );
}

/** Settings → Students: what each child's own progress page shows (PROGRESS_ANALYTICS §6). */
export function StudentProgressOptions() {
  const list = useCommand<Student[]>('student.list', {});
  const students = (list.data ?? []).filter((s) => !s.archived);
  if (students.length === 0) return null;
  return (
    <Card title={t('studentProgress.title')}>
      <p className="small muted">{t('studentProgress.body')}</p>
      {students.map((s) => (
        <Row key={s.id} s={s} />
      ))}
    </Card>
  );
}
