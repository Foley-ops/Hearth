import { useState, type FormEvent } from 'react';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, EmptyState, Field } from '../../components';
import { t } from '../../i18n';

export interface TermBreak {
  id: string;
  termId: string;
  name: string;
  startDate: string;
  endDate: string;
}

export interface Term {
  id: string;
  name: string;
  startDate: string;
  endDate: string;
  schoolDays: string;
  breaks: TermBreak[];
}

const DAYS: [string, string][] = [
  ['MO', 'Mon'],
  ['TU', 'Tue'],
  ['WE', 'Wed'],
  ['TH', 'Thu'],
  ['FR', 'Fri'],
  ['SA', 'Sat'],
  ['SU', 'Sun'],
];

function SchoolDays({ term }: { term: Term }) {
  const update = useMutationCommand('term.update', ['term.']);
  const days = term.schoolDays.split(',');
  const toggle = (d: string) => {
    const next = days.includes(d) ? days.filter((x) => x !== d) : [...days, d];
    if (next.length === 0) return;
    update.mutate({ id: term.id, schoolDays: next.join(',') });
  };
  return (
    <div className="row" role="group" aria-label={t('terms.schoolDaysFor', { name: term.name })}>
      {DAYS.map(([code, label]) => (
        <Button
          key={code}
          size="small"
          aria-pressed={days.includes(code)}
          variant={days.includes(code) ? 'primary' : 'secondary'}
          onClick={() => toggle(code)}
        >
          {label}
        </Button>
      ))}
    </div>
  );
}

function AddBreak({ termId }: { termId: string }) {
  const add = useMutationCommand('term.addBreak', ['term.']);
  const [b, setB] = useState({ name: '', startDate: '', endDate: '' });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    add.mutate(
      { termId, ...b },
      { onSuccess: () => setB({ name: '', startDate: '', endDate: '' }) },
    );
  };
  return (
    <form className="form-grid" onSubmit={submit} aria-label={t('terms.addBreak')}>
      <Field
        label={t('terms.breakName')}
        value={b.name}
        onChange={(e) => setB({ ...b, name: e.target.value })}
        placeholder="Thanksgiving week"
      />
      <Field
        label={t('terms.breakStart')}
        type="date"
        value={b.startDate}
        onChange={(e) => setB({ ...b, startDate: e.target.value })}
      />
      <Field
        label={t('terms.breakEnd')}
        type="date"
        value={b.endDate}
        onChange={(e) => setB({ ...b, endDate: e.target.value })}
        error={add.error?.message}
      />
      <div className="row" style={{ alignSelf: 'end' }}>
        <Button type="submit">{t('terms.addBreak')}</Button>
      </div>
    </form>
  );
}

export function TermsSettings() {
  const terms = useCommand<Term[]>('term.list', {});
  const create = useMutationCommand('term.create', ['term.']);
  const remove = useMutationCommand('term.removeBreak', ['term.']);
  const [draft, setDraft] = useState({ name: '', startDate: '', endDate: '' });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    create.mutate(draft, { onSuccess: () => setDraft({ name: '', startDate: '', endDate: '' }) });
  };
  return (
    <>
      {(terms.data ?? []).map((term) => (
        <Card
          key={term.id}
          title={term.name}
          actions={
            <span className="muted small">
              {term.startDate} – {term.endDate}
            </span>
          }
        >
          <SchoolDays term={term} />
          <h3 className="small muted" style={{ margin: 0 }}>
            {t('terms.breaks')}
          </h3>
          {term.breaks.length === 0 ? (
            <EmptyState>{t('terms.noBreaks')}</EmptyState>
          ) : (
            <div className="settings-list">
              {term.breaks.map((b) => (
                <div key={b.id} className="settings-row">
                  <div className="who">
                    <strong>{b.name}</strong>
                    <span className="muted small">
                      {b.startDate} – {b.endDate}
                    </span>
                  </div>
                  <div className="actions">
                    <Button
                      size="small"
                      onClick={() => remove.mutate({ id: b.id })}
                      aria-label={t('terms.removeBreak', { name: b.name })}
                    >
                      {t('common.delete')}
                    </Button>
                  </div>
                </div>
              ))}
            </div>
          )}
          <AddBreak termId={term.id} />
        </Card>
      ))}
      <Card title={t('terms.addTerm')}>
        <form className="form-grid" onSubmit={submit}>
          <Field
            label={t('terms.name')}
            value={draft.name}
            onChange={(e) => setDraft({ ...draft, name: e.target.value })}
            placeholder="Fall term"
          />
          <Field
            label={t('terms.start')}
            type="date"
            value={draft.startDate}
            onChange={(e) => setDraft({ ...draft, startDate: e.target.value })}
          />
          <Field
            label={t('terms.end')}
            type="date"
            value={draft.endDate}
            onChange={(e) => setDraft({ ...draft, endDate: e.target.value })}
            error={create.error?.message}
          />
          <div className="row" style={{ alignSelf: 'end' }}>
            <Button type="submit" variant="primary">
              {t('terms.addTerm')}
            </Button>
          </div>
        </form>
      </Card>
    </>
  );
}
