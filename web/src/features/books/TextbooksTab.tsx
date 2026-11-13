import { useEffect, useState } from 'react';
import { Link } from 'react-router';
import { useAiFeatures } from '../../api/ai';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Card, Chip, Pill, studentColors, type Tone } from '../../components';
import { t } from '../../i18n';
import { shortDate } from '../../lib/time';
import type { Course } from '../gradebook/types';
import { SyllabusDialog } from './SyllabusDialog';
import type { Projection, StructureNode, Textbook } from './types';

const UNIT_LABEL: Record<string, string> = {
  section: 'sections',
  lesson_step: 'lessons',
  page_range: 'page ranges',
  chapter: 'chapters',
};

export function longDateYear(d: string): string {
  const [y] = d.split('-');
  return `${shortDate(d)}, ${y}`;
}

export type ChapterState = 'done' | 'current' | 'todo';

/** Status of each chapter from its units: done when every unit is done; the first unfinished is current. */
export function chapterStates(tree: StructureNode[]): { node: StructureNode; state: ChapterState }[] {
  const chapters = tree.flatMap((n) => (n.kind === 'part' ? n.children : [n])).filter((n) => n.kind === 'chapter');
  let currentSeen = false;
  return chapters.map((c) => {
    const units = c.children.filter((k) => k.kind !== 'problem_set');
    const done = units.length ? units.every((u) => u.status === 'done') : c.status === 'done';
    let state: ChapterState = done ? 'done' : 'todo';
    if (!done && !currentSeen) {
      state = 'current';
      currentSeen = true;
    }
    return { node: c, state };
  });
}

function spineTitle(title: string): string {
  return title.length > 12
    ? title
        .split(/\s+/)
        .map((w) => (w.length > 3 ? w.slice(0, 3) : w))
        .join(' ')
    : title;
}

function TextbookCard({ tb, student, shelf }: { tb: Textbook; student?: Student; shelf: Textbook[] }) {
  const sc = studentColors(student?.color ?? 'blue');
  const [pace, setPace] = useState(tb.paceUnitsPerWeek);
  const ai = useAiFeatures();
  const [syllabus, setSyllabus] = useState(false);
  const tree = useCommand<StructureNode[]>('structure.get', { textbookId: tb.id });
  const proj = useCommand<Projection>(
    'textbook.projection',
    { textbookId: tb.id, pace },
    { placeholderData: (p) => p },
  );
  const savePace = useMutationCommand('textbook.update', ['textbook.']);
  useEffect(() => {
    if (pace === tb.paceUnitsPerWeek) return;
    const h = setTimeout(() => savePace.mutate({ id: tb.id, paceUnitsPerWeek: pace }), 600);
    return () => clearTimeout(h);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pace]);
  const chapters = chapterStates(tree.data ?? []);
  const current = chapters.find((c) => c.state === 'current')?.node;
  const unit = UNIT_LABEL[proj.data?.unitKind ?? 'section'] ?? 'units';
  const meta = [
    tb.book.publisher,
    tb.book.authors,
    tb.book.pages ? t('books.pages', { n: tb.book.pages }) : null,
    tb.book.isbn ? `ISBN ${tb.book.isbn}` : null,
  ]
    .filter(Boolean)
    .join(' · ');
  const keys = useCommand<unknown[]>('answerKey.list', { textbookId: tb.id }, { retry: false });
  const hasKey = (keys.data?.length ?? 0) > 0;
  const series = tb.series ? shelf.filter((x) => x.series === tb.series && x.studentId === tb.studentId) : [];
  const upNext = shelf.find(
    (x) => x.studentId === tb.studentId && x.status === 'queued' && (!tb.series || x.series === tb.series),
  );
  const titleId = `tb-${tb.id}`;
  return (
    <article className="card textbook-card" aria-labelledby={titleId}>
      <div className="tb-head">
        <div className="spine" aria-hidden="true" style={{ background: sc.solid, color: sc.onSolid }}>
          {spineTitle(tb.book.title)}
        </div>
        <div className="tb-info">
          <div className="row">
            <Chip style={{ background: sc.tint, color: sc.ink }}>
              {[student?.displayName, tb.courseTitle].filter(Boolean).join(' · ')}
            </Chip>
            {tb.startedOn && tb.status === 'in_use' && (
              <Chip>{t('books.inUseSince', { date: shortDate(tb.startedOn) })}</Chip>
            )}
          </div>
          <h2 id={titleId}>{tb.book.title}</h2>
          {meta && <span className="muted small">{meta}</span>}
          {(tb.companions.length > 0 || hasKey) && (
            <span className="small">
              {[
                tb.companions.length ? t('books.companion', { list: tb.companions.join(', ') }) : null,
                hasKey ? t('books.keyPrivate') : null,
              ]
                .filter(Boolean)
                .join(' · ')}
            </span>
          )}
          {series.length > 1 && (
            <span className="small muted">
              {t('books.series')}:{' '}
              {series
                .map(
                  (s) =>
                    `${s.book.title.split(' ').pop()} ${s.status === 'in_use' ? t('books.statusInUse').toLowerCase() : s.status === 'finished' ? t('books.statusFinished').toLowerCase() : t('books.statusQueued').toLowerCase()}`,
                )
                .join(' · ')}
            </span>
          )}
        </div>
        {ai.isOn('syllabus') && chapters.length > 0 && (
          <Button className="tb-ai" onClick={() => setSyllabus(true)}>
            {t('books.syllabusAI')}
            <span className="visually-hidden">{`: ${tb.book.title}`}</span>
          </Button>
        )}
        <Link className="btn btn-primary" to={`/books/textbooks/${tb.id}/builder`}>
          {t('books.build')}
        </Link>
      </div>
      {syllabus && <SyllabusDialog textbookId={tb.id} pace={pace} unit={unit} onClose={() => setSyllabus(false)} />}
      {chapters.length > 0 ? (
        <div className="tb-progress">
          <div className="stat-row">
            <span>
              {current
                ? t('books.chapterLabel', { n: current.number ?? '', title: current.title ?? '' }).replace(/ · $/, '')
                : t('books.allDone')}
            </span>
            <span className="muted">
              {proj.data ? t('books.unitsDone', { done: proj.data.done, total: proj.data.total, unit }) : ''}
            </span>
          </div>
          <div className="chapter-strip" role="list" aria-label={t('books.chapters')}>
            {chapters.map(({ node, state }) => (
              <div
                key={node.id}
                role="listitem"
                className={`ch ch-${state}`}
                title={`${t('books.chapter')} ${node.number ?? ''}${node.title ? ` · ${node.title}` : ''}: ${t(`books.ch_${state}`)}`}
                style={
                  state === 'done'
                    ? { background: sc.solid, color: sc.onSolid }
                    : state === 'current'
                      ? { background: sc.tint, color: sc.ink, borderColor: sc.solid }
                      : undefined
                }
              >
                {node.number}
              </div>
            ))}
          </div>
        </div>
      ) : (
        <p className="muted small" style={{ margin: 0 }}>
          {t('books.noStructure')} <Link to={`/books/textbooks/${tb.id}/structure`}>{t('books.enterStructure')}</Link>
        </p>
      )}
      <div className="pace-row">
        <label htmlFor={`pace-${tb.id}`}>{t('books.pace')}</label>
        <input
          id={`pace-${tb.id}`}
          type="range"
          min={2}
          max={6}
          step={1}
          value={pace}
          onChange={(e) => setPace(Number(e.target.value))}
        />
        <span>{t('books.perWeek', { n: pace, unit })}</span>
        <span>
          {t('books.projectedFinish')}:{' '}
          <strong>{proj.data?.projectedFinish ? longDateYear(proj.data.projectedFinish) : '–'}</strong>{' '}
          {t('books.breaksIncluded')}
        </span>
      </div>
      <div className="row small">
        <Link to={`/books/textbooks/${tb.id}/structure`}>{t('books.editStructure')}</Link>
        {upNext && upNext.id !== tb.id && (
          <span className="muted">{t('books.upNext', { title: upNext.book.title })}</span>
        )}
      </div>
    </article>
  );
}

const STATUS_PILL: Record<Textbook['status'], [string, Tone]> = {
  in_use: ['In use', 'success'],
  finished: ['Finished', 'neutral'],
  queued: ['Queued', 'warn'],
};

export function TextbooksTab({ onAddTextbook }: { onAddTextbook: (courseId?: string) => void }) {
  const textbooks = useCommand<Textbook[]>('textbook.list', {});
  const students = useCommand<Student[]>('student.list', {});
  const courses = useCommand<Course[]>('course.list', {});
  const shelf = textbooks.data ?? [];
  const inUse = shelf.filter((x) => x.status === 'in_use');
  const studentOf = (id: string) => students.data?.find((s) => s.id === id);
  const bare = (courses.data ?? []).filter((c) => !shelf.some((x) => x.courseId === c.id && x.status === 'in_use'));
  return (
    <div className="books-layout">
      <div className="books-main">
        {inUse.map((tb) => (
          <TextbookCard key={tb.id} tb={tb} student={studentOf(tb.studentId)} shelf={shelf} />
        ))}
        {bare.map((c) => (
          <article key={c.id} className="card empty-textbook">
            <div>
              <strong>{t('books.noTextbook', { course: c.title })}</strong>
              <span className="muted small">{t('books.noTextbookHint')}</span>
            </div>
            <Button onClick={() => onAddTextbook(c.id)}>{t('books.addTextbook')}</Button>
          </article>
        ))}
      </div>
      <Card as="aside" title={t('books.shelf')} className="shelf">
        {shelf.map((x) => {
          const [label, tone] = STATUS_PILL[x.status];
          return (
            <div key={x.id} className="shelf-row">
              <div className="who">
                <span style={{ fontWeight: 600 }}>{x.book.title}</span>
                <span className="muted small">
                  {[studentOf(x.studentId)?.displayName, x.courseTitle ?? x.series].filter(Boolean).join(' · ')}
                </span>
              </div>
              <Pill tone={tone}>{label}</Pill>
            </div>
          );
        })}
        <p className="muted small" style={{ margin: 0 }}>
          {t('books.structureNote')}
        </p>
      </Card>
    </div>
  );
}
