import { useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router';
import { call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Card, EmptyState, Field, studentColors, useToast } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import { fileToBase64 } from '../../lib/download';
import { shortDate } from '../../lib/time';
import { ChecksCard } from './Checks';
import './assessments.css';

export interface ExternalResult {
  id: string;
  studentId: string;
  testName: string;
  subject: string | null;
  takenOn: string;
  scaleScore: number | null;
  percentile: number | null;
  notes: string;
  attachments: number;
}

const W = 560;
const H = 180;
const PAD = 32;

/** Scale score over time, one line per test and subject. The results table holds the same data as text. */
export function ProgressChart({ results, color }: { results: ExternalResult[]; color: string }) {
  const pts = results.filter((r) => r.scaleScore != null);
  if (pts.length === 0) return <EmptyState>{t('assessments.noScores')}</EmptyState>;
  const series = new Map<string, ExternalResult[]>();
  for (const r of pts) {
    const key = [r.testName, r.subject].filter(Boolean).join(' · ');
    series.set(key, [...(series.get(key) ?? []), r]);
  }
  const days = pts.map((r) => Date.parse(r.takenOn));
  const scores = pts.map((r) => r.scaleScore as number);
  const [d0, d1] = [Math.min(...days), Math.max(...days)];
  const [s0, s1] = [Math.min(...scores), Math.max(...scores)];
  const x = (d: number) => (d1 === d0 ? W / 2 : PAD + ((d - d0) / (d1 - d0)) * (W - 2 * PAD));
  const y = (s: number) => (s1 === s0 ? H / 2 : H - PAD + 8 - ((s - s0) / (s1 - s0)) * (H - 2 * PAD));
  const dashes = ['', '6 4', '2 3', '10 3 2 3'];
  return (
    <figure className="progress-chart">
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={t('assessments.chartLabel', { n: pts.length })}>
        <line x1={PAD} y1={H - PAD + 8} x2={W - PAD} y2={H - PAD + 8} className="axis" />
        <text x={4} y={y(s1) + 4} className="tick">
          {s1}
        </text>
        {s1 !== s0 && (
          <text x={4} y={y(s0) + 4} className="tick">
            {s0}
          </text>
        )}
        {[...series.entries()].map(([key, rs], i) => (
          <g key={key}>
            <polyline
              fill="none"
              stroke={color}
              strokeWidth={2}
              strokeDasharray={dashes[i % dashes.length]}
              points={rs.map((r) => `${x(Date.parse(r.takenOn))},${y(r.scaleScore as number)}`).join(' ')}
            />
            {rs.map((r) => (
              <circle key={r.id} cx={x(Date.parse(r.takenOn))} cy={y(r.scaleScore as number)} r={4} fill={color} />
            ))}
          </g>
        ))}
      </svg>
      <figcaption className="row wrap small muted">
        {[...series.keys()].map((k, i) => (
          <span key={k} className="legend">
            <svg width="28" height="8" aria-hidden="true">
              <line x1="0" y1="4" x2="28" y2="4" stroke={color} strokeWidth={2} strokeDasharray={dashes[i % 4]} />
            </svg>
            {k}
          </span>
        ))}
      </figcaption>
    </figure>
  );
}

function RecordForm({ studentId, onSaved }: { studentId: string; onSaved: () => void }) {
  const toast = useToast();
  const [error, setError] = useState<ApiError | null>(null);
  const [busy, setBusy] = useState(false);
  const submit = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const form = e.currentTarget;
    const f = new FormData(form);
    const num = (k: string) => (String(f.get(k) ?? '').trim() === '' ? null : Number(f.get(k)));
    setBusy(true);
    setError(null);
    try {
      const r = await call<ExternalResult>('result.create', {
        studentId,
        testName: f.get('testName'),
        subject: f.get('subject'),
        takenOn: f.get('takenOn'),
        scaleScore: num('scaleScore'),
        percentile: num('percentile'),
      });
      const file = f.get('report');
      if (file instanceof File && file.size > 0) {
        await call('attachment.upload', {
          ownerType: 'external_result',
          ownerId: r.id,
          dataBase64: await fileToBase64(file),
          mime: file.type || null,
          name: file.name,
        });
      }
      form.reset();
      toast.show(t('assessments.saved'));
      onSaved();
    } catch (err) {
      setError(err as ApiError);
    } finally {
      setBusy(false);
    }
  };
  return (
    <form className="record-form" onSubmit={submit}>
      <Field label={t('assessments.testName')} name="testName" required />
      <Field label={t('assessments.subject')} name="subject" />
      <Field label={t('assessments.takenOn')} name="takenOn" type="date" required />
      <Field label={t('assessments.scaleScore')} name="scaleScore" type="number" step="any" min={0} />
      <Field label={t('assessments.percentile')} name="percentile" type="number" min={1} max={99} />
      <Field label={t('assessments.report')} name="report" type="file" accept="application/pdf,image/*" />
      {error && (
        <p className="error" role="alert">
          {error.message}
        </p>
      )}
      <Button variant="primary" type="submit" disabled={busy}>
        {t('assessments.record')}
      </Button>
    </form>
  );
}

/** `/assessments`: external test results and the progress chart, per student. */
export function AssessmentsPage() {
  const [params, setParams] = useSearchParams();
  const students = useCommand<Student[]>('student.list', {});
  const list = students.data ?? [];
  const student = list.find((s) => s.id === params.get('student')) ?? list[0];
  const results = useCommand<ExternalResult[]>('result.list', { studentId: student?.id ?? '' }, { enabled: !!student });
  const remove = useMutationCommand('result.delete', ['result.']);
  const color = student ? studentColors(student.color).ink : 'currentColor';
  return (
    <main className="page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">
            <Link to="/gradebook">{t('nav.gradebook')}</Link>
          </span>
          <h1>{t('assessments.title')}</h1>
        </div>
        <div className="row" role="group" aria-label={t('gradebook.student')}>
          {list.map((s) => (
            <button
              key={s.id}
              type="button"
              className="student-pill"
              aria-pressed={s.id === student?.id}
              onClick={() => setParams({ student: s.id })}
            >
              {s.displayName}
            </button>
          ))}
        </div>
      </header>
      {student && (
        <div className="assessments-layout">
          <Card title={t('assessments.progress', { name: student.displayName })}>
            <ProgressChart results={results.data ?? []} color={color} />
          </Card>
          <Card title={t('assessments.recordTitle')}>
            <RecordForm key={student.id} studentId={student.id} onSaved={() => void results.refetch()} />
          </Card>
          <ChecksCard student={student} />
          <Card title={t('assessments.resultsTitle')} className="results-card">
            {results.data && results.data.length === 0 ? (
              <EmptyState>{t('assessments.none')}</EmptyState>
            ) : (
              <div className="table-wrap" tabIndex={0} role="region" aria-label={t('assessments.resultsTable')}>
                <table>
                  <thead>
                    <tr>
                      <th scope="col">{t('assessments.takenOn')}</th>
                      <th scope="col">{t('assessments.testName')}</th>
                      <th scope="col">{t('assessments.scaleScore')}</th>
                      <th scope="col">{t('assessments.percentile')}</th>
                      <th scope="col">{t('assessments.report')}</th>
                      <th scope="col">
                        <span className="visually-hidden">{t('assessments.actions')}</span>
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    {[...(results.data ?? [])].reverse().map((r) => (
                      <tr key={r.id}>
                        <td>{shortDate(r.takenOn)}</td>
                        <td>{[r.testName, r.subject].filter(Boolean).join(' · ')}</td>
                        <td>{r.scaleScore ?? '—'}</td>
                        <td>{r.percentile ?? '—'}</td>
                        <td>{r.attachments > 0 ? t('assessments.attached', { n: r.attachments }) : '—'}</td>
                        <td>
                          <Button size="small" onClick={() => remove.mutate({ id: r.id })}>
                            {t('assessments.delete')}{' '}
                            <span className="visually-hidden">{`${r.testName} ${r.takenOn}`}</span>
                          </Button>
                          {(r.scaleScore != null || r.percentile != null) && (
                            <AiAction
                              feature="placement_explainer"
                              input={{ resultId: r.id }}
                              label={t('assessments.explainResultAI')}
                            />
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </Card>
        </div>
      )}
    </main>
  );
}
