import { useQueryClient } from '@tanstack/react-query';
import { useState, type FormEvent } from 'react';
import { Link } from 'react-router';
import { call, type ApiError } from '../../api/call';
import { useCommand, useHouseholdToday, useMutationCommand } from '../../api/hooks';
import { Button, Card, Dialog, EmptyState, Pill, TextAreaField, useToast } from '../../components';
import { Citations } from '../../components/ai/AiAnswer';
import { has, t } from '../../i18n';
import { saveFile, type FilePayload } from '../../lib/download';
import { clock, parseHm, shortDate } from '../../lib/time';
import { batchUndo, undoBatch, undoCreated } from '../week/undoCreate';

export interface DraftView {
  id: string;
  source: 'ai' | 'plugin';
  featureKey: string;
  pluginId: string | null;
  targetType: string | null;
  targetId: string | null;
  status: string;
  providerId: string | null;
  model: string | null;
  promptVersion: string | null;
  createdAt: string;
  /** The connected AI app that proposed it (MCP), and its name; null name once the app is removed. */
  mcpAppId: string | null;
  mcpAppName: string | null;
  payload?: { op?: string; data?: Record<string, unknown>; meta?: Record<string, unknown> };
}

interface Names {
  features: Record<string, string>;
  plugins: Record<string, string>;
  providers: Record<string, { label: string; local: boolean }>;
}

/** "Accepted.", with Undo when accepting changed the schedule (ADR-158): a block it added (a
 * `create`, or a voice log's `schedule.logDone`, ADR-148) is deleted; a plan of several changes
 * (`batch`) is taken back by the steps the server returned. `res` is `draft.accept`'s result; a
 * `Block` serializes its row flattened, so the new block's id is at the top level. */
function useAcceptedToast() {
  const qc = useQueryClient();
  const toast = useToast();
  return (d: DraftView, res: unknown) => {
    const result = (res as { result?: { id?: unknown } } | undefined)?.result;
    const op = d.payload?.op;
    const schedule = d.targetType === 'schedule';
    const id = result?.id;
    const steps = schedule && op === 'batch' ? batchUndo(result) : [];
    const action =
      schedule && (op === 'log' || op === 'create') && typeof id === 'string'
        ? undoCreated([id], qc, toast)
        : steps.length > 0
          ? undoBatch(steps, qc, toast)
          : undefined;
    toast.show(t('drafts.accepted'), action ? { action } : undefined);
  };
}

const INVALIDATE = [
  'draft.',
  'ai.',
  'today.',
  'schedule.',
  'assignment.',
  'lesson.',
  'portfolio.',
  'comment.',
  'submission.',
  'reading.',
  'rubric.',
  'gradebook.',
  'structure.',
  'textbook.',
  'rhythm.',
];

const time = (iso: string) =>
  new Date(iso).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });

const text = (v: unknown): string | undefined => (typeof v === 'string' ? v : undefined);

/** For a schedule change an AI app proposed: the block before, and after (§3.4 "shown as a diff"). */
function scheduleDiff(d: DraftView): { before: string; after: string } | null {
  const op = d.payload?.op;
  const before = d.payload?.meta?.before as Record<string, unknown> | undefined;
  if (d.targetType !== 'schedule' || (op !== 'update' && op !== 'move') || !before) return null;
  const data = d.payload?.data ?? {};
  const was = { title: text(before.title) ?? '', start: text(before.start) };
  const now =
    op === 'move'
      ? { title: was.title, start: text(data.newStart) ?? was.start }
      : { title: text(data.title) ?? was.title, start: text(data.startAt) ?? was.start };
  const line = (b: { title: string; start?: string }) => (b.start ? `${b.title}, ${time(b.start)}` : b.title);
  return { before: line(was), after: line(now) };
}

/** One change of a `batch` draft as the inbox lists it (`meta.changes`, written by the proposer). */
interface BatchChange {
  op?: string;
  before?: { title?: unknown; start?: unknown };
  after?: { title?: unknown; start?: unknown; repeats?: unknown };
}

/** For a plan of several schedule changes applied together (a `batch` draft, S321): one line per
 * change, or null for any other draft. */
function batchLines(d: DraftView): string[] | null {
  if (d.payload?.op !== 'batch') return null;
  const changes = d.payload?.meta?.changes;
  const at = (v: unknown) => {
    const s = text(v);
    return s ? time(s) : '';
  };
  return (Array.isArray(changes) ? (changes as BatchChange[]) : []).map((c) => {
    const a = c.after ?? {};
    if (c.op === 'move') {
      return `${text(c.before?.title) ?? text(a.title) ?? ''}: ${at(c.before?.start)} → ${at(a.start)}`;
    }
    const what = [text(a.title), text(a.repeats) ?? at(a.start)].filter(Boolean).join(', ');
    return t('drafts.add', { what });
  });
}

/** What the inbox reads from a draft's `meta` (AI features and connected apps write it). */
interface Meta {
  groupId?: string;
  part?: number;
  of?: number;
  summary?: string;
  warnings?: string[];
  unstructured?: boolean;
  /** A page for an outing still ahead: for after the outing on this day (`YYYY-MM-DD`, S326). */
  afterDate?: string;
  /** The day a draft's dates start from (`YYYY-MM-DD`): before today, "Dates have passed" (a
   * catch-up plan's work, S323). */
  staleAfter?: string;
  /** The phonics patterns a decodable story was written with, for the guardian to check (S331). */
  patterns?: string[];
  /** Words a transcription couldn't read (`[?]`), counted by Hearth (S336); for a voice log, the
   * activities Hearth couldn't tell the length of (S348). */
  unclear?: number | string[];
  /** Voice logging (S348): the block's title, the plan's and the said minutes (code), whether it
   * counts toward attendance, and what was heard (on the group's head). */
  title?: string;
  planned?: number;
  said?: number | null;
  minutes?: number;
  note?: string;
  counts?: boolean;
  heard?: string;
  startIsPlaceholder?: boolean;
  lengthOnly?: boolean;
  /** A suggested day rhythm's blocks, earliest first (`HH:MM`; `fixed`: the co-op block code
   * added; S345). */
  blocks?: { start: string; end: string; title: string; who: string; fixed?: boolean }[];
}

/** A voice log's draft (S348): what accepting it does, in words. */
function voiceLine(d: DraftView): string | null {
  const m = (d.payload?.meta ?? {}) as Meta;
  const op = d.payload?.op;
  if (d.targetType !== 'schedule') return null;
  if (op === 'status') return t('drafts.markDone', { title: m.title ?? '' });
  if (op === 'log') return t('drafts.logDone', { title: m.title ?? '', minutes: m.minutes ?? 0 });
  if (op === 'move' && m.lengthOnly) return t('drafts.lengthAsSaid', { title: m.title ?? '', said: m.said ?? 0 });
  return null;
}

/** What a voice log heard, what it couldn't log, and the plan-versus-said line. */
function VoiceDetails({ d, head }: { d: DraftView; head: boolean }) {
  const m = (d.payload?.meta ?? {}) as Meta;
  const unclear = Array.isArray(m.unclear) ? m.unclear.filter((x) => typeof x === 'string') : [];
  return (
    <>
      {m.note === 'lengthDiffers' && typeof m.said === 'number' && (
        <p className="small">{t('drafts.lengthDiffers', { said: m.said, planned: m.planned ?? 0 })}</p>
      )}
      {head && m.heard && (
        <blockquote className="small draft-heard" data-sensitive>
          {t('drafts.heard', { text: m.heard })}
        </blockquote>
      )}
      {head && unclear.length > 0 && <p className="small">{t('drafts.notLogged', { list: unclear.join(', ') })}</p>}
    </>
  );
}

/** One node of a structure draft's pack (`hearth-structure/1`, S343). */
interface PackNode {
  kind?: unknown;
  number?: unknown;
  title?: unknown;
  page_from?: unknown;
  page_to?: unknown;
  children?: unknown;
}

const packNodes = (v: unknown): PackNode[] => (Array.isArray(v) ? (v as PackNode[]) : []);

function countNodes(list: PackNode[]): number {
  return list.reduce((n, x) => n + 1 + countNodes(packNodes(x.children)), 0);
}

/** "4.3 Fractions · pp. 25–31": the line for one entry; its pages are Hearth's own count. */
function outlineLine(x: PackNode): string {
  const num = (v: unknown) => (typeof v === 'number' ? v : undefined);
  const from = num(x.page_from);
  const to = num(x.page_to);
  const pages =
    from === undefined ? undefined : to === undefined ? t('drafts.page', { from }) : t('drafts.pages', { from, to });
  const name = [text(x.number), text(x.title)].filter(Boolean).join(' ');
  return [name, pages].filter(Boolean).join(' · ');
}

function Outline({ nodes }: { nodes: PackNode[] }) {
  return (
    <ul>
      {nodes.map((x, n) => (
        <li key={n}>
          {outlineLine(x)}
          {packNodes(x.children).length > 0 && <Outline nodes={packNodes(x.children)} />}
        </li>
      ))}
    </ul>
  );
}

/** A textbook structure read from photos of its contents page (S343): the outline accepting
 * imports, indented as the tree. */
function StructureDetails({ d }: { d: DraftView }) {
  const pack = d.payload?.data?.pack as { nodes?: unknown } | undefined;
  const nodes = packNodes(pack?.nodes);
  if (nodes.length === 0) return null;
  return (
    <details className="draft-text">
      <summary>{t('drafts.outline', { n: countNodes(nodes) })}</summary>
      <Outline nodes={nodes} />
    </details>
  );
}

const metaOf = (d: DraftView): Meta => (d.payload?.meta ?? {}) as Meta;

/** Whether a draft's dates have passed: its `meta.staleAfter` is before `today` (both `YYYY-MM-DD`,
 * the household's date; ISO dates compare as text). Missing or not a date: no. */
export function datesPassed(m: { staleAfter?: unknown }, today: string): boolean {
  return typeof m.staleAfter === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(m.staleAfter) && m.staleAfter < today;
}

/** A suggested day rhythm (S345): how the day flows, then a line per block. Accepting saves it under
 * Day rhythms; it goes on the calendar only when the guardian applies it. */
function RhythmDetails({ d }: { d: DraftView }) {
  const m = metaOf(d);
  const blocks = (Array.isArray(m.blocks) ? m.blocks : []).filter(
    (b) => typeof b?.start === 'string' && typeof b?.end === 'string',
  );
  return (
    <>
      {m.summary && <p>{m.summary}</p>}
      {blocks.length > 0 && (
        <details className="draft-text">
          <summary>{t('drafts.rhythmBlocks', { n: blocks.length })}</summary>
          <ul>
            {blocks.map((b, i) => (
              <li key={i}>{`${clock(parseHm(b.start))}–${clock(parseHm(b.end))} · ${b.title} · ${b.who}`}</li>
            ))}
          </ul>
        </details>
      )}
      <p className="small">{t('drafts.rhythmApply')}</p>
    </>
  );
}

/** A rubric draft's criteria as sections (S330): one per criterion, a line per level with its points. */
function rubricSections(data: Record<string, unknown>) {
  if (!Array.isArray(data.criteria)) return undefined;
  return (data.criteria as { label?: unknown; levels?: unknown }[]).map((c) => ({
    heading: text(c?.label),
    body: (Array.isArray(c?.levels) ? (c.levels as { label?: unknown; points?: unknown; descriptor?: unknown }[]) : [])
      .map((l) => {
        const points = typeof l?.points === 'number' ? ` (${t('drafts.points', { n: l.points })})` : '';
        const descriptor = text(l?.descriptor);
        return `${text(l?.label) ?? ''}${points}${descriptor ? `: ${descriptor}` : ''}`;
      })
      .join('\n'),
  }));
}

/** A vocabulary list's cards as sections (S332): the word, its meaning and the example sentence, so
 * the guardian reads everything the cards will say before accepting. */
function vocabularySections(data: Record<string, unknown>) {
  if (data.kind !== 'vocabulary' || !Array.isArray(data.cards)) return undefined;
  return (data.cards as { term?: unknown; meaning?: unknown; example?: unknown }[]).map((c) => {
    const example = text(c?.example)?.trim();
    return {
      heading: text(c?.term),
      body: [text(c?.meaning), example ? t('drafts.example', { text: example }) : undefined].filter(Boolean).join('\n'),
    };
  });
}

/** A worksheet's layout as sections (S333): the worked example, then each section's problems,
 * numbered on through the sheet as it prints. */
function worksheetSections(data: Record<string, unknown>) {
  if (data.kind !== 'worksheet' || !Array.isArray(data.sections)) return undefined;
  const out: { heading?: string; body?: string }[] = [];
  const ex = (data.example ?? {}) as { problem?: unknown; solution?: unknown };
  const problem = text(ex.problem);
  if (problem) {
    const solution = text(ex.solution);
    out.push({
      heading: t('drafts.workedExample'),
      body: [problem, solution ? t('drafts.solution', { text: solution }) : undefined].filter(Boolean).join('\n'),
    });
  }
  let n = 0;
  for (const sec of data.sections as { heading?: unknown; items?: unknown }[]) {
    const items = Array.isArray(sec?.items)
      ? (sec.items as unknown[]).filter((i): i is string => typeof i === 'string')
      : [];
    out.push({ heading: text(sec?.heading), body: items.map((i) => `${++n}. ${i}`).join('\n') });
  }
  return out;
}

/** A draft's text to read before accepting: its body, sections or prompt (documents, messages,
 * feedback, reading checks), a rubric's criteria, a vocabulary list's cards, or null when it has
 * none. */
function preview(d: DraftView) {
  const data = d.payload?.data ?? {};
  const cards = d.targetType === 'documents' ? vocabularySections(data) : undefined;
  const sheet = d.targetType === 'documents' ? worksheetSections(data) : undefined;
  // A vocabulary list's body ("term — meaning" lines) repeats its cards, so the cards show instead.
  const body = cards ? undefined : text(data.body);
  const prompt = text(data.prompt);
  const sections =
    cards ??
    sheet ??
    (d.targetType === 'rubrics' ? rubricSections(data) : undefined) ??
    (Array.isArray(data.sections)
      ? (data.sections as { heading?: unknown; body?: unknown }[]).map((x) => ({
          heading: text(x?.heading),
          body: text(x?.body),
        }))
      : undefined);
  const charts = Array.isArray(data.charts)
    ? (data.charts as { studentId?: unknown; title?: unknown }[])
        .map((c) => ({ studentId: text(c?.studentId), title: text(c?.title) }))
        .filter((c): c is { studentId: string; title: string } => !!c.studentId && !!c.title)
    : [];
  return body || prompt || sections ? { body, prompt, sections, charts, data } : null;
}

/** One line about what a draft would do: its title, subject or caption, or its fields. A body
 * shows under "Show text" instead; a draft with none of these shows its `meta.summary` (S335). */
function summary(d: DraftView): string {
  const data = d.payload?.data ?? {};
  const keys = preview(d) ? ['title', 'subject', 'caption', 'name'] : ['title', 'subject', 'caption', 'name', 'body'];
  const pick = keys.map((k) => data[k]).find((v) => typeof v === 'string');
  if (typeof pick === 'string') return pick;
  return preview(d) || text(metaOf(d).summary) ? '' : Object.keys(data).slice(0, 4).join(', ');
}

/** Drafts of one group (one AI answer) together, in part order; otherwise newest first. */
function grouped(drafts: DraftView[]): DraftView[] {
  const out: DraftView[] = [];
  const placed = new Set<string>();
  for (const d of drafts) {
    if (placed.has(d.id)) continue;
    const g = metaOf(d).groupId;
    const members = g
      ? drafts.filter((x) => metaOf(x).groupId === g).sort((a, b) => (metaOf(a).part ?? 0) - (metaOf(b).part ?? 0))
      : [d];
    for (const m of members) {
      placed.add(m.id);
      out.push(m);
    }
  }
  return out;
}

/** One rubric line of a feedback draft (`meta.criteria`, S334; connected apps send fewer fields). */
interface FeedbackLine {
  label?: unknown;
  levelLabel?: unknown;
  score?: unknown;
  points?: unknown;
  comment?: unknown;
  evidence?: unknown;
}

/** A feedback draft's suggested score and, per rubric line, the suggestion with its quotes (S334).
 * The score is for the guardian only: accepting adds the comment and never sets a grade. */
function FeedbackDetails({ d }: { d: DraftView }) {
  const m = d.payload?.meta ?? {};
  const num = (v: unknown) => (typeof v === 'number' ? v : undefined);
  const score = num(m.suggestedScore);
  const max = num(m.maxScore);
  const lines = Array.isArray(m.criteria) ? (m.criteria as FeedbackLine[]) : [];
  return (
    <>
      {score !== undefined && max !== undefined && (
        <p className="small">{t('drafts.suggestedScore', { score, max })}</p>
      )}
      {lines.length > 0 && (
        <details className="draft-text">
          <summary>{t('drafts.criteria', { n: lines.length })}</summary>
          <ul>
            {lines.map((c, n) => {
              const s = num(c.score);
              const p = num(c.points);
              const quotes = Array.isArray(c.evidence)
                ? (c.evidence as unknown[]).filter((q): q is string => typeof q === 'string')
                : [];
              return (
                <li key={n}>
                  {[text(c.label), text(c.levelLabel), s !== undefined && p !== undefined ? `${s}/${p}` : undefined]
                    .filter(Boolean)
                    .join(' · ')}
                  {text(c.comment) && <>: {text(c.comment)}</>}
                  {quotes.map((q, i) => (
                    <span key={i}>
                      {' '}
                      <q data-student-work>{q}</q>
                    </span>
                  ))}
                </li>
              );
            })}
          </ul>
        </details>
      )}
    </>
  );
}

/** One problem of an answers draft (`meta.read` / `meta.unsure`, S335). */
interface ReadLine {
  label?: unknown;
  value?: unknown;
  readAs?: unknown;
}

/** What AI read from the photos of turned-in work (S335): the clear answers accepting records, and
 * the ones left for the guardian to check by hand. The model's confidence is never shown. */
function AnswersDetails({ d }: { d: DraftView }) {
  const m = d.payload?.meta ?? {};
  const read = Array.isArray(m.read) ? (m.read as ReadLine[]) : [];
  const unsure = Array.isArray(m.unsure) ? (m.unsure as ReadLine[]) : [];
  if (read.length + unsure.length === 0) return null;
  return (
    <div className="table-scroll">
      <table className="data-table">
        <caption className="visually-hidden">{t('drafts.answersRead')}</caption>
        <thead>
          <tr>
            <th scope="col">{t('student.problem')}</th>
            <th scope="col">{t('drafts.readAs')}</th>
            <th scope="col">{t('drafts.sure')}</th>
          </tr>
        </thead>
        <tbody>
          {read.map((r, n) => (
            <tr key={`read-${n}`}>
              <th scope="row">{text(r.label)}</th>
              <td data-student-work>{text(r.value)}</td>
              <td>
                <Pill tone="success">{t('drafts.readClearly')}</Pill>
              </td>
            </tr>
          ))}
          {unsure.map((u, n) => (
            <tr key={`unsure-${n}`}>
              <th scope="row">{text(u.label)}</th>
              <td data-student-work>{text(u.readAs) ?? '—'}</td>
              <td>
                <Pill tone="warn">{t('drafts.checkByHand')}</Pill>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Drafts whose text is a child's own work, read by AI (narrations, handwriting, photo answers). */
const STUDENT_WORK_DRAFTS = ['narration_transcription', 'handwriting', 'photo_answers'];

/** "Show text": a draft's text to read before accepting (or a kept document's, before printing). */
function DraftText({ pv, feature }: { pv: NonNullable<ReturnType<typeof preview>>; feature?: string }) {
  // What a child wrote or said, read by AI: never translated (S355).
  const work = feature !== undefined && STUDENT_WORK_DRAFTS.includes(feature);
  return (
    <details className="draft-text" data-student-work={work ? '' : undefined}>
      <summary>{t('drafts.showText')}</summary>
      {pv.prompt && <p>{pv.prompt}</p>}
      {pv.body && <p>{pv.body}</p>}
      {/* The records an answer cites, or the sources it rests on (S340). */}
      <Citations data={pv.data} />
      {pv.sections?.map((x, n) => (
        <div key={n}>
          {x.heading && <h4>{x.heading}</h4>}
          {x.body && <p>{x.body}</p>}
        </div>
      ))}
      {pv.charts.length > 0 && (
        <>
          <h4>{t('drafts.charts')}</h4>
          <ul className="plain-list">
            {pv.charts.map((c, n) => (
              <li key={n}>
                <Link to={`/progress?student=${encodeURIComponent(c.studentId)}&range=weeks4`}>{c.title}</Link>
              </li>
            ))}
          </ul>
        </>
      )}
    </details>
  );
}

/** The PDF of an accepted document draft (`draft.pdf`, S333). */
interface PrintedDraft extends FilePayload {
  /** Characters the PDF fonts can't show (printed as "?"). */
  unprintable?: string[];
}

/** Documents the guardian accepted (worksheets, answer sheets, vocabulary cards, texts), each with
 * its text and "Print (PDF)". Only accepted documents print; nothing pending ever does (S333). */
function KeptDocuments() {
  const accepted = useCommand<DraftView[]>('draft.list', { status: 'accepted' });
  const edited = useCommand<DraftView[]>('draft.list', { status: 'edited' });
  const toast = useToast();
  const [printing, setPrinting] = useState<string | null>(null);
  const docs = [...(accepted.data ?? []), ...(edited.data ?? [])]
    .filter((d) => d.targetType === 'documents')
    .sort((a, b) => b.createdAt.localeCompare(a.createdAt));
  const print = async (d: DraftView) => {
    setPrinting(d.id);
    try {
      const f = await call<PrintedDraft>('draft.pdf', { id: d.id });
      saveFile(f);
      if (f.unprintable?.length) {
        toast.show(t('drafts.unprintable', { list: f.unprintable.join(' ') }), { tone: 'info' });
      }
    } catch (e) {
      toast.show((e as ApiError).message, { tone: 'error' });
    } finally {
      setPrinting(null);
    }
  };
  const loading = accepted.isPending || edited.isPending;
  return (
    <section className="stack" aria-labelledby="kept-documents">
      <h3 id="kept-documents">{t('drafts.kept')}</h3>
      <p className="small muted">{t('drafts.keptHint')}</p>
      {loading && <p className="muted">{t('common.loading')}</p>}
      {!loading && docs.length === 0 && <EmptyState>{t('drafts.keptNone')}</EmptyState>}
      {docs.length > 0 && (
        <ul className="plain-list stack" aria-label={t('drafts.kept')}>
          {docs.map((d) => {
            const title = text(d.payload?.data?.title) ?? d.featureKey;
            const pv = preview(d);
            return (
              <li key={d.id} className="draft-card">
                <article aria-label={title}>
                  <h4>{title}</h4>
                  {pv && <DraftText pv={pv} feature={d.featureKey} />}
                  <p className="small muted">{time(d.createdAt)}</p>
                  <Button size="small" disabled={printing === d.id} onClick={() => void print(d)}>
                    {t('drafts.print')}
                    <span className="visually-hidden">{`: ${title}`}</span>
                  </Button>
                </article>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

/** The drafts inbox (AI_INTEGRATION §7, AISettings.dc.html): everything AI or a plugin proposes waits
 * here; accepting applies it through the normal command, editing first if you like. */
export function DraftsInbox({ names }: { names?: Names }) {
  const list = useCommand<DraftView[]>('draft.list', { status: 'pending' });
  const accept = useMutationCommand('draft.accept', INVALIDATE);
  const discard = useMutationCommand('draft.discard', INVALIDATE);
  const toast = useToast();
  const accepted = useAcceptedToast();
  const today = useHouseholdToday();
  const [editing, setEditing] = useState<DraftView | null>(null);
  const [kept, setKept] = useState(false);
  const fail = (e: unknown) => toast.show((e as ApiError).message, { tone: 'error' });
  const drafts = grouped(list.data ?? []);
  const pluginName = (d: DraftView) => names?.plugins[d.pluginId ?? ''] ?? d.pluginId ?? d.featureKey;
  // A plugin tool an AI app called (ADR-172): the plugin wrote it, so both are named.
  const what = (d: DraftView) => {
    if (!d.mcpAppId) return d.source === 'plugin' ? pluginName(d) : (names?.features[d.featureKey] ?? d.featureKey);
    const app = d.mcpAppName ?? t('drafts.removedApp');
    return d.source === 'plugin'
      ? t('drafts.fromAppViaPlugin', { app, plugin: pluginName(d) })
      : t('drafts.fromApp', { app });
  };
  const meta = (d: DraftView) => {
    const p = d.providerId ? names?.providers[d.providerId] : undefined;
    return [
      p
        ? `${p.local ? t('drafts.local') : t('drafts.cloud')} · ${p.label}`
        : d.providerId?.startsWith('speech:')
          ? `${t('drafts.local')} · ${t('aiSettings.speech.onThis', { engine: d.providerId.slice(7) })}`
          : null,
      d.model,
      d.promptVersion ? t('drafts.prompt', { v: d.promptVersion.split('@')[1] ?? d.promptVersion }) : null,
      metaOf(d).groupId && metaOf(d).part
        ? t('drafts.part', { part: metaOf(d).part ?? 0, of: metaOf(d).of ?? 0 })
        : null,
      time(d.createdAt),
    ]
      .filter(Boolean)
      .join(' · ');
  };
  return (
    <Card title={t('drafts.title')}>
      <p className="small muted">{t('drafts.pending', { n: drafts.length })}</p>
      {list.data && drafts.length === 0 && <EmptyState>{t('drafts.clear')}</EmptyState>}
      {list.isPending && <p className="muted">{t('common.loading')}</p>}
      {drafts.length > 0 && (
        <ul className="plain-list stack" aria-label={t('drafts.title')}>
          {drafts.map((d, i) => {
            const title = what(d);
            const diff = scheduleDiff(d);
            const m = metaOf(d);
            const startsGroup = !!m.groupId && (i === 0 || metaOf(drafts[i - 1]).groupId !== m.groupId);
            const batch = batchLines(d);
            // A batch's own summary is its line, unless it heads its group and shows there already.
            // A draft with no title of its own (a reading check, S329) shows its summary, unless its
            // group's heading already does.
            const line = batch
              ? startsGroup
                ? ''
                : (m.summary ?? '')
              : summary(d) || (m.groupId ? '' : (m.summary ?? ''));
            const pv = preview(d);
            const voice = d.featureKey === 'voice_logging' ? voiceLine(d) : null;
            const voiceHead = !m.groupId || startsGroup;
            // A rubric for an assignment that already has one replaces it when accepted (S330).
            const replaces =
              d.targetType === 'rubrics'
                ? text((d.payload?.meta?.before as { rubric?: unknown } | undefined)?.rubric)
                : undefined;
            const warnings = [
              ...new Set(
                [...(m.warnings ?? []), ...(datesPassed(m, today) ? ['dates_passed'] : [])]
                  .filter((w) => has(`drafts.warning.${w}`))
                  .map((w) => t(`drafts.warning.${w}`)),
              ),
            ];
            return (
              <li key={d.id} className="draft-card">
                <article aria-labelledby={`draft-${d.id}`}>
                  {startsGroup && m.summary && <p className="draft-group">{m.summary}</p>}
                  <div className="row wrap">
                    <h3 id={`draft-${d.id}`}>{title}</h3>
                    <Pill tone="primary">{d.source === 'plugin' ? t('drafts.pluginDraft') : t('drafts.aiDraft')}</Pill>
                    {warnings.map((w) => (
                      <Pill key={w} tone="warn">
                        {w}
                      </Pill>
                    ))}
                    {m.unstructured && <Pill tone="neutral">{t('drafts.plainText')}</Pill>}
                    {typeof m.unclear === 'number' && m.unclear > 0 && (
                      <Pill tone="warn">{t('drafts.unclear', { n: m.unclear })}</Pill>
                    )}
                    {voice && m.counts && <Pill tone="success">{t('drafts.countsAttendance')}</Pill>}
                    {voice && m.startIsPlaceholder && <Pill tone="neutral">{t('drafts.startPlaceholder')}</Pill>}
                    {m.afterDate && /^\d{4}-\d{2}-\d{2}$/.test(m.afterDate) && (
                      <Pill tone="warn">{t('drafts.afterOuting', { date: shortDate(m.afterDate) })}</Pill>
                    )}
                  </div>
                  {voice ? (
                    <p>{voice}</p>
                  ) : diff ? (
                    <p>
                      {t('drafts.before', { what: diff.before })} → {t('drafts.after', { what: diff.after })}
                    </p>
                  ) : (
                    line && <p>{line}</p>
                  )}
                  {voice !== null && <VoiceDetails d={d} head={voiceHead} />}
                  {replaces && <p className="small">{t('drafts.replacesRubric', { title: replaces })}</p>}
                  {Array.isArray(m.patterns) && m.patterns.length > 0 && (
                    <p className="small">
                      {t('drafts.patterns', { list: m.patterns.filter((x) => typeof x === 'string').join(', ') })}
                    </p>
                  )}
                  {batch && batch.length > 0 && (
                    <details className="draft-text">
                      <summary>{t('drafts.changes', { n: batch.length })}</summary>
                      <ul>
                        {batch.map((x, n) => (
                          <li key={n}>{x}</li>
                        ))}
                      </ul>
                    </details>
                  )}
                  {pv && <DraftText pv={pv} feature={d.featureKey} />}
                  {d.targetType === 'feedback' && <FeedbackDetails d={d} />}
                  {d.targetType === 'answers' && <AnswersDetails d={d} />}
                  {d.targetType === 'structure' && <StructureDetails d={d} />}
                  {d.targetType === 'rhythms' && <RhythmDetails d={d} />}
                  <p className="small muted">{meta(d)}</p>
                  <div className="row wrap">
                    <Button
                      size="small"
                      variant="primary"
                      onClick={() =>
                        accept.mutate({ id: d.id }, { onSuccess: (res) => accepted(d, res), onError: fail })
                      }
                    >
                      {t('drafts.accept')}
                      <span className="visually-hidden">{`: ${title}`}</span>
                    </Button>
                    <Button size="small" onClick={() => setEditing(d)}>
                      {t('drafts.edit')}
                      <span className="visually-hidden">{`: ${title}`}</span>
                    </Button>
                    <Button
                      size="small"
                      onClick={() =>
                        discard.mutate(
                          { id: d.id },
                          { onSuccess: () => toast.show(t('drafts.discarded')), onError: fail },
                        )
                      }
                    >
                      {t('drafts.discard')}
                      <span className="visually-hidden">{`: ${title}`}</span>
                    </Button>
                  </div>
                </article>
              </li>
            );
          })}
        </ul>
      )}
      <div>
        <Button size="small" aria-expanded={kept} onClick={() => setKept((v) => !v)}>
          {kept ? t('drafts.hideKept') : t('drafts.showKept')}
        </Button>
      </div>
      {kept && <KeptDocuments />}
      {editing && <EditDraft d={editing} onClose={() => setEditing(null)} />}
    </Card>
  );
}

/** Edit a draft's fields (as JSON) before accepting it. */
function EditDraft({ d, onClose }: { d: DraftView; onClose: () => void }) {
  const accept = useMutationCommand('draft.accept', INVALIDATE);
  const accepted = useAcceptedToast();
  const [text, setText] = useState(JSON.stringify(d.payload?.data ?? {}, null, 2));
  const [error, setError] = useState<string | null>(null);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    let data: unknown;
    try {
      data = JSON.parse(text);
    } catch {
      setError(t('drafts.notJson'));
      return;
    }
    accept.mutate(
      { id: d.id, data },
      {
        onSuccess: (res) => {
          accepted(d, res);
          onClose();
        },
        onError: (er) => setError((er as ApiError).message),
      },
    );
  };
  return (
    <Dialog open title={t('drafts.editTitle')} onClose={onClose}>
      <form onSubmit={submit} className="stack">
        <TextAreaField
          label={t('drafts.fields')}
          rows={12}
          value={text}
          onChange={(e) => setText(e.target.value)}
          error={error}
        />
        <div className="dialog-actions">
          <Button type="button" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" variant="primary">
            {t('drafts.acceptEdited')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
