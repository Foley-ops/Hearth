import { useState } from 'react';
import { call, type ApiError } from '../../api/call';
import { useCommand } from '../../api/hooks';
import { Avatar, useToast } from '../../components';
import { t } from '../../i18n';
import { useReadAloud } from '../../lib/speech/readAloud';
import { timeRange } from '../../lib/time';
import type { ReadingEntry } from '../books/types';
import type { Assignment } from '../gradebook/types';
import type { Occurrence } from '../week/types';
import { Recorder } from './Recorder';
import { SignOut, useStudent } from './StudentShell';
import { isNow, useCheckOff, useStudentDay } from './StudentToday';
import { uploadPhoto } from './Uploads';

/** The current block: the one happening now, else the first not done. */
export function currentBlock(list: Occurrence[], now = Date.now()): Occurrence | undefined {
  return list.find((o) => isNow(o, now)) ?? list.find((o) => o.status !== 'done' && o.status !== 'skipped');
}

function stepsFor(o: Occurrence, a: Assignment | undefined): string[] {
  if (a && a.steps.length > 0) return a.steps.map((s) => s.label);
  return (o.notes ?? '')
    .split('\n')
    .map((s) => s.trim())
    .filter(Boolean);
}

/** Younger-student tablet layout (StudentTablet mockup): big tiles, one task at a time, read aloud. */
export function YoungToday() {
  const { me, studentId } = useStudent();
  const student = me.student!;
  const toast = useToast();
  const { data, tz } = useStudentDay();
  const { toggle, can } = useCheckOff();
  const work = useCommand<Assignment[]>('assignment.list', { studentId });
  const reading = useCommand<ReadingEntry[]>('reading.list', { studentId });
  const [photo, setPhoto] = useState(false);
  const [finished, setFinished] = useState<string | null>(null);
  // Kokoro on this Hearth when the guardian set it up for this child, else the device's own
  // on-device voice (never a cloud voice); works with every AI feature off.
  const reader = useReadAloud();

  const list = (data ?? []).filter((o) => o.source !== 'external' || o.studentIds.length > 0);
  const doneCount = list.filter((o) => o.status === 'done').length;
  const cur = currentBlock(list);
  const assignment = cur?.assignmentId ? work.data?.find((a) => a.id === cur.assignmentId) : undefined;
  const steps = cur ? stepsFor(cur, assignment) : [];
  const story = reading.data?.find((r) => r.status === 'reading');
  const weekday = new Date().toLocaleDateString('en-US', { weekday: 'long', timeZone: tz });
  const isDone = cur && (cur.status === 'done' || finished === cur.blockId + cur.occurrenceStart);

  const hear = () => {
    if (reader.speaking) {
      reader.stop();
      return;
    }
    if (!reader.supported) {
      toast.show(t('young.noSpeech'), { tone: 'error' });
      return;
    }
    const text = cur
      ? [cur.title, ...steps.map((s, i) => `${i + 1}. ${s}`)].join('. ')
      : list.map((o) => o.title).join(', ') || t('portal.nothingToday');
    void reader.speak(text);
  };

  const draft = async (a: Assignment) => call<{ id: string }>('submission.getOrCreateDraft', { assignmentId: a.id });

  const finish = async () => {
    if (!cur) return;
    try {
      if (assignment && ['todo', 'in_progress', 'returned'].includes(assignment.status)) {
        const sub = await draft(assignment);
        await call('submission.submit', { id: sub.id });
        void work.refetch();
      }
      if (can(cur) && cur.status !== 'done') await toggle(cur);
      setFinished(cur.blockId + cur.occurrenceStart);
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };

  return (
    <div className="young-page">
      <header className="young-head">
        <Avatar name={student.displayName} color={student.color} size={56} />
        <div className="who">
          <span className="young-hi">{t('young.hi', { name: student.displayName })}</span>
          <span className="young-sub">{t('young.doneOf', { day: weekday, done: doneCount, total: list.length })}</span>
        </div>
        <button
          type="button"
          className="young-btn hear"
          aria-label={reader.speaking ? t('readAloud.stop') : t('young.hearAria')}
          onClick={hear}
        >
          <svg
            width="24"
            height="24"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            aria-hidden="true"
          >
            <path d="M11 5 6 9H2v6h4l5 4V5z" />
            <path d="M15.5 8.5a5 5 0 0 1 0 7" />
            <path d="M19 5a10 10 0 0 1 0 14" />
          </svg>
          {reader.speaking ? t('readAloud.stop') : t('young.hear')}
        </button>
        <SignOut label={t('young.doneForNow')} className="young-btn quiet" />
      </header>
      <div className="young-body">
        <section aria-labelledby="young-day" className="young-day">
          <h1 id="young-day">{t('young.myDay')}</h1>
          {list.length === 0 && <p className="young-sub">{t('portal.nothingToday')}</p>}
          {list.map((o) => {
            const d = o.status === 'done';
            const cls = ['young-tile', d ? 'done' : '', o === cur && !d ? 'now' : ''].filter(Boolean).join(' ');
            const inner = (
              <>
                <span className="ring" aria-hidden="true">
                  {d ? '✓' : ''}
                </span>
                <span className="txt">
                  <span className="ttl">{o.title}</span>
                  <span className="young-sub">{d ? t('young.doneBang') : timeRange(o.start, o.durationMin, tz)}</span>
                </span>
              </>
            );
            return can(o) ? (
              <button
                key={o.blockId + o.occurrenceStart}
                type="button"
                className={cls}
                aria-pressed={d}
                onClick={() => void toggle(o)}
              >
                {inner}
              </button>
            ) : (
              <div key={o.blockId + o.occurrenceStart} className={cls}>
                {inner}
              </div>
            );
          })}
        </section>
        <section aria-labelledby="young-task" className="young-main">
          {cur ? (
            <div className="young-task">
              <div className="row">
                <span className="young-now">{t('portal.now')}</span>
                {assignment && <span className="young-sub strong">{assignment.courseTitle}</span>}
              </div>
              <h2 id="young-task">{cur.title}</h2>
              {steps.length > 0 && (
                <ol>
                  {steps.map((s, i) => (
                    <li key={i}>{s}</li>
                  ))}
                </ol>
              )}
              <div className="young-actions">
                {assignment && (
                  <label className={photo ? 'young-big photo added' : 'young-big photo'}>
                    <svg
                      width="32"
                      height="32"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="2"
                      aria-hidden="true"
                    >
                      <path d="M4 7h3l2-3h6l2 3h3a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1z" />
                      <circle cx="12" cy="13" r="4" />
                    </svg>
                    {photo ? t('student.photoAdded') : t('young.takePhoto')}
                    <input
                      className="visually-hidden"
                      type="file"
                      accept="image/*"
                      capture="environment"
                      onChange={async (e) => {
                        const f = e.target.files?.[0];
                        if (!f) return;
                        try {
                          const sub = await draft(assignment);
                          await uploadPhoto(sub.id, f, f.name);
                          setPhoto(true);
                        } catch (err) {
                          toast.show((err as ApiError).message, { tone: 'error' });
                        }
                      }}
                    />
                  </label>
                )}
                <button
                  type="button"
                  className={isDone ? 'young-big finish done' : 'young-big finish'}
                  onClick={() => void finish()}
                >
                  {isDone ? t('young.greatJob') : t('young.didIt')}
                </button>
              </div>
            </div>
          ) : (
            <div className="young-task">
              <h2 id="young-task">{t('young.allDone')}</h2>
            </div>
          )}
          {story && (
            <div className="young-story">
              <div className="cover" aria-hidden="true">
                {story.book.title}
              </div>
              <div className="txt">
                <span className="young-sub strong">{t('young.storyTime')}</span>
                <span className="ttl">{story.book.title}</span>
                <span className="young-sub">{t('young.storyHint')}</span>
              </div>
              <Recorder
                ownerType="reading_entry"
                ownerId={story.id}
                onDone={() => undefined}
                labels={{
                  record: t('young.tell'),
                  stop: t('recorder.stop'),
                  again: t('recorder.again'),
                  saved: t('recorder.saved'),
                }}
              />
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
