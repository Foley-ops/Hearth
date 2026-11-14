import { useState, type FormEvent } from 'react';
import { useMutationCommand } from '../../api/hooks';
import { Button, Dialog, Field, SelectField } from '../../components';
import { t } from '../../i18n';
import type { Assignment, Rubric } from './types';

// The limits `rubric.save` checks (core grading/rubrics.rs); the server stays the authority.
const MAX_CRITERIA = 10;
const MIN_LEVELS = 2;
const MAX_LEVELS = 5;

type LevelDraft = { label: string; points: string; descriptor: string };
type CriterionDraft = { label: string; levels: LevelDraft[] };

/** Four levels, best first, prefilled 4-3-2-1 the way an AI rubric's points are set (ADR-128). */
function blankCriterion(): CriterionDraft {
  return { label: '', levels: [4, 3, 2, 1].map((p) => ({ label: '', points: String(p), descriptor: '' })) };
}

/** A server field path this form shows next to its own input (the rest show under the form). */
const FIELD_PATH = /^(title|criteria\[\d+\]\.(label|levels\[\d+\]\.(label|points|descriptor)))$/;

/**
 * Write a reusable rubric by hand (guardians; S345 drift fix), so rubrics work with AI off. It
 * calls `rubric.save`, the same command an accepted AI rubric draft calls, and can attach the new
 * rubric to one of the course's assignments in the same save.
 */
export function RubricEditor({ assignments, onClose }: { assignments: Assignment[]; onClose: () => void }) {
  const save = useMutationCommand<Rubric>('rubric.save', ['rubric.', 'gradebook.', 'assignment.']);
  const [title, setTitle] = useState('');
  const [criteria, setCriteria] = useState<CriterionDraft[]>([blankCriterion()]);
  const [assignmentId, setAssignmentId] = useState('');

  const field = save.error?.details?.field;
  const errorAt = (path: string) => (field === path ? save.error?.message : undefined);
  const general = save.error && !(typeof field === 'string' && FIELD_PATH.test(field)) ? save.error.message : null;

  const setCriterion = (i: number, c: CriterionDraft) => setCriteria(criteria.map((x, k) => (k === i ? c : x)));
  const setLevel = (i: number, j: number, l: Partial<LevelDraft>) =>
    setCriterion(i, {
      ...criteria[i],
      levels: criteria[i].levels.map((x, k) => (k === j ? { ...x, ...l } : x)),
    });

  const submit = (e: FormEvent) => {
    e.preventDefault();
    save.mutate(
      {
        title,
        criteria: criteria.map((c) => ({
          label: c.label,
          levels: c.levels.map((l) => ({
            label: l.label,
            // A blank box is sent as -1 so `rubric.save` refuses it at that field, never reads it as 0.
            points: l.points === '' ? -1 : Math.trunc(Number(l.points)),
            descriptor: l.descriptor,
          })),
        })),
        ...(assignmentId ? { assignmentId } : {}),
      },
      { onSuccess: onClose },
    );
  };

  return (
    <Dialog open title={t('gradebook.newRubric')} onClose={onClose}>
      <form className="auth-form rubric-editor" onSubmit={submit}>
        <Field
          label={t('gradebook.rubricTitle')}
          value={title}
          maxLength={120}
          error={errorAt('title')}
          onChange={(e) => setTitle(e.target.value)}
        />
        {criteria.map((c, i) => (
          <fieldset key={i} className="fieldset rubric-criterion">
            <legend>{t('gradebook.criterionN', { n: i + 1 })}</legend>
            <Field
              label={t('gradebook.criterionLabel', { n: i + 1 })}
              value={c.label}
              maxLength={80}
              error={errorAt(`criteria[${i}].label`)}
              onChange={(e) => setCriterion(i, { ...c, label: e.target.value })}
            />
            <p className="muted small">{t('gradebook.levelsHint')}</p>
            {c.levels.map((l, j) => {
              const at = `criteria[${i}].levels[${j}]`;
              const n = { c: i + 1, n: j + 1 };
              return (
                <div key={j} className="rubric-level">
                  <div className="form-grid">
                    <Field
                      label={t('gradebook.levelLabel', n)}
                      value={l.label}
                      maxLength={80}
                      error={errorAt(`${at}.label`)}
                      onChange={(e) => setLevel(i, j, { label: e.target.value })}
                    />
                    <Field
                      label={t('gradebook.levelPoints', n)}
                      type="number"
                      min={0}
                      step={1}
                      value={l.points}
                      error={errorAt(`${at}.points`)}
                      onChange={(e) => setLevel(i, j, { points: e.target.value })}
                    />
                  </div>
                  <Field
                    label={t('gradebook.levelDescriptor', n)}
                    value={l.descriptor}
                    maxLength={400}
                    error={errorAt(`${at}.descriptor`)}
                    onChange={(e) => setLevel(i, j, { descriptor: e.target.value })}
                  />
                </div>
              );
            })}
            <div className="row wrap">
              <Button
                size="small"
                disabled={c.levels.length >= MAX_LEVELS}
                onClick={() => {
                  const last = Number(c.levels[c.levels.length - 1]?.points) || 0;
                  setCriterion(i, {
                    ...c,
                    levels: [...c.levels, { label: '', points: String(Math.max(0, last - 1)), descriptor: '' }],
                  });
                }}
              >
                {t('gradebook.addLevel')}
              </Button>
              <Button
                size="small"
                disabled={c.levels.length <= MIN_LEVELS}
                onClick={() => setCriterion(i, { ...c, levels: c.levels.slice(0, -1) })}
              >
                {t('gradebook.removeLevel')}
              </Button>
              {criteria.length > 1 && (
                <Button size="small" onClick={() => setCriteria(criteria.filter((_, k) => k !== i))}>
                  {t('gradebook.removeCriterion', { n: i + 1 })}
                </Button>
              )}
            </div>
          </fieldset>
        ))}
        <div className="row">
          <Button
            size="small"
            disabled={criteria.length >= MAX_CRITERIA}
            onClick={() => setCriteria([...criteria, blankCriterion()])}
          >
            {t('gradebook.addCriterion')}
          </Button>
        </div>
        {assignments.length > 0 && (
          <SelectField
            label={t('gradebook.attachTo')}
            value={assignmentId}
            onChange={(e) => setAssignmentId(e.target.value)}
          >
            <option value="">{t('gradebook.dontAttach')}</option>
            {assignments.map((a) => (
              <option key={a.id} value={a.id}>
                {a.title}
              </option>
            ))}
          </SelectField>
        )}
        {general && (
          <p className="error" role="alert">
            {general}
          </p>
        )}
        <div className="dialog-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary" disabled={save.isPending}>
            {t('gradebook.saveRubric')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
