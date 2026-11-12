import { useState, type FormEvent } from 'react';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, Dialog, Field } from '../../components';
import { t } from '../../i18n';

export interface Category {
  id: string;
  key: string;
  label: string;
  kind: string;
  studentId: string | null;
  colorBg: string;
  colorFg: string;
  complianceSubjectsJson: string;
}

export function subjectsOf(c: Category): string[] {
  try {
    return JSON.parse(c.complianceSubjectsJson) as string[];
  } catch {
    return [];
  }
}

function EditCategory({ category, onClose }: { category: Category; onClose: () => void }) {
  const update = useMutationCommand('category.update', ['category.', 'schedule.']);
  const [label, setLabel] = useState(category.label);
  const [bg, setBg] = useState(category.colorBg);
  const [fg, setFg] = useState(category.colorFg);
  const [subjects, setSubjects] = useState(subjectsOf(category).join(', '));
  const submit = (e: FormEvent) => {
    e.preventDefault();
    update.mutate(
      {
        id: category.id,
        label,
        colorBg: bg,
        colorFg: fg,
        complianceSubjects: subjects
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean),
      },
      { onSuccess: onClose },
    );
  };
  return (
    <Dialog open title={t('categories.editTitle', { name: category.label })} onClose={onClose}>
      <form className="auth-form" onSubmit={submit}>
        <Field
          label={t('categories.label')}
          value={label}
          onChange={(e) => setLabel(e.target.value)}
          disabled={category.studentId !== null}
          hint={category.studentId ? t('categories.studentHint') : undefined}
        />
        <div className="form-grid">
          <Field
            label={t('categories.background')}
            type="color"
            value={bg}
            onChange={(e) => setBg(e.target.value.toUpperCase())}
          />
          <Field
            label={t('categories.text')}
            type="color"
            value={fg}
            onChange={(e) => setFg(e.target.value.toUpperCase())}
          />
        </div>
        <Field
          label={t('categories.subjects')}
          value={subjects}
          onChange={(e) => setSubjects(e.target.value)}
          hint={t('categories.subjectsHint')}
          error={update.error?.message}
        />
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

export function CategoriesSettings() {
  const list = useCommand<Category[]>('category.list', {});
  const [editing, setEditing] = useState<Category | null>(null);
  return (
    <Card title={t('categories.title')}>
      <p className="muted small" style={{ margin: 0 }}>
        {t('categories.intro')}
      </p>
      <div className="settings-list">
        {(list.data ?? []).map((c) => (
          <div key={c.id} className="settings-row">
            <span className="chip" style={{ background: c.colorBg, color: c.colorFg }}>
              {c.label}
            </span>
            <div className="who">
              <span className="muted small">
                {subjectsOf(c).length
                  ? t('categories.countsAs', { list: subjectsOf(c).join(', ') })
                  : t('categories.noSubjects')}
              </span>
            </div>
            <div className="actions">
              <Button
                size="small"
                onClick={() => setEditing(c)}
                aria-label={t('categories.editTitle', { name: c.label })}
              >
                {t('common.edit')}
              </Button>
            </div>
          </div>
        ))}
      </div>
      {editing && <EditCategory category={editing} onClose={() => setEditing(null)} />}
    </Card>
  );
}
