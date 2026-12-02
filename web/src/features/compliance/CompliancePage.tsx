import { Fragment, useState } from 'react';
import { Link } from 'react-router';
import { useAiFeatures } from '../../api/ai';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Card, EmptyState, Field, SelectField } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { AiAnswer } from '../../components/ai/AiAnswer';
import { AiPrivacyHint } from '../../components/ai/AiPrivacyHint';
import { CollegePrepBadge } from '../../components/CollegePrepBadge';
import { t } from '../../i18n';
import './compliance.css';
import type { ComplianceStatus, Coverage, Document, Requirement, Windows } from './types';
import { TaskEvidence } from './TaskEvidence';
import { WindowCard } from './WindowCard';

type Filter = 'all' | 'required' | 'optional' | 'recommended';
const FILTERS: Filter[] = ['all', 'required', 'optional', 'recommended'];

function longDate(d: string | null): string {
  if (!d) return '';
  const [y, m, day] = d.split('-').map(Number);
  return new Date(y, m - 1, day).toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' });
}

/** "2026.11.0" → "2026.11". */
const shortVersion = (v: string) => v.split('.').slice(0, 2).join('.');

function host(url: string): string {
  try {
    const h = new URL(url).hostname.replace(/^www\./, '');
    return h.startsWith('tea.') ? 'TEA' : h.split('.')[0].toUpperCase();
  } catch {
    return url;
  }
}

function kindText(r: Requirement): string {
  if (r.kind === 'one_time' && r.tasks.some((x) => x.studentId)) return t('compliance.kindOneTimeStudents');
  if (r.level === 'recommended' && r.kind === 'continuous') return t('compliance.kindContinuousAuto');
  return t(`compliance.kind_${r.kind}`);
}

const TONES = ['brief', 'warm', 'formal'] as const;
type Tone = (typeof TONES)[number];

/** "Write it in my words (AI)" (S338): the pack's own letter re-worded in the tone picked, as a
 * draft in the inbox. Hearth refuses a rewrite that adds a legal requirement the pack doesn't
 * state. Renders nothing unless compliance letters are on. */
function LetterAI({ requirementKey }: { requirementKey: string }) {
  const { isOn } = useAiFeatures();
  const [tone, setTone] = useState<Tone>('brief');
  if (!isOn('compliance_letter')) return null;
  return (
    <div className="row wrap">
      <SelectField label={t('compliance.tone')} value={tone} onChange={(e) => setTone(e.target.value as Tone)}>
        {TONES.map((x) => (
          <option key={x} value={x}>
            {t(`compliance.tone_${x}`)}
          </option>
        ))}
      </SelectField>
      <AiAction feature="compliance_letter" input={{ requirementKey, tone }} label={t('compliance.letterAI')} />
    </div>
  );
}

/** The server's limits. */
const MIN_QUESTION = 3;
const MAX_QUESTION = 500;

/** "Ask (AI)" (S341): a question about the state's rules, answered only from the verified pack
 * (or "That isn't in the pack"), with the pack parts it used and their sources. The answer shows
 * here and waits in the drafts inbox. Renders nothing unless compliance Q&A is on. */
function ComplianceAsk({ state }: { state: string }) {
  const { isOn } = useAiFeatures();
  const [question, setQuestion] = useState('');
  const [draftId, setDraftId] = useState<string | null>(null);
  if (!isOn('compliance_qa')) return null;
  const q = question.trim();
  return (
    <Card title={t('compliance.askTitle', { state })}>
      <div className="stack">
        <Field
          label={t('compliance.askLabel', { state })}
          hint={<AiPrivacyHint text={question} />}
          placeholder={t('compliance.askPlaceholder')}
          value={question}
          maxLength={MAX_QUESTION}
          onChange={(e) => setQuestion(e.target.value)}
        />
        <AiAction
          feature="compliance_qa"
          input={{ question: q }}
          label={t('compliance.askAI')}
          disabled={q.length < MIN_QUESTION}
          onDone={(r) => setDraftId(r.draftIds[0] ?? null)}
        />
        {draftId && <AiAnswer draftId={draftId} />}
      </div>
    </Card>
  );
}

function RequirementCard({
  r,
  students,
  coverage,
  onLetter,
}: {
  r: Requirement;
  students: Student[];
  coverage: Coverage | undefined;
  onLetter: () => void;
}) {
  const name = (id: string | null) => students.find((s) => s.id === id)?.displayName ?? '';
  const gaps = r.subjects.length > 0 ? (coverage?.gaps ?? []) : [];
  const state =
    r.state === 'done'
      ? { text: t('compliance.done'), cls: 'ok' }
      : r.subjects.length > 0 && gaps.length > 0
        ? { text: t(gaps.length === 1 ? 'compliance.gap' : 'compliance.gaps', { n: gaps.length }), cls: 'bad' }
        : r.subjects.length > 0
          ? { text: t('compliance.covered'), cls: 'ok' }
          : r.state === 'open'
            ? { text: t('compliance.toDo'), cls: 'bad' }
            : { text: t('compliance.ongoing'), cls: '' };
  const firstGap = gaps[0] ? coverage?.subjects.find((s) => s.subject === gaps[0].subject)?.label : null;
  const headingId = `req-${r.key}`;
  return (
    <section className="card req-card" aria-labelledby={headingId}>
      <div className="req-top">
        <span className={`chip-level ${r.level}`}>{t(`compliance.level_${r.level}`)}</span>
        <span className="small muted">{kindText(r)}</span>
        <span className={`req-state ${state.cls}`}>{state.text}</span>
      </div>
      <h2 id={headingId}>{r.title}</h2>
      <p className="small muted">{r.body}</p>
      {r.tasks.length > 0 && (
        <div className="task-list">
          {r.tasks.map((x) => (
            <TaskEvidence key={x.id} task={x} label={x.studentId ? name(x.studentId) : t('compliance.household')} />
          ))}
        </div>
      )}
      {r.subjects.length > 0 && coverage && (
        <table className="coverage">
          <thead>
            <tr>
              <th scope="col">{t('compliance.requiredSubject')}</th>
              {students.map((s) => (
                <th key={s.id} scope="col">
                  {t('compliance.coveredBy', { name: s.displayName })}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {coverage.subjects.map((sub) => (
              <tr key={sub.subject}>
                <th scope="row">{sub.label}</th>
                {students.map((s) => {
                  const cover = sub.students.find((x) => x.studentId === s.id);
                  const by = cover?.coveredBy ?? [];
                  const prep = cover?.collegePrep ?? [];
                  return (
                    <td key={s.id} className={by.length ? 'ok' : 'gap'}>
                      {by.length
                        ? by.map((title, i) => (
                            <Fragment key={title}>
                              {i > 0 && ', '}
                              {title}
                              {prep.includes(title) && (
                                <>
                                  {' '}
                                  <CollegePrepBadge />
                                </>
                              )}
                            </Fragment>
                          ))
                        : t('compliance.notMapped')}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {r.template && r.tasks.length > 0 && (
        <button type="button" className="btn" onClick={onLetter}>
          {t('compliance.viewLetter')}
        </button>
      )}
      {r.template && r.tasks.length > 0 && <LetterAI requirementKey={r.key} />}
      {firstGap && (
        <Link className="btn" to="/settings/courses">
          {t('compliance.mapCourse', { subject: firstGap })}
        </Link>
      )}
      <p className="small muted">
        {t('compliance.reqSource', { date: longDate(r.lastVerified) })}{' '}
        {r.sources.map((u, i) => (
          <span key={u}>
            {i > 0 && ' · '}
            <a href={u} target="_blank" rel="noreferrer">
              {host(u)}
            </a>
          </span>
        ))}
      </p>
    </section>
  );
}

/** `/compliance` (Compliance.dc.html). */
export function CompliancePage() {
  const [filter, setFilter] = useState<Filter>('all');
  const status = useCommand<ComplianceStatus>('compliance.status', {});
  const coverage = useCommand<Coverage>('compliance.coverage', {});
  const windows = useCommand<Windows>('program.windows', {});
  const students = useCommand<Student[]>('student.list', {});
  const hasLetter = (status.data?.requirements ?? []).some((r) => r.template && r.tasks.length > 0);
  const letterKey = status.data?.requirements.find((r) => r.template && r.tasks.length > 0)?.key;
  const letter = useCommand<Document>(
    'compliance.generateDocument',
    { requirementKey: letterKey },
    { enabled: hasLetter },
  );
  const s = status.data;
  if (status.error) return <EmptyState>{status.error.message}</EmptyState>;
  if (!s) return <div className="shell-loading">{t('common.loading')}</div>;
  const j = s.jurisdiction;
  const reqs = s.requirements.filter((r) => r.state !== 'window' && (filter === 'all' || r.level === filter));
  const feedFor = (id: string) =>
    s.requirements.find((r) => r.windowFeed && id.startsWith(r.windowFeed))?.windowFeed ?? null;
  const showWindows = filter === 'all' || filter === 'optional';
  const kids = (students.data ?? []).filter((x) => !x.archived);
  const openRequired = s.requirements.filter((r) => r.level === 'required' && r.state === 'open').length;
  return (
    <main className="page compliance-page">
      <header className="page-head">
        <div>
          <span className="overline">
            {t('compliance.packLine', {
              id: j.id,
              version: shortVersion(j.packVersion),
              date: longDate(j.lastVerified),
            })}
          </span>
          <h1>{t('compliance.title', { name: j.name })}</h1>
        </div>
        <div role="group" aria-label={t('compliance.filter')} className="pills">
          {FILTERS.map((f) => (
            <button key={f} type="button" aria-pressed={filter === f} onClick={() => setFilter(f)}>
              {t(`compliance.filter_${f}`)}
            </button>
          ))}
        </div>
      </header>
      <div className={s.compliant ? 'banner ok' : 'banner warn'} role="status">
        <span>
          {s.compliant
            ? `${t('compliance.compliant')} ${j.summary ?? ''}`
            : t(openRequired === 1 ? 'compliance.needsOne' : 'compliance.needsMany', { n: openRequired })}
        </span>
        {j.sources.length > 0 && (
          <span className="small">
            {t('compliance.sources')}{' '}
            {j.sources.map((u, i) => (
              <span key={u}>
                {i > 0 && ' · '}
                <a href={u} target="_blank" rel="noreferrer">
                  {host(u)}
                </a>
              </span>
            ))}
          </span>
        )}
      </div>
      <ComplianceAsk state={j.name} />
      {showWindows &&
        windows.data?.windows.map((w) => (
          <WindowCard key={w.id} w={w} feed={windows.data!.feed} feedId={feedFor(w.id)} />
        ))}
      {showWindows && windows.data && windows.data.windows.length === 0 && (
        <p className="small muted">
          {windows.data.feed.enabled
            ? t('compliance.noWindows')
            : (windows.data.feed.disabledReason ?? t('compliance.noWindows'))}
        </p>
      )}
      <div className="compliance-grid">
        <div className="req-list">
          {reqs.map((r) => (
            <RequirementCard
              key={r.key}
              r={r}
              students={kids}
              coverage={coverage.data}
              onLetter={() => document.getElementById('letter-h')?.scrollIntoView({ behavior: 'smooth' })}
            />
          ))}
        </div>
        {letter.data && (
          <aside className="card letter-card" aria-labelledby="letter-h">
            <h2 id="letter-h">{t('compliance.letterTitle')}</h2>
            <div className="paper">
              {letter.data.markdown.split(/\n{2,}/).map((p, i) => (
                <p key={i}>
                  {p.split('\n').map((line, k) => (
                    <span key={k}>
                      {k > 0 && <br />}
                      {line}
                    </span>
                  ))}
                </p>
              ))}
            </div>
            <div className="row wrap">
              <button type="button" className="btn" disabled title={t('compliance.pdfLater')}>
                {t('compliance.exportPdf')}
              </button>
            </div>
            <p className="small muted">{letter.data.note}</p>
          </aside>
        )}
      </div>
    </main>
  );
}
