import { PluginSlot } from '../plugins/ui/PluginSlot';
import { useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import { attachmentUrl, call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Avatar, Button, Card, EmptyState, useToast } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import { shortDate } from '../../lib/time';
import { saveFile, type FilePayload } from '../../lib/download';
import './portfolio.css';

interface Item {
  id: string;
  onDate: string;
  sourceType: 'submission' | 'attachment' | 'note';
  sourceId: string;
  caption: string | null;
  subjectName: string | null;
  mime: string | null;
  termId: string | null;
}

interface Term {
  id: string;
  name: string;
  startDate: string;
  endDate: string;
}

interface Nudge {
  studentId: string;
  subjectName: string;
  count: number;
  suggest: number;
}

/** A star toggle for a submission or photo (used on the review page). */
export function StarButton({
  studentId,
  sourceType,
  sourceId,
  context,
}: {
  studentId: string;
  sourceType: 'submission' | 'attachment';
  sourceId: string;
  /** Read by screen readers after the button text, e.g. the photo name. */
  context?: string;
}) {
  const toast = useToast();
  const [starred, setStarred] = useState(false);
  return (
    <Button
      size="small"
      aria-pressed={starred}
      disabled={starred}
      onClick={async () => {
        try {
          await call('portfolio.star', { studentId, sourceType, sourceId });
          setStarred(true);
          toast.show(t('portfolio.starred'));
        } catch (err) {
          toast.show((err as ApiError).message, { tone: 'error' });
        }
      }}
    >
      <span aria-hidden="true">{starred ? '★ ' : '☆ '}</span>
      {starred ? t('portfolio.inPortfolio') : t('portfolio.star')}
      {context && (
        <>
          {' '}
          <span className="visually-hidden">{context}</span>
        </>
      )}
    </Button>
  );
}

/** Progress charts the PDF can include. */
const PDF_CHARTS = ['A1', 'A2', 'B2', 'C1', 'D1'];

/** `/portfolio/:studentId`: starred samples by term, thin-subject nudges, and the PDF. */
export function PortfolioPage() {
  const { studentId = '' } = useParams();
  const navigate = useNavigate();
  const toast = useToast();
  const students = useCommand<Student[]>('student.list', {});
  const terms = useCommand<Term[]>('term.list', {});
  const [termId, setTermId] = useState('');
  const [grades, setGrades] = useState(false);
  // Progress charts to add to the PDF (PROGRESS_ANALYTICS §3: "inclusion in the portfolio PDF on request").
  const [charts, setCharts] = useState<string[]>([]);
  const [building, setBuilding] = useState(false);
  const items = useCommand<Item[]>('portfolio.list', { studentId, ...(termId ? { termId } : {}) });
  const nudges = useCommand<Nudge[]>('portfolio.nudges', {});
  const unstar = useMutationCommand('portfolio.unstar', ['portfolio.']);
  const student = students.data?.find((s) => s.id === studentId);
  const mine = (nudges.data ?? []).filter((n) => n.studentId === studentId);
  // "Caption samples (AI)" only when some turned-in work has no caption yet (a note's caption is
  // the note, and photos alone give the AI nothing to describe).
  const uncaptioned = (items.data ?? []).some((p) => p.sourceType === 'submission' && !p.caption?.trim());
  const build = async () => {
    setBuilding(true);
    try {
      saveFile(
        await call<FilePayload>('portfolio.buildPdf', {
          studentId,
          includeGrades: grades,
          ...(charts.length ? { progress: charts } : {}),
          ...(termId ? { termId } : {}),
        }),
      );
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBuilding(false);
    }
  };
  return (
    <main className="page portfolio-page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">{t('portfolio.eyebrow')}</span>
          <h1>{student ? t('portfolio.title', { name: student.displayName }) : t('portfolio.titlePlain')}</h1>
        </div>
        <div className="row wrap">
          {(students.data ?? []).map((s) => (
            <button
              key={s.id}
              type="button"
              className="pill-toggle"
              aria-pressed={s.id === studentId}
              onClick={() => navigate(`/portfolio/${s.id}`)}
            >
              <Avatar name={s.displayName} color={s.color} size={22} /> {s.displayName}
            </button>
          ))}
        </div>
      </header>
      <div className="row wrap portfolio-tools">
        <label className="field-inline">
          {t('portfolio.term')}
          <select className="input" value={termId} onChange={(e) => setTermId(e.target.value)}>
            <option value="">{t('portfolio.allTerms')}</option>
            {(terms.data ?? []).map((x) => (
              <option key={x.id} value={x.id}>
                {x.name}
              </option>
            ))}
          </select>
        </label>
        <label className="row">
          <input type="checkbox" checked={grades} onChange={(e) => setGrades(e.target.checked)} />
          {t('portfolio.includeGrades')}
        </label>
        <details className="pdf-charts">
          <summary>{t('portfolio.addCharts')}</summary>
          {PDF_CHARTS.map((c) => (
            <label key={c} className="row">
              <input
                type="checkbox"
                checked={charts.includes(c)}
                onChange={(e) => setCharts((x) => (e.target.checked ? [...x, c] : x.filter((y) => y !== c)))}
              />
              {t(`portfolio.chart_${c}`)}
            </label>
          ))}
        </details>
        <Button variant="primary" disabled={building || !studentId} onClick={() => void build()}>
          {building ? t('portfolio.building') : t('portfolio.buildPdf')}
        </Button>
        <Link className="btn" to={`/transcript/${studentId}`}>
          {t('transcript.link')}
        </Link>
        {studentId && uncaptioned && (
          <AiAction
            key={`captions:${studentId}:${termId}`}
            feature="portfolio_narrative"
            input={{ studentId, mode: 'captions', ...(termId ? { termId } : {}) }}
            label={t('portfolio.captionsAI')}
            size="normal"
          />
        )}
        {studentId && (
          <AiAction
            key={`narrative:${studentId}:${termId}`}
            feature="portfolio_narrative"
            input={{ studentId, mode: 'narrative', ...(termId ? { termId } : {}) }}
            label={t('portfolio.narrativeAI')}
            size="normal"
          />
        )}
      </div>
      {mine.length > 0 && (
        <Card title={t('portfolio.thin')}>
          <ul className="plain-list">
            {mine.map((n) => (
              <li key={n.subjectName}>
                {t('portfolio.nudge', { subject: n.subjectName, count: n.count, suggest: n.suggest })}
              </li>
            ))}
          </ul>
        </Card>
      )}
      {items.data && items.data.length === 0 && <EmptyState>{t('portfolio.empty')}</EmptyState>}
      <ul className="portfolio-grid">
        {(items.data ?? []).map((p) => (
          <li key={p.id}>
            {p.sourceType === 'attachment' && p.mime?.startsWith('image/') && (
              <img src={attachmentUrl(p.sourceId)} alt={p.caption ?? t('student.photo')} />
            )}
            {p.sourceType === 'submission' && (
              <Link to={`/review/${p.sourceId}`} className="small">
                {t('portfolio.openWork')}
              </Link>
            )}
            {/* A caption is never translated (S355): a note's, and a photo's from Quick capture, is the
                note itself. Only the default label is. */}
            <strong data-sensitive={p.caption ? '' : undefined}>{p.caption ?? t('sportfolio.sample')}</strong>
            <span className="small muted">{[p.subjectName, shortDate(p.onDate)].filter(Boolean).join(' · ')}</span>
            <Button
              size="small"
              aria-label={t('portfolio.removeLabel', { name: p.caption ?? t('sportfolio.sample') })}
              onClick={() => unstar.mutate({ id: p.id })}
            >
              {t('portfolio.remove')}
            </Button>
          </li>
        ))}
      </ul>
      {studentId && <PluginSlot slot="student_tab" params={{ student_id: studentId }} />}
    </main>
  );
}
