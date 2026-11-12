import { useState, type FormEvent } from 'react';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, EmptyState, Field } from '../../components';
import { t } from '../../i18n';
import { shortDate, todayIn } from '../../lib/time';
import type { Projection, ReadingEntry, Textbook } from '../books/types';
import { useStudent } from './StudentShell';

function LogReading({ entry, today }: { entry: ReadingEntry; today: string }) {
  const log = useMutationCommand('reading.logSession', ['reading.']);
  const [minutes, setMinutes] = useState('20');
  const [chapters, setChapters] = useState('1');
  const num = (s: string) => (s === '' ? null : Number(s));
  const submit = (e: FormEvent) => {
    e.preventDefault();
    log.mutate({ entryId: entry.id, onDate: today, minutes: num(minutes), chapters: num(chapters), pages: null });
  };
  return (
    <form className="log-reading" onSubmit={submit} aria-label={t('sbooks.logFor', { title: entry.book.title })}>
      <Field
        label={t('reading.minutes')}
        type="number"
        min={0}
        value={minutes}
        onChange={(e) => setMinutes(e.target.value)}
      />
      <Field
        label={t('reading.chapters')}
        type="number"
        min={0}
        value={chapters}
        onChange={(e) => setChapters(e.target.value)}
      />
      <Button type="submit" variant="primary" disabled={log.isPending}>
        {t('sbooks.log')}
      </Button>
      <span role="status" className="small muted">
        {log.isSuccess ? t('sbooks.logged') : ''}
      </span>
      {log.error && (
        <p className="error" role="alert">
          {log.error.message}
        </p>
      )}
    </form>
  );
}

function TextbookProgress({ tb }: { tb: Textbook }) {
  const p = useCommand<Projection>('textbook.projection', { textbookId: tb.id });
  const pct = p.data && p.data.total > 0 ? Math.round((p.data.done / p.data.total) * 100) : 0;
  return (
    <div className="sbook">
      <strong>{tb.book.title}</strong>
      <span className="small muted">{tb.courseTitle ?? ''}</span>
      {p.data && (
        <>
          <div
            className="progress"
            role="progressbar"
            aria-label={t('sbooks.progressOf', { title: tb.book.title })}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={pct}
          >
            <div style={{ width: `${pct}%` }} />
          </div>
          <span className="small">
            {t('sbooks.doneOf', { done: p.data.done, total: p.data.total, unit: p.data.unitKind })}
            {p.data.currentChapter ? ` · ${t('sbooks.nowOn', { chapter: p.data.currentChapter })}` : ''}
          </span>
        </>
      )}
    </div>
  );
}

/** The student's own books: what they're reading (with a reading log), what they finished, textbook progress. */
export function StudentBooks() {
  const { me, studentId, layout } = useStudent();
  const today = todayIn(me.household.timezone);
  const reading = useCommand<ReadingEntry[]>('reading.list', { studentId });
  const textbooks = useCommand<Textbook[]>('textbook.list', { studentId });
  const now = (reading.data ?? []).filter((r) => r.status === 'reading');
  const finished = (reading.data ?? []).filter((r) => r.status === 'finished');
  const inUse = (textbooks.data ?? []).filter((x) => x.status === 'in_use');
  return (
    <>
      <h1>{layout === 'phone' ? t('portal.booksShort') : t('portal.books')}</h1>
      <Card title={t('sbooks.readingNow')}>
        {now.length === 0 && <EmptyState>{t('sbooks.nothingReading')}</EmptyState>}
        {now.map((r) => (
          <div key={r.id} className="sbook">
            <span className="small muted">{t('sbooks.started', { date: shortDate(r.startedOn) })}</span>
            <strong className="sbook-title">{r.book.title}</strong>
            <span className="small">{t('sbooks.soFar', { chapters: r.chaptersRead, minutes: r.minutes })}</span>
            <LogReading entry={r} today={today} />
          </div>
        ))}
      </Card>
      <Card title={t('sbooks.finished')}>
        {finished.length === 0 ? (
          <EmptyState>{t('sbooks.noneFinished')}</EmptyState>
        ) : (
          <ul className="plain-list">
            {finished.map((r) => (
              <li key={r.id}>
                <strong>{r.book.title}</strong>
                <span className="small muted">
                  {' '}
                  · {shortDate(r.startedOn)}–{r.finishedOn ? shortDate(r.finishedOn) : ''}
                </span>
              </li>
            ))}
          </ul>
        )}
      </Card>
      {inUse.length > 0 && (
        <Card title={t('sbooks.textbooks')}>
          {inUse.map((tb) => (
            <TextbookProgress key={tb.id} tb={tb} />
          ))}
        </Card>
      )}
    </>
  );
}
