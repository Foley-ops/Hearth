import { useState } from 'react';
import { Link, useParams } from 'react-router';
import { call, upload, type ApiError } from '../../api/call';
import { useCommand } from '../../api/hooks';
import { Button, Card, EmptyState, Pill, useToast } from '../../components';
import { t } from '../../i18n';
import { useHearOff } from './helpers/HelperBar';

export interface AttemptView {
  id: string;
  assessmentId: string;
  title: string;
  studentId: string;
  status: 'in_progress' | 'awaiting_scoring' | 'complete';
  currentSection: string | null;
  path: { section: string; passed: boolean; correct: number; of: number; earned: number; possible: number }[];
  demo: boolean;
  notice: string | null;
  startedAt: string;
  finishedAt: string | null;
  adaptive?: boolean;
  ability?: { theta: number; se: number; items: number } | null;
  subject?: string;
  /** "Hear it" may stay on while she takes it: not on a reading or ELA check (S352). */
  readAloud?: boolean;
}

export type ItemKind = 'multiple_choice' | 'numeric' | 'short_text' | 'upload' | 'read_aloud';

export interface ItemView {
  id: string;
  kind: ItemKind;
  prompt: string;
  choices: string[];
  passage: string | null;
  answered: boolean;
  response: Record<string, unknown> | null;
}

export interface Delivery {
  attempt: AttemptView;
  section: { id: string; title: string | null; number: number; items: ItemView[] } | null;
}

/** "Demo only, not for placement" on every screen of a demo pack. */
export function DemoLabel({ demo }: { demo: boolean }) {
  return demo ? <Pill tone="warn">{t('assessments.demoOnly')}</Pill> : null;
}

/** On My Work: checks the student has been given that are not finished. */
export function StudentChecks() {
  const list = useCommand<AttemptView[]>('assessment.attempts', {});
  const open = (list.data ?? []).filter((a) => a.status !== 'complete');
  if (open.length === 0) return null;
  return (
    <Card title={t('portal.checks')}>
      {open.map((a) => (
        <div key={a.id} className="work-row">
          <Link to={`/student/assessments/${a.id}`}>{a.title}</Link> <DemoLabel demo={a.demo} />{' '}
          <span className="small muted">
            {a.status === 'awaiting_scoring' ? t('portal.checkWaiting') : t('portal.checkReady')}
          </span>
        </div>
      ))}
    </Card>
  );
}

function ItemCard({
  item,
  attemptId,
  index,
  onSaved,
}: {
  item: ItemView;
  attemptId: string;
  index: number;
  onSaved: (d: Delivery) => void;
}) {
  const toast = useToast();
  const [value, setValue] = useState<string>(() => {
    const r = item.response ?? {};
    return String(r.choice ?? r.value ?? r.text ?? '');
  });
  const [busy, setBusy] = useState(false);
  const send = async (response: Record<string, unknown>) => {
    setBusy(true);
    try {
      onSaved(await call<Delivery>('assessment.respond', { attemptId, itemId: item.id, response }));
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBusy(false);
    }
  };
  const label = t('portal.question', { n: index + 1 });
  const saved = item.answered ? <Pill tone="success">{t('portal.answerSaved')}</Pill> : null;
  const save = (response: Record<string, unknown>) => (
    <Button variant="primary" size="small" disabled={busy || value === ''} onClick={() => void send(response)}>
      {t('portal.saveAnswer')} <span className="visually-hidden">{label}</span>
    </Button>
  );
  let body;
  switch (item.kind) {
    case 'multiple_choice':
      body = (
        <fieldset className="choices">
          <legend>{item.prompt}</legend>
          {item.choices.map((c, i) => (
            <label key={i} className="row">
              <input
                type="radio"
                name={`choice-${item.id}`}
                checked={value === String(i)}
                onChange={() => setValue(String(i))}
              />
              {c}
            </label>
          ))}
          {save({ choice: Number(value) })}
        </fieldset>
      );
      break;
    case 'numeric':
    case 'short_text': {
      const id = `answer-${item.id}`;
      body = (
        <>
          <label htmlFor={id}>{item.prompt}</label>
          {item.kind === 'numeric' ? (
            <input id={id} type="number" inputMode="decimal" value={value} onChange={(e) => setValue(e.target.value)} />
          ) : (
            <textarea id={id} rows={3} value={value} onChange={(e) => setValue(e.target.value)} />
          )}
          {save(item.kind === 'numeric' ? { value: Number(value) } : { text: value })}
        </>
      );
      break;
    }
    case 'upload':
      body = (
        <>
          <p>{item.prompt}</p>
          <label className="btn btn-small">
            {t('portal.addPhoto')}
            <span className="visually-hidden">{`: ${label}`}</span>
            <input
              className="visually-hidden"
              type="file"
              accept="image/*,application/pdf"
              capture="environment"
              disabled={busy}
              onChange={async (e) => {
                const f = e.target.files?.[0];
                e.target.value = '';
                if (!f) return;
                setBusy(true);
                try {
                  const a = await upload<{ id: string }>('assessment_attempt', attemptId, f, f.name);
                  setBusy(false);
                  await send({ attachmentId: a.id });
                } catch (err) {
                  setBusy(false);
                  toast.show((err as ApiError).message, { tone: 'error' });
                }
              }}
            />
          </label>
        </>
      );
      break;
    case 'read_aloud':
      body = (
        <>
          <p>{item.prompt}</p>
          <blockquote className="passage">{item.passage}</blockquote>
          <Button size="small" disabled={busy} onClick={() => void send({ done: true })}>
            {t('portal.readItAloud')}
          </Button>
        </>
      );
      break;
  }
  return (
    <Card title={label} actions={saved}>
      {body}
    </Card>
  );
}

/** `/student/assessments/:attemptId`: one section at a time. */
export function StudentAssessment() {
  const { attemptId = '' } = useParams();
  const q = useCommand<Delivery>('assessment.current', { attemptId });
  const [fresh, setFresh] = useState<Delivery | null>(null);
  const d = fresh ?? q.data;
  useHearOff(d?.attempt.readAloud === false);
  if (!d) return null;
  const { attempt, section } = d;
  return (
    <>
      <h1>{attempt.title}</h1>
      <p className="row">
        <DemoLabel demo={attempt.demo} />
        {section && !attempt.adaptive && <span className="strong">{t('portal.part', { n: section.number })}</span>}
        {section?.title && <span>{section.title}</span>}
      </p>
      {section ? (
        section.items.map((it, i) => (
          <ItemCard
            key={`${section.id}-${it.id}`}
            item={it}
            index={attempt.adaptive ? section.number - 1 : i}
            attemptId={attempt.id}
            onSaved={setFresh}
          />
        ))
      ) : (
        <EmptyState>{attempt.status === 'complete' ? t('portal.checkDone') : t('portal.checkWaiting')}</EmptyState>
      )}
      <Link to="/student/work">{t('portal.backToWork')}</Link>
    </>
  );
}
