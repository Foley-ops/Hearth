import { useEffect, useMemo, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Card, Checkbox, Pill, studentColors } from '../../components';
import { t } from '../../i18n';
import { shortDate } from '../../lib/time';
import { chapterStates } from '../books/TextbooksTab';
import type { StructureNode, Textbook } from '../books/types';
import '../gradebook/gradebook.css';
import './builder.css';
import { AnswerKeyGrid } from './AnswerKeyGrid';

export interface TemplateDef {
  key: string;
  name: string;
  applies_to: string[];
  steps: { id: string; label: string; default: boolean; generates_items?: boolean }[];
  range: { type: string; label_pattern: string } | null;
  answer_modes: string[];
  default_answer_mode: string;
  default_grading_mode: string;
}

interface Draft {
  structureNodeId: string;
  title: string;
  steps: { id: string; label: string }[];
  items: { label: string; answerMode: string }[];
  range: { from: number; to: number } | null;
  answerMode: string;
  gradingMode: string;
}

const ANSWER_LABEL: Record<string, string> = {
  answer_photo: 'Final answer + photo of work',
  answer: 'Final answer only',
  photo: 'Photo of work',
  typed: 'Typed work',
  checkoff: 'Tell me (parent checks off)',
  audio: 'Audio narration',
};
const PAGES_LABEL: Record<string, string> = { photo: 'Photo of pages', typed: 'Typed answers' };
const GRADE_LABEL: Record<string, string> = {
  auto: 'Auto-check against my key',
  parent: 'I grade it',
  self: 'Self-check, I review',
};
const DAYS: [string, string][] = [
  ['MO', 'Mon'],
  ['TU', 'Tue'],
  ['WE', 'Wed'],
  ['TH', 'Thu'],
  ['FR', 'Fri'],
];

export function answerLabel(tpl: TemplateDef | undefined, mode: string): string {
  return (tpl?.range?.type === 'pages' ? PAGES_LABEL[mode] : undefined) ?? ANSWER_LABEL[mode] ?? mode;
}

/** Units of the current chapter (or chapters for chapter-level templates) with their state. */
function unitsOf(tree: StructureNode[], tpl: TemplateDef | undefined) {
  const chapters = chapterStates(tree);
  const current = chapters.find((c) => c.state === 'current') ?? chapters[chapters.length - 1];
  if (!current) return { chapter: null, units: [] as StructureNode[] };
  if (tpl && !tpl.applies_to.includes('section') && tpl.applies_to.includes('chapter')) {
    return { chapter: null, units: chapters.map((c) => c.node) };
  }
  const kids = current.node.children.filter((k) => tpl?.applies_to.includes(k.kind) ?? k.kind === 'section');
  return { chapter: current.node, units: kids.length ? kids : [current.node] };
}

function subjectWord(course: string | null): string {
  return (course ?? '').replace(/\s*\d+\s*$/, '').trim() || 'lesson';
}

export function BuilderPage() {
  const { id = '' } = useParams();
  const navigate = useNavigate();
  const textbooks = useCommand<Textbook[]>('textbook.list', {});
  const students = useCommand<Student[]>('student.list', {});
  const templates = useCommand<TemplateDef[]>('template.list', {});
  const tree = useCommand<StructureNode[]>('structure.get', { textbookId: id });
  const tb = textbooks.data?.find((x) => x.id === id);
  const student = students.data?.find((s) => s.id === tb?.studentId);
  const sc = studentColors(student?.color ?? 'blue');
  const [templateKey, setTemplateKey] = useState<string | null>(null);
  const defaultTemplate = useMemo(() => {
    const hasSections = JSON.stringify(tree.data ?? []).includes('"kind":"section"');
    return hasSections ? 'aops-section' : 'beast-academy-lesson';
  }, [tree.data]);
  const tpl = templates.data?.find((x) => x.key === (templateKey ?? defaultTemplate));
  const { chapter, units } = unitsOf(tree.data ?? [], tpl);
  const [startId, setStartId] = useState<string | null>(null);
  const remaining = units.filter((u) => u.status !== 'done');
  const startIdx = Math.max(
    0,
    remaining.findIndex((u) => u.id === startId),
  );
  const batch = remaining.slice(startIdx);
  const first = batch[0];
  const [stepsOff, setStepsOff] = useState<string[]>([]);
  const [range, setRange] = useState<{ from: number; to: number } | null>(null);
  const [answerMode, setAnswerMode] = useState<string | null>(null);
  const [gradingMode, setGradingMode] = useState<string | null>(null);
  const [days, setDays] = useState(['MO', 'TU', 'WE', 'TH']);
  const [startDate, setStartDate] = useState(() => new Date().toISOString().slice(0, 10));
  const [generated, setGenerated] = useState<number | null>(null);
  useEffect(() => {
    setStepsOff([]);
    setRange(null);
    setAnswerMode(null);
    setGradingMode(null);
    setGenerated(null);
  }, [templateKey, id, startId]);

  const stepsEnabled = (tpl?.steps ?? []).filter((s) => s.generates_items || !stepsOff.includes(s.id)).map((s) => s.id);
  const base = {
    textbookId: id,
    templateKey: tpl?.key,
    stepsEnabled,
    answerMode: answerMode ?? tpl?.default_answer_mode,
    gradingMode: gradingMode ?? tpl?.default_grading_mode,
  };
  const preview = useCommand<Draft[]>(
    'assignment.generatePreview',
    { ...base, nodeIds: first ? [first.id] : [], range },
    { enabled: !!tpl && !!first, placeholderData: (p) => p, retry: false },
  );
  const draft = preview.data?.[0];
  const shownRange = range ?? draft?.range ?? null;
  const commit = useMutationCommand<{ assignments: unknown[] }>('assignment.generateCommit', [
    'schedule.',
    'assignment.',
    'structure.',
    'textbook.',
    'today.',
  ]);
  const inUse = (textbooks.data ?? []).filter((x) => x.status === 'in_use');
  const unitWord = tpl?.applies_to.includes('section') ? t('builder.section') : t('builder.lessonStep');
  const weeks = days.length ? Math.ceil(batch.length / days.length) : 0;
  const mode = answerMode ?? tpl?.default_answer_mode ?? '';
  const grade = gradingMode ?? tpl?.default_grading_mode ?? 'parent';
  const shown = draft?.items.slice(0, 5) ?? [];
  const showAnswer = mode === 'answer_photo' || mode === 'answer' || (tpl?.range?.type === 'pages' && mode === 'typed');
  const showPhoto = mode === 'answer_photo' || mode === 'photo';

  return (
    <main className="page">
      <header className="page-header">
        <div className="titles">
          <Link to="/books" className="eyebrow">
            {t('builder.back')}
          </Link>
          <h1>{t('builder.title')}</h1>
        </div>
        <div className="row" role="group" aria-label={t('builder.textbook')}>
          {inUse.map((x) => {
            const st = students.data?.find((s) => s.id === x.studentId);
            const on = x.id === id;
            const c = studentColors(st?.color ?? 'blue');
            return (
              <button
                key={x.id}
                type="button"
                className="student-pill"
                aria-pressed={on}
                onClick={() => navigate(`/books/textbooks/${x.id}/builder`)}
                style={
                  on ? { background: c.ink, color: 'var(--color-on-primary)', borderColor: c.ink } : { color: c.ink }
                }
              >
                {x.book.title} · {st?.displayName}
              </button>
            );
          })}
        </div>
      </header>
      <div className="row template-row" role="group" aria-label={t('builder.template')}>
        <span className="overline">{t('builder.template')}</span>
        {(templates.data ?? []).map((x) => (
          <button
            key={x.key}
            type="button"
            className="chip-btn"
            aria-pressed={x.key === tpl?.key}
            onClick={() => setTemplateKey(x.key)}
          >
            {x.name}
          </button>
        ))}
      </div>
      <div className="builder-cols">
        <Card
          title={
            chapter
              ? `${t('books.chapter')} ${chapter.number ?? ''}${chapter.title ? ` · ${chapter.title}` : ''}`
              : (tb?.book.title ?? '')
          }
          className="struct-panel"
        >
          <span className="muted small">{t('builder.structNote')}</span>
          {units.map((u) => {
            const st = u.status === 'done' ? 'done' : u.id === first?.id ? 'building' : 'next';
            return (
              <button
                key={u.id}
                type="button"
                className={`unit unit-${st}`}
                onClick={() => u.status !== 'done' && setStartId(u.id)}
                disabled={u.status === 'done'}
                style={st === 'building' ? { background: sc.tint, borderColor: sc.solid, color: sc.ink } : undefined}
              >
                <span>{u.number ?? u.title ?? t('structure.kind_' + u.kind)}</span>
                <span className="small">{t(`builder.unit_${st}`)}</span>
              </button>
            );
          })}
          {units.length === 0 && (
            <p className="muted small">
              {t('books.noStructure')} <Link to={`/books/textbooks/${id}/structure`}>{t('books.enterStructure')}</Link>
            </p>
          )}
        </Card>
        <Card
          title={
            first && tpl ? t('builder.formTitle', { unit: draft?.title ?? '', template: tpl.name }) : t('builder.pick')
          }
          className="form-panel"
        >
          {tpl && (
            <>
              <fieldset className="fieldset">
                <legend>{t('builder.steps')}</legend>
                {tpl.steps
                  .filter((s) => !s.generates_items)
                  .map((s) => (
                    <Checkbox
                      key={s.id}
                      label={(draft?.steps.find((x) => x.id === s.id)?.label ?? s.label).replace(/\{\{[^}]+\}\}/g, '…')}
                      checked={!stepsOff.includes(s.id)}
                      onChange={(e) =>
                        setStepsOff((xs) => (e.target.checked ? xs.filter((x) => x !== s.id) : [...xs, s.id]))
                      }
                    />
                  ))}
              </fieldset>
              {tpl.range && (
                <div className="range-box">
                  <div className="field">
                    <label htmlFor="rng-from">
                      {t(`builder.range_${tpl.range.type}`, { n: first?.number ?? '' })} {t('builder.from')}
                    </label>
                    <input
                      id="rng-from"
                      className="input"
                      type="number"
                      min={1}
                      value={shownRange?.from ?? ''}
                      onChange={(e) =>
                        setRange({ from: Number(e.target.value), to: shownRange?.to ?? Number(e.target.value) })
                      }
                    />
                  </div>
                  <div className="field">
                    <label htmlFor="rng-to">{t('builder.to')}</label>
                    <input
                      id="rng-to"
                      className="input"
                      type="number"
                      min={1}
                      value={shownRange?.to ?? ''}
                      onChange={(e) => setRange({ from: shownRange?.from ?? 1, to: Number(e.target.value) })}
                    />
                  </div>
                  <span className="muted small">{t(`builder.rangeHint_${tpl.range.type}`)}</span>
                </div>
              )}
              {preview.error && (
                <p className="error" role="alert">
                  {preview.error.message}
                </p>
              )}
              <fieldset className="fieldset">
                <legend>{t('builder.answers')}</legend>
                <div className="row">
                  {tpl.answer_modes.map((m) => (
                    <button
                      key={m}
                      type="button"
                      className="chip-btn"
                      aria-pressed={m === mode}
                      onClick={() => setAnswerMode(m)}
                    >
                      {answerLabel(tpl, m)}
                    </button>
                  ))}
                </div>
              </fieldset>
              <fieldset className="fieldset">
                <legend>{t('builder.grading')}</legend>
                <div className="row">
                  {['auto', 'parent', 'self'].map((g) => (
                    <button
                      key={g}
                      type="button"
                      className="chip-btn"
                      aria-pressed={g === grade}
                      onClick={() => setGradingMode(g)}
                    >
                      {GRADE_LABEL[g]}
                    </button>
                  ))}
                </div>
                <span className="muted small">{t(`builder.gradeNote_${grade}`)}</span>
              </fieldset>
              <div className="fieldset">
                <span className="legend-like">{t('builder.pace')}</span>
                <div className="row" role="group" aria-label={t('builder.schoolDays')}>
                  {DAYS.map(([code, label]) => (
                    <button
                      key={code}
                      type="button"
                      className="chip-btn"
                      aria-pressed={days.includes(code)}
                      onClick={() =>
                        setDays((ds) => (ds.includes(code) ? ds.filter((d) => d !== code) : [...ds, code]))
                      }
                    >
                      {label}
                    </button>
                  ))}
                </div>
                <div className="field" style={{ maxWidth: 220 }}>
                  <label htmlFor="start-on">{t('builder.startOn')}</label>
                  <input
                    id="start-on"
                    className="input"
                    type="date"
                    value={startDate}
                    onChange={(e) => setStartDate(e.target.value)}
                  />
                </div>
                <span className="small">
                  {days.length
                    ? t('builder.plan', {
                        unit: unitWord,
                        n: batch.length,
                        units: batch.length === 1 ? unitWord : t('builder.units', { unit: unitWord }),
                        weeks: weeks === 1 ? t('builder.oneWeek') : t('builder.weeks', { n: weeks }),
                        k: days.length,
                        student: student?.displayName ?? '',
                        subject: subjectWord(tb?.courseTitle ?? null),
                      })
                    : t('builder.pickDay')}
                </span>
                <div className="row">
                  <Button
                    variant="primary"
                    disabled={!first || days.length === 0 || commit.isPending}
                    onClick={() =>
                      commit.mutate(
                        { ...base, nodeIds: batch.map((u) => u.id), range, days, startDate },
                        { onSuccess: (r) => setGenerated(r.assignments.length) },
                      )
                    }
                  >
                    {t('builder.generate')}
                  </Button>
                  {generated !== null && (
                    <Link to="/week" className="generated-link">
                      {t('builder.generated', { n: generated })}
                    </Link>
                  )}
                </div>
                {commit.error && (
                  <p className="error" role="alert">
                    {commit.error.message}
                  </p>
                )}
              </div>
            </>
          )}
        </Card>
        <Card
          title={t('builder.whatSees', { name: student?.displayName ?? '' })}
          actions={<Pill tone="neutral">{t('builder.preview')}</Pill>}
          className="preview-panel"
        >
          <div className="preview-head" style={{ background: sc.tint, color: sc.ink }}>
            <span className="small">
              {[tb?.courseTitle, first ? t('builder.dueSoon') : ''].filter(Boolean).join(' · ')}
            </span>
            <strong>{draft?.title ?? ''}</strong>
          </div>
          <ol className="preview-steps">
            {(draft?.steps ?? []).map((s) => (
              <li key={s.id}>{s.label}</li>
            ))}
          </ol>
          <div className="preview-problems">
            {shown.map((p) => (
              <div key={p.label} className="problem-row">
                <span className="label">{p.label}</span>
                {showAnswer && <span className="answer-box">{t('builder.answer')}</span>}
                {showPhoto && <span className="chip tone-neutral">{t('builder.addPhoto')}</span>}
              </div>
            ))}
            {(draft?.items.length ?? 0) > shown.length && (
              <span className="muted small">{t('builder.more', { n: (draft?.items.length ?? 0) - shown.length })}</span>
            )}
          </div>
          <p className="muted small" style={{ margin: 0 }}>
            {t('builder.previewNote')}
          </p>
          {tb?.startedOn && <span className="visually-hidden">{shortDate(tb.startedOn)}</span>}
        </Card>
      </div>
      {tpl?.range?.type === 'problem_numbers' && draft && (
        <AnswerKeyGrid textbookId={id} labels={draft.items.map((i) => i.label)} />
      )}
    </main>
  );
}
