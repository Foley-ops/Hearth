import { useState, type FormEvent } from 'react';
import { Link, useParams } from 'react-router';
import { useAiFeatures } from '../../api/ai';
import { call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, Checkbox, EmptyState, Field, Pill, useToast } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { fileToBase64, saveFile, type FilePayload } from '../../lib/download';
import { t } from '../../i18n';
import { TocPhotoAction } from './TocPhotoAction';
import type { StructureNode, Textbook } from './types';

const nums = (s: string) =>
  s
    .split(/[,\s]+/)
    .map((x) => Number(x))
    .filter((n) => Number.isFinite(n) && n >= 0);

function QuickEntryForm({ textbookId, hasNodes }: { textbookId: string; hasNodes: boolean }) {
  const quick = useMutationCommand('structure.quickEntry', ['structure.', 'textbook.']);
  const [chapters, setChapters] = useState('');
  const [titles, setTitles] = useState('');
  const [sections, setSections] = useState('');
  const [exercises, setExercises] = useState('');
  const [endSets, setEndSets] = useState('Review Problems, Challenge Problems');
  const [replace, setReplace] = useState(!hasNodes);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    quick.mutate({
      textbookId,
      chapters: Number(chapters),
      chapterTitles: titles.split('\n'),
      sectionsPerChapter: nums(sections),
      exercisesPerSection: nums(exercises),
      chapterEndSets: endSets
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean),
      replace,
    });
  };
  return (
    <Card title={t('structure.quickTitle')}>
      <p className="muted small" style={{ margin: 0 }}>
        {t('structure.quickIntro')}
      </p>
      <form className="auth-form" onSubmit={submit}>
        <div className="form-grid">
          <Field
            label={t('structure.chapters')}
            type="number"
            min={1}
            max={200}
            value={chapters}
            onChange={(e) => setChapters(e.target.value)}
          />
          <Field
            label={t('structure.sectionsPer')}
            value={sections}
            onChange={(e) => setSections(e.target.value)}
            hint={t('structure.listHint')}
            placeholder="7, 5, 8"
          />
          <Field
            label={t('structure.exercisesPer')}
            value={exercises}
            onChange={(e) => setExercises(e.target.value)}
            hint={t('structure.listHint')}
            placeholder="6"
          />
          <Field label={t('structure.endSets')} value={endSets} onChange={(e) => setEndSets(e.target.value)} />
        </div>
        <div className="field">
          <label htmlFor="chapter-titles">{t('structure.titles')}</label>
          <textarea
            id="chapter-titles"
            className="input"
            rows={4}
            value={titles}
            onChange={(e) => setTitles(e.target.value)}
          />
        </div>
        <Checkbox label={t('structure.replace')} checked={replace} onChange={(e) => setReplace(e.target.checked)} />
        {quick.error && (
          <p className="error" role="alert">
            {quick.error.message}
          </p>
        )}
        <div className="row">
          <Button type="submit" variant="primary" disabled={!chapters}>
            {t('structure.build')}
          </Button>
        </div>
      </form>
    </Card>
  );
}

const CHILD_KIND: Record<string, StructureNode['kind'] | null> = {
  part: 'chapter',
  chapter: 'section',
  section: 'problem_set',
  problem_set: null,
  page_range: null,
  lesson_step: null,
};

/** The parts of a book that AI materials are about (the server refuses the others). */
const MATERIAL_KINDS: StructureNode['kind'][] = ['chapter', 'section', 'lesson_step'];

type Difficulty = 'easier' | 'same' | 'harder';

/** AI materials for one part of the book (S327 on). Renders nothing unless one is on. */
function AiMaterials({ node, label }: { node: StructureNode; label: string }) {
  const { isOn } = useAiFeatures();
  const [difficulty, setDifficulty] = useState<Difficulty>('same');
  const practice = isOn('practice_set');
  if (!practice && !isOn('vocabulary') && !isOn('word_problems')) return null;
  return (
    <>
      {practice && (
        <>
          <label className="visually-hidden" htmlFor={`difficulty-${node.id}`}>
            {t('structure.difficultyOf', { label })}
          </label>
          <select
            id={`difficulty-${node.id}`}
            className="input status"
            value={difficulty}
            onChange={(e) => setDifficulty(e.target.value as Difficulty)}
          >
            <option value="easier">{t('structure.difficulty_easier')}</option>
            <option value="same">{t('structure.difficulty_same')}</option>
            <option value="harder">{t('structure.difficulty_harder')}</option>
          </select>
          <AiAction feature="practice_set" input={{ nodeId: node.id, difficulty }} label={t('structure.practiceAI')} />
        </>
      )}
      <AiAction feature="vocabulary" input={{ nodeId: node.id }} label={t('structure.vocabularyAI')} />
      <AiAction feature="word_problems" input={{ nodeId: node.id }} label={t('structure.wordProblemsAI')} />
    </>
  );
}

function NodeRow({ node, textbookId, depth }: { node: StructureNode; textbookId: string; depth: number }) {
  const upsert = useMutationCommand('structure.upsertNode', ['structure.', 'textbook.']);
  const del = useMutationCommand('structure.deleteNode', ['structure.', 'textbook.']);
  const [title, setTitle] = useState(node.title ?? '');
  const [count, setCount] = useState(node.problemCount?.toString() ?? '');
  const save = (patch: Partial<StructureNode>) =>
    upsert.mutate({
      id: node.id,
      textbookId,
      parentId: node.parentId,
      kind: node.kind,
      position: node.position,
      number: node.number,
      title: node.title,
      numbering: node.numbering,
      problemCount: node.problemCount,
      pageFrom: node.pageFrom,
      pageTo: node.pageTo,
      status: node.status,
      ...patch,
    });
  const child = CHILD_KIND[node.kind];
  const label = `${t(`structure.kind_${node.kind}`)} ${node.number ?? ''}`.trim();
  return (
    <li>
      <div className="structure-row" style={{ marginLeft: depth * 20 }}>
        <span className="kind">{label}</span>
        <label className="visually-hidden" htmlFor={`title-${node.id}`}>
          {t('structure.titleOf', { label })}
        </label>
        <input
          id={`title-${node.id}`}
          className="input"
          value={title}
          placeholder={t('structure.titlePlaceholder')}
          onChange={(e) => setTitle(e.target.value)}
          onBlur={() => title !== (node.title ?? '') && save({ title: title || null })}
        />
        {node.kind === 'problem_set' && (
          <>
            <label className="visually-hidden" htmlFor={`count-${node.id}`}>
              {t('structure.countOf', { label: node.title ?? label })}
            </label>
            <input
              id={`count-${node.id}`}
              className="input count"
              type="number"
              min={0}
              value={count}
              onChange={(e) => setCount(e.target.value)}
              onBlur={() => save({ problemCount: count === '' ? null : Number(count) })}
            />
          </>
        )}
        <label className="visually-hidden" htmlFor={`status-${node.id}`}>
          {t('structure.statusOf', { label })}
        </label>
        <select
          id={`status-${node.id}`}
          className="input status"
          value={node.status}
          onChange={(e) => save({ status: e.target.value as StructureNode['status'] })}
        >
          <option value="todo">{t('structure.todo')}</option>
          <option value="in_progress">{t('structure.inProgress')}</option>
          <option value="done">{t('structure.done')}</option>
        </select>
        {MATERIAL_KINDS.includes(node.kind) && <AiMaterials node={node} label={label} />}
        {child && (
          <Button
            size="small"
            onClick={() =>
              upsert.mutate({
                textbookId,
                parentId: node.id,
                kind: child,
                number:
                  child === 'section'
                    ? `${node.number}.${node.children.filter((c) => c.kind === 'section').length + 1}`
                    : null,
                title: child === 'problem_set' ? 'Exercises' : null,
                numbering: child === 'problem_set' && node.number ? `${node.number}.{n}` : null,
              })
            }
          >
            + {t(`structure.kind_${child}`)}{' '}
            <span className="visually-hidden">{t('structure.inLabel', { label })}</span>
          </Button>
        )}
        <Button
          size="small"
          aria-label={t('structure.deleteLabel', { label })}
          onClick={() => del.mutate({ id: node.id })}
        >
          {t('common.delete')}
        </Button>
      </div>
      {node.children.length > 0 && (
        <ul className="structure-tree">
          {node.children.map((c) => (
            <NodeRow key={c.id} node={c} textbookId={textbookId} depth={depth + 1} />
          ))}
        </ul>
      )}
    </li>
  );
}

export function StructurePage() {
  const { id = '' } = useParams();
  const toast = useToast();
  const tb = useCommand<Textbook[]>('textbook.list', {});
  const tree = useCommand<StructureNode[]>('structure.get', { textbookId: id });
  const book = tb.data?.find((x) => x.id === id);
  const addChapter = useMutationCommand('structure.upsertNode', ['structure.', 'textbook.']);
  const [checked, setChecked] = useState(false);
  const reviewStatus = checked ? 'self_checked' : 'unreviewed';
  const review = book?.structurePackId?.startsWith('review:') ? book.structurePackId.slice(7) : null;
  const sharePack = async () => {
    try {
      saveFile(await call<FilePayload>('structure.exportPack', { textbookId: id, reviewStatus, format: 'hpack' }));
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const exportPack = async () => {
    try {
      const pack = await call('structure.exportPack', { textbookId: id, reviewStatus });
      const url = URL.createObjectURL(new Blob([JSON.stringify(pack, null, 2)], { type: 'application/json' }));
      const a = document.createElement('a');
      a.href = url;
      a.download = `${(book?.book.title ?? 'textbook').replace(/[^\w-]+/g, '-')}.structure.json`;
      a.click();
      URL.revokeObjectURL(url);
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const importPack = async (file: File) => {
    try {
      const payload = file.name.endsWith('.hpack')
        ? { textbookId: id, dataBase64: await fileToBase64(file) }
        : { textbookId: id, pack: JSON.parse(await file.text()) };
      await call('structure.importPack', payload);
      await Promise.all([tree.refetch(), tb.refetch()]);
      toast.show(t('structure.imported'));
    } catch (err) {
      toast.show(err instanceof SyntaxError ? t('structure.badJson') : (err as ApiError).message, { tone: 'error' });
    }
  };
  const nodes = tree.data ?? [];
  return (
    <main className="page">
      <header className="page-header">
        <div className="titles">
          <Link to="/books" className="eyebrow">
            {t('builder.back')}
          </Link>
          <h1>{t('structure.title', { book: book?.book.title ?? '' })}</h1>
        </div>
        <div className="row">
          <Checkbox
            label={t('structure.selfChecked')}
            checked={checked}
            onChange={(e) => setChecked(e.target.checked)}
          />
          <Button onClick={() => void exportPack()} disabled={nodes.length === 0}>
            {t('structure.export')}
          </Button>
          <Button onClick={() => void sharePack()} disabled={nodes.length === 0}>
            {t('structure.share')}
          </Button>
          <label className="btn">
            {t('structure.import')}
            <input
              className="visually-hidden"
              type="file"
              accept="application/json,.json,.hpack"
              onChange={(e) => e.target.files?.[0] && void importPack(e.target.files[0])}
            />
          </label>
          {nodes.length > 0 && (
            <AiAction feature="spaced_review" input={{ textbookId: id }} label={t('structure.reviewAI')} />
          )}
          {nodes.length > 0 && (
            <AiAction feature="decodable_text" input={{ textbookId: id }} label={t('structure.decodableAI')} />
          )}
        </div>
      </header>
      {review && (
        <p className="row">
          <Pill tone={review === 'verified' || review === 'community_reviewed' ? 'success' : 'warn'}>
            {t(`structure.review_${review}`)}
          </Pill>
          <span className="small muted">{t('structure.reviewBody')}</span>
        </p>
      )}
      <QuickEntryForm textbookId={id} hasNodes={nodes.length > 0} />
      <Card title={t('structure.treeTitle')}>
        {nodes.length === 0 ? (
          <>
            <EmptyState>{t('structure.empty')}</EmptyState>
            {tree.data && <TocPhotoAction textbookId={id} />}
          </>
        ) : (
          <ul className="structure-tree">
            {nodes.map((n) => (
              <NodeRow key={n.id} node={n} textbookId={id} depth={0} />
            ))}
          </ul>
        )}
        <div className="row">
          <Button
            onClick={() =>
              addChapter.mutate({
                textbookId: id,
                kind: 'chapter',
                number: String(nodes.filter((n) => n.kind === 'chapter').length + 1),
              })
            }
          >
            + {t('structure.kind_chapter')}
          </Button>
        </div>
        <p className="muted small" style={{ margin: 0 }}>
          {t('books.structureNote')}
        </p>
      </Card>
    </main>
  );
}
