import { useState, type FormEvent } from 'react';
import { Link, useParams } from 'react-router';
import { call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Card, EmptyState, Field, useToast } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import { saveFile, type FilePayload } from '../../lib/download';

export interface TranscriptEntry {
  id: string;
  studentId: string;
  courseId: string | null;
  schoolYear: string;
  gradeLabel: string | null;
  title: string;
  finalGrade: string;
  credits: number;
  notes: string;
}

interface Listing {
  currentYear: string;
  entries: TranscriptEntry[];
}

function EntryRow({ e, onSaved }: { e: TranscriptEntry; onSaved: () => void }) {
  const toast = useToast();
  const [grade, setGrade] = useState(e.finalGrade);
  const [credits, setCredits] = useState(String(e.credits));
  const save = async () => {
    if (grade === e.finalGrade && Number(credits) === e.credits) return;
    try {
      await call('transcript.upsert', { ...e, finalGrade: grade, credits: Number(credits) });
      onSaved();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const remove = useMutationCommand('transcript.delete', ['transcript.']);
  return (
    <tr>
      <th scope="row">{e.title}</th>
      <td>
        <input
          aria-label={t('transcript.gradeFor', { course: e.title })}
          value={grade}
          onChange={(x) => setGrade(x.target.value)}
          onBlur={() => void save()}
          size={6}
        />
      </td>
      <td>
        <input
          aria-label={t('transcript.creditsFor', { course: e.title })}
          type="number"
          min={0}
          max={10}
          step={0.25}
          value={credits}
          onChange={(x) => setCredits(x.target.value)}
          onBlur={() => void save()}
          style={{ width: 72 }}
        />
      </td>
      <td>
        <Button size="small" onClick={() => remove.mutate({ id: e.id })}>
          {t('transcript.remove')}
          <span className="visually-hidden">{`: ${e.title} ${e.schoolYear}`}</span>
        </Button>
      </td>
    </tr>
  );
}

/** `/transcript/:studentId`: courses, final grades and credits by school year, and the PDF. */
export function TranscriptPage() {
  const { studentId = '' } = useParams();
  const toast = useToast();
  const students = useCommand<Student[]>('student.list', {});
  const student = students.data?.find((s) => s.id === studentId);
  const q = useCommand<Listing>('transcript.list', { studentId });
  const fill = useMutationCommand('transcript.fill', ['transcript.']);
  const [building, setBuilding] = useState(false);
  const entries = q.data?.entries ?? [];
  const years = [...new Set(entries.map((e) => e.schoolYear))];
  const add = async (ev: FormEvent<HTMLFormElement>) => {
    ev.preventDefault();
    const form = ev.currentTarget;
    const f = new FormData(form);
    try {
      await call('transcript.upsert', {
        studentId,
        schoolYear: f.get('schoolYear'),
        title: f.get('title'),
        finalGrade: f.get('finalGrade'),
        credits: Number(f.get('credits') || 0),
      });
      form.reset();
      await q.refetch();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const build = async () => {
    setBuilding(true);
    try {
      saveFile(await call<FilePayload>('transcript.pdf', { studentId }));
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBuilding(false);
    }
  };
  return (
    <main className="page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">
            <Link to={`/portfolio/${studentId}`}>{t('transcript.eyebrow')}</Link>
          </span>
          <h1>{t('transcript.title', { name: student?.displayName ?? '' })}</h1>
        </div>
        <div className="row">
          <Button onClick={() => fill.mutate({ studentId })}>
            {t('transcript.fill', { year: q.data?.currentYear ?? '' })}
          </Button>
          <Button variant="primary" disabled={building} onClick={() => void build()}>
            {building ? t('portfolio.building') : t('transcript.buildPdf')}
          </Button>
          {studentId && q.data && (
            <AiAction
              key={`${studentId}:${q.data.currentYear}`}
              feature="course_descriptions"
              input={{ studentId, schoolYear: q.data.currentYear }}
              label={t('transcript.descriptionsAI')}
              size="normal"
            />
          )}
        </div>
      </header>
      <p className="muted small">{t('transcript.body')}</p>
      {q.data && entries.length === 0 && <EmptyState>{t('transcript.none')}</EmptyState>}
      {years.map((y) => {
        const these = entries.filter((e) => e.schoolYear === y);
        const total = these.reduce((n, e) => n + e.credits, 0);
        return (
          <Card key={y} title={these[0]?.gradeLabel ? `${y} · ${these[0].gradeLabel}` : y}>
            <div className="table-wrap" tabIndex={0} role="region" aria-label={t('transcript.yearTable', { year: y })}>
              <table>
                <thead>
                  <tr>
                    <th scope="col">{t('transcript.course')}</th>
                    <th scope="col">{t('transcript.finalGrade')}</th>
                    <th scope="col">{t('transcript.credits')}</th>
                    <th scope="col">
                      <span className="visually-hidden">{t('assessments.actions')}</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {these.map((e) => (
                    <EntryRow key={`${e.id}-${e.finalGrade}-${e.credits}`} e={e} onSaved={() => void q.refetch()} />
                  ))}
                </tbody>
              </table>
            </div>
            <p className="small muted">{t('transcript.yearTotal', { credits: total })}</p>
          </Card>
        );
      })}
      <Card title={t('transcript.addTitle')}>
        <form className="row wrap" onSubmit={add}>
          <Field label={t('transcript.schoolYear')} name="schoolYear" defaultValue={q.data?.currentYear} required />
          <Field label={t('transcript.course')} name="title" required />
          <Field label={t('transcript.finalGrade')} name="finalGrade" />
          <Field label={t('transcript.credits')} name="credits" type="number" min={0} max={10} step={0.25} />
          <Button type="submit">{t('transcript.add')}</Button>
        </form>
      </Card>
    </main>
  );
}
