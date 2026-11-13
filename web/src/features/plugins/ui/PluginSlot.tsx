import { useParams } from 'react-router';
import type { ApiError } from '../../../api/call';
import { useCommand } from '../../../api/hooks';
import { Card, EmptyState } from '../../../components';
import { t } from '../../../i18n';
import { PluginDocument, type ActionHandler } from './PluginDocument';

/** A view a plugin contributes to a slot (Plugin API v1 §8). */
export interface Contribution {
  pluginId: string;
  pluginName: string;
  slot: 'sidebar' | 'today_card' | 'progress.report' | 'student_tab';
  view: string;
  title: string;
}

/** Actions run in S250; until a handler is given, buttons do nothing. */
const noAction: ActionHandler = () => undefined;

/** One contributed view: rendered by Hearth from the plugin's UI document. */
export function PluginView({
  c,
  params = {},
  onAction = noAction,
  headingLevel = 3,
}: {
  c: Contribution;
  params?: Record<string, unknown>;
  onAction?: ActionHandler;
  headingLevel?: 2 | 3;
}) {
  const doc = useCommand<unknown>(
    'plugin.render',
    { pluginId: c.pluginId, slot: c.slot, view: c.view, params },
    { retry: false, staleTime: 30_000 },
  );
  if (doc.isPending) return <p className="muted small">{t('common.loading')}</p>;
  if (doc.error) {
    return (
      <div className="plugin-doc-error" role="alert">
        {t('pluginUi.failed', { name: c.pluginName, why: (doc.error as ApiError).message })}
      </div>
    );
  }
  return <PluginDocument doc={doc.data} onAction={onAction} headingLevel={headingLevel} />;
}

/** Every view plugins contribute to `slot`, each in its own card with the plugin named. */
export function PluginSlot({
  slot,
  params,
  onAction,
}: {
  slot: Contribution['slot'];
  params?: Record<string, unknown>;
  onAction?: (c: Contribution) => ActionHandler;
}) {
  const list = useCommand<Contribution[]>('plugin.slots', { slot }, { staleTime: 60_000 });
  if (!list.data?.length) return null;
  return (
    <>
      {list.data.map((c) => (
        <Card key={`${c.pluginId}/${c.view}`} className="plugin-card" as="aside">
          <p className="overline">{t('pluginUi.from', { name: c.pluginName })}</p>
          <PluginView c={c} params={params} onAction={onAction?.(c)} />
        </Card>
      ))}
    </>
  );
}

/** Progress → reports from plugins (the Progress screen arrives in Phase 21). */
export function PluginReports({ studentId }: { studentId?: string }) {
  return <PluginSlot slot="progress.report" params={studentId ? { student_id: studentId } : {}} />;
}

/** Sidebar links to plugin pages. */
export function usePluginPages() {
  return useCommand<Contribution[]>('plugin.slots', { slot: 'sidebar' }, { staleTime: 60_000 }).data ?? [];
}

export const pluginPagePath = (c: Pick<Contribution, 'pluginId' | 'view'>) =>
  `/plugins/view/${encodeURIComponent(c.pluginId)}/${encodeURIComponent(c.view)}`;

/** `/plugins/view/:pluginId/:view`: a plugin's own page from the sidebar. */
export function PluginPage() {
  const { pluginId = '', view = '' } = useParams();
  const pages = useCommand<Contribution[]>('plugin.slots', { slot: 'sidebar' });
  const c = pages.data?.find((p) => p.pluginId === pluginId && p.view === view);
  return (
    <main className="page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">{t('pluginUi.from', { name: c?.pluginName ?? pluginId })}</span>
          <h1>{c?.title ?? t('pluginUi.page')}</h1>
        </div>
      </header>
      {pages.data && !c && <EmptyState>{t('pluginUi.missing')}</EmptyState>}
      {c && (
        <Card>
          <PluginView c={c} headingLevel={2} />
        </Card>
      )}
    </main>
  );
}
