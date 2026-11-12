import { useState, type FormEvent } from 'react';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Card, Dialog, Field, SelectField } from '../../components';
import { t } from '../../i18n';
import { rhythmSummary } from '../week/RhythmsPanel';
import type { Rhythm } from '../week/types';
import type { Category } from './CategoriesSettings';

interface Row {
  title: string;
  categoryId: string;
  startTime: string;
  durationMin: number;
  lanes: string[];
}

function toRows(r: Rhythm | null): Row[] {
  return (r?.blocks ?? []).map((b) => ({
    title: b.title,
    categoryId: b.categoryId,
    startTime: b.startTime,
    durationMin: b.durationMin,
    lanes: JSON.parse(b.lanesJson) as string[],
  }));
}

function RhythmEditor({ rhythm, onClose }: { rhythm: Rhythm | null; onClose: () => void }) {
  const categories = useCommand<Category[]>('category.list', {});
  const students = useCommand<Student[]>('student.list', {});
  const save = useMutationCommand(rhythm ? 'rhythm.update' : 'rhythm.create', ['rhythm.']);
  const [name, setName] = useState(rhythm?.name ?? '');
  const [rows, setRows] = useState<Row[]>(toRows(rhythm));
  const lanes = [
    { id: 'together', label: t('week.legendTogether') },
    ...(students.data ?? []).map((s) => ({ id: s.id, label: s.displayName })),
  ];
  const setRow = (i: number, patch: Partial<Row>) =>
    setRows((rs) => rs.map((r, j) => (j === i ? { ...r, ...patch } : r)));
  const submit = (e: FormEvent) => {
    e.preventDefault();
    save.mutate({ ...(rhythm ? { id: rhythm.id } : {}), name, blocks: rows }, { onSuccess: onClose });
  };
  return (
    <Dialog open title={rhythm ? t('rhythms.edit', { name: rhythm.name }) : t('rhythms.new')} onClose={onClose}>
      <form className="auth-form" onSubmit={submit}>
        <Field label={t('rhythms.name')} value={name} onChange={(e) => setName(e.target.value)} />
        {rows.map((r, i) => (
          <fieldset key={i} className="fieldset" style={{ borderTop: '1px solid var(--color-divider)', paddingTop: 8 }}>
            <legend>{t('rhythms.blockN', { n: i + 1 })}</legend>
            <div className="form-grid">
              <Field
                label={t('rhythms.title2')}
                value={r.title}
                onChange={(e) => setRow(i, { title: e.target.value })}
              />
              <SelectField
                label={t('rhythms.category')}
                value={r.categoryId}
                onChange={(e) => setRow(i, { categoryId: e.target.value })}
              >
                <option value="">—</option>
                {(categories.data ?? []).map((c) => (
                  <option key={c.id} value={c.id}>
                    {c.label}
                  </option>
                ))}
              </SelectField>
              <Field
                label={t('rhythms.start')}
                type="time"
                value={r.startTime}
                onChange={(e) => setRow(i, { startTime: e.target.value })}
              />
              <Field
                label={t('rhythms.minutes')}
                type="number"
                min={5}
                step={5}
                value={r.durationMin}
                onChange={(e) => setRow(i, { durationMin: Number(e.target.value) })}
              />
              <SelectField
                label={t('rhythms.lane')}
                value={r.lanes[0] ?? ''}
                onChange={(e) => setRow(i, { lanes: [e.target.value] })}
              >
                {lanes.map((l) => (
                  <option key={l.id} value={l.id}>
                    {l.label}
                  </option>
                ))}
              </SelectField>
            </div>
            <Button size="small" onClick={() => setRows(rows.filter((_, j) => j !== i))}>
              {t('rhythms.remove')}
            </Button>
          </fieldset>
        ))}
        <Button
          onClick={() =>
            setRows([...rows, { title: '', categoryId: '', startTime: '08:00', durationMin: 30, lanes: ['together'] }])
          }
        >
          {t('rhythms.addBlock')}
        </Button>
        {save.error && (
          <p className="error" role="alert">
            {save.error.message}
          </p>
        )}
        <div className="dialog-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary">
            {t('common.save')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

export function RhythmsSettings() {
  const rhythms = useCommand<Rhythm[]>('rhythm.list', {});
  const [editing, setEditing] = useState<Rhythm | 'new' | null>(null);
  return (
    <Card
      title={t('rhythms.title')}
      actions={
        <Button variant="primary" onClick={() => setEditing('new')}>
          {t('rhythms.new')}
        </Button>
      }
    >
      <div className="settings-list">
        {(rhythms.data ?? []).map((r) => (
          <div key={r.id} className="settings-row">
            <div className="who">
              <strong>{r.name}</strong>
              <span className="muted small">{rhythmSummary(r)}</span>
            </div>
            <div className="actions">
              <Button size="small" onClick={() => setEditing(r)} aria-label={t('rhythms.edit', { name: r.name })}>
                {t('common.edit')}
              </Button>
            </div>
          </div>
        ))}
      </div>
      {editing && <RhythmEditor rhythm={editing === 'new' ? null : editing} onClose={() => setEditing(null)} />}
    </Card>
  );
}
