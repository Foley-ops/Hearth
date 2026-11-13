import { useState, type FormEvent } from 'react';
import type { ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, Dialog, EmptyState, Pill, TextAreaField, useToast } from '../../components';
import { t } from '../../i18n';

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

/** One line about what a draft would do: its title, subject or caption, or its fields. */
function summary(d: DraftView): string {
  const data = d.payload?.data ?? {};
  const pick = ['title', 'subject', 'caption', 'name', 'body'].map((k) => data[k]).find((v) => typeof v === 'string');
  if (typeof pick === 'string') return pick;
  return Object.keys(data).slice(0, 4).join(', ');
}

/** The drafts inbox (AI_INTEGRATION §7, AISettings.dc.html): everything AI or a plugin proposes waits
 * here; accepting applies it through the normal command, editing first if you like. */
export function DraftsInbox({ names }: { names?: Names }) {
  const list = useCommand<DraftView[]>('draft.list', { status: 'pending' });
  const accept = useMutationCommand('draft.accept', INVALIDATE);
  const discard = useMutationCommand('draft.discard', INVALIDATE);
  const toast = useToast();
  const [editing, setEditing] = useState<DraftView | null>(null);
  const fail = (e: unknown) => toast.show((e as ApiError).message, { tone: 'error' });
  const drafts = list.data ?? [];
  const what = (d: DraftView) =>
    d.mcpAppId
      ? t('drafts.fromApp', { app: d.mcpAppName ?? t('drafts.removedApp') })
      : d.source === 'plugin'
        ? (names?.plugins[d.pluginId ?? ''] ?? d.pluginId ?? d.featureKey)
        : (names?.features[d.featureKey] ?? d.featureKey);
  const meta = (d: DraftView) => {
    const p = d.providerId ? names?.providers[d.providerId] : undefined;
    return [
      p ? `${p.local ? t('drafts.local') : t('drafts.cloud')} · ${p.label}` : null,
      d.model,
      d.promptVersion ? t('drafts.prompt', { v: d.promptVersion.split('@')[1] ?? d.promptVersion }) : null,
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
          {drafts.map((d) => {
            const title = what(d);
            const diff = scheduleDiff(d);
            return (
              <li key={d.id} className="draft-card">
                <article aria-labelledby={`draft-${d.id}`}>
                  <div className="row wrap">
                    <h3 id={`draft-${d.id}`}>{title}</h3>
                    <Pill tone="primary">{d.source === 'plugin' ? t('drafts.pluginDraft') : t('drafts.aiDraft')}</Pill>
                  </div>
                  {diff ? (
                    <p>
                      {t('drafts.before', { what: diff.before })} → {t('drafts.after', { what: diff.after })}
                    </p>
                  ) : (
                    <p>{summary(d)}</p>
                  )}
                  <p className="small muted">{meta(d)}</p>
                  <div className="row wrap">
                    <Button
                      size="small"
                      variant="primary"
                      onClick={() =>
                        accept.mutate(
                          { id: d.id },
                          { onSuccess: () => toast.show(t('drafts.accepted')), onError: fail },
                        )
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
      {editing && <EditDraft d={editing} onClose={() => setEditing(null)} />}
    </Card>
  );
}

/** Edit a draft's fields (as JSON) before accepting it. */
function EditDraft({ d, onClose }: { d: DraftView; onClose: () => void }) {
  const accept = useMutationCommand('draft.accept', INVALIDATE);
  const toast = useToast();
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
        onSuccess: () => {
          toast.show(t('drafts.accepted'));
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
