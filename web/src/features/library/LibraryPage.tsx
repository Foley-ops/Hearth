import { useState } from 'react';
import { useSearchParams } from 'react-router';
import { useAiFeatures } from '../../api/ai';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, Dialog, Field, SelectField } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { AiPrivacyHint } from '../../components/ai/AiPrivacyHint';
import { t } from '../../i18n';
import type { Course } from '../gradebook/types';
import { ResearchTab } from './ResearchTab';
import './library.css';

export interface ResourceView {
  id: string;
  name: string;
  url: string;
  description: string;
  cost: string;
  subjects: string[];
  tags: string[];
  courses: string[];
  linkStatus: 'unchecked' | 'ok' | 'broken' | 'unreachable';
  linkCheckedAt: string | null;
}

const SUBJECTS = ['All', 'Math', 'Reading', 'Books', 'Placement'];

function checked(iso: string | null): string {
  return iso ? new Date(iso).toLocaleDateString('en-US', { month: 'short', day: 'numeric' }) : '';
}

function AddToCourse({ r, onClose }: { r: ResourceView; onClose: () => void }) {
  const courses = useCommand<Course[]>('course.list', {});
  const add = useMutationCommand('library.addToCourse', ['library.']);
  const [courseId, setCourseId] = useState('');
  const chosen = courseId || courses.data?.[0]?.id || '';
  return (
    <Dialog
      open
      title={t('library.addTitle', { name: r.name })}
      onClose={onClose}
      actions={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            disabled={!chosen}
            onClick={() => add.mutate({ resourceId: r.id, courseId: chosen }, { onSuccess: onClose })}
          >
            {t('library.add')}
          </Button>
        </>
      }
    >
      <SelectField label={t('library.course')} value={chosen} onChange={(e) => setCourseId(e.target.value)}>
        {(courses.data ?? []).map((c) => (
          <option key={c.id} value={c.id}>
            {c.title}
          </option>
        ))}
      </SelectField>
    </Dialog>
  );
}

const BUDGETS = ['any', 'free', 'low'] as const;

/** "Find materials (AI)" (S342): Hearth searches the library by topic, grade and budget in code;
 * the AI picks the best fits among those and says why, and the list waits in the drafts inbox.
 * Renders nothing unless the resource finder is on; the filters below are unchanged. */
function ResourceFinder() {
  const { isOn } = useAiFeatures();
  const [topic, setTopic] = useState('');
  const [grade, setGrade] = useState('');
  const [budget, setBudget] = useState<(typeof BUDGETS)[number]>('any');
  if (!isOn('resource_finder')) return null;
  return (
    <Card title={t('library.findTitle')} className="resource-finder">
      <p className="small muted">{t('library.findHint')}</p>
      <div className="row wrap resource-finder-form">
        <Field
          label={t('library.findTopic')}
          hint={<AiPrivacyHint text={topic} />}
          placeholder={t('library.findTopicPlaceholder')}
          value={topic}
          maxLength={120}
          onChange={(e) => setTopic(e.target.value)}
        />
        <Field
          label={t('library.findGrade')}
          hint={t('library.findGradeHint')}
          value={grade}
          maxLength={20}
          onChange={(e) => setGrade(e.target.value)}
        />
        <SelectField
          label={t('library.findBudget')}
          value={budget}
          onChange={(e) => setBudget(e.target.value as (typeof BUDGETS)[number])}
        >
          {BUDGETS.map((b) => (
            <option key={b} value={b}>
              {t(`library.budget_${b}`)}
            </option>
          ))}
        </SelectField>
      </div>
      <AiAction
        feature="resource_finder"
        input={{ topic: topic.trim(), grade: grade.trim(), budget }}
        label={t('library.findAI')}
        disabled={topic.trim().length < 2}
      />
    </Card>
  );
}

function Materials({ query, subject }: { query: string; subject: string }) {
  const list = useCommand<ResourceView[]>('library.resources', {});
  const [adding, setAdding] = useState<ResourceView | null>(null);
  const q = query.trim().toLowerCase();
  const shown = (list.data ?? []).filter(
    (r) =>
      (subject === 'All' || r.subjects.includes(subject)) &&
      (!q || [r.name, r.description, ...r.tags].some((x) => x.toLowerCase().includes(q))),
  );
  return (
    <div className="material-grid">
      {shown.length === 0 && list.data && <p className="muted">{t('library.noMatch')}</p>}
      {shown.map((r) => {
        // A link the checker found dead is never shown as live; one not checked yet (the check is
        // opt-in) can still be opened, and its line says it was not checked.
        const live = r.linkStatus === 'ok' || r.linkStatus === 'unchecked';
        return (
          <article key={r.id} className="card material" aria-labelledby={`m-${r.id}`}>
            <div className="material-head">
              <h2 id={`m-${r.id}`}>{r.name}</h2>
              <span className={r.cost === 'Free' ? 'cost free' : 'cost paid'}>{r.cost}</span>
            </div>
            <p className="small">{r.description}</p>
            <div className="row wrap tags">
              {r.tags.map((tag) => (
                <span key={tag} className="tag-chip">
                  {tag}
                </span>
              ))}
            </div>
            {r.courses.length > 0 && (
              <p className="small muted">{t('library.inCourses', { list: r.courses.join(', ') })}</p>
            )}
            <div className="material-foot">
              <span className={`small link-${r.linkStatus}`}>
                {r.linkStatus === 'ok'
                  ? t('library.linkOk', { date: checked(r.linkCheckedAt) })
                  : r.linkStatus === 'unchecked'
                    ? t('library.linkUnchecked')
                    : t('library.linkDown', { date: checked(r.linkCheckedAt) })}
              </span>
              <div className="row">
                <Button size="small" onClick={() => setAdding(r)}>
                  {t('library.addToCourse')}
                  <span className="visually-hidden">{`: ${r.name}`}</span>
                </Button>
                {live && (
                  <a className="btn btn-small" href={r.url} target="_blank" rel="noreferrer">
                    {t('library.open')}
                    <span className="visually-hidden">{`: ${r.name}`}</span>
                  </a>
                )}
              </div>
            </div>
          </article>
        );
      })}
      {adding && <AddToCourse r={adding} onClose={() => setAdding(null)} />}
    </div>
  );
}

/** `/library` (Library.dc.html): Materials and Research. */
export function LibraryPage() {
  const [params, setParams] = useSearchParams();
  const tab = params.get('tab') === 'research' ? 'research' : 'materials';
  const [query, setQuery] = useState('');
  const [subject, setSubject] = useState('All');
  const linkCheck = useCommand<{ on: boolean }>('library.linkCheck', {});
  return (
    <main className="page library-page">
      <header className="page-header">
        <div className="titles">
          {/* Says nothing about link checking until the answer is in (a blank keeps the height). */}
          <span className="eyebrow">
            {linkCheck.data ? t(linkCheck.data.on ? 'library.eyebrow' : 'library.eyebrowNoCheck') : ' '}
          </span>
          <h1>{t('library.title')}</h1>
        </div>
        <div role="tablist" aria-label={t('library.sections')} className="tabs">
          {(['materials', 'research'] as const).map((x) => (
            <button
              key={x}
              type="button"
              role="tab"
              aria-selected={tab === x}
              onClick={() => setParams(x === 'materials' ? {} : { tab: x })}
            >
              {t(`library.tab_${x}`)}
            </button>
          ))}
        </div>
      </header>
      {tab === 'materials' ? (
        <>
          <div className="row wrap library-tools">
            <label className="field">
              <span>{t('library.search')}</span>
              <input
                className="input"
                type="search"
                value={query}
                placeholder={t('library.searchHint')}
                onChange={(e) => setQuery(e.target.value)}
              />
            </label>
            <div role="group" aria-label={t('library.subjects')} className="pills">
              {SUBJECTS.map((s) => (
                <button key={s} type="button" aria-pressed={subject === s} onClick={() => setSubject(s)}>
                  {t(`library.subject_${s}`)}
                </button>
              ))}
            </div>
          </div>
          <ResourceFinder />
          <Materials query={query} subject={subject} />
        </>
      ) : (
        <ResearchTab />
      )}
    </main>
  );
}
