import { useParams } from 'react-router';
import type { ApiError } from '../../../api/call';
import { useCommand } from '../../../api/hooks';
import { Card, EmptyState } from '../../../components';
import { t } from '../../../i18n';
import { PluginDocument } from './PluginDocument';
import { findAction, usePluginAction, type PluginAction } from './usePluginAction';

/** A view a plugin contributes to a slot (Plugin API v1 §8). */
export interface Contribution {
  pluginId: string;
  pluginName: string;
  slot: 'sidebar' | 'today_card' | 'progress.report' | 'student_tab';
  view: string;
  title: string;
  actions: PluginAction[];
}

/** One contributed view: rendered by Hearth from the plugin's UI document; its buttons and forms run the plugin's actions. */
export function PluginView({
  c,
  params = {},
  headingLevel = 3,
}: {
  c: Contribution;
  params?: Record<string, unknown>;
  headingLevel?: 2 | 3;
}) {
  const action = usePluginAction();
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
  return (
    <>
      <PluginDocument
        doc={doc.data}
        headingLevel={headingLevel}
        onAction={(id, p) => action.run(c.pluginId, findAction(c.actions, id), { ...params, ...p })}
      />
      {action.dialog}
    </>
  );
}

/** Every view plugins contribute to `slot`, each in its own card with the plugin named. */
export function PluginSlot({
  slot,
  params,
  heading,
}: {
  slot: Contribution['slot'];
  params?: Record<string, unknown>;
  /** A section heading, shown only when some plugin fills the slot. */
  heading?: string;
}) {
  const list = useCommand<Contribution[]>('plugin.slots', { slot }, { staleTime: 60_000 });
  if (!list.data?.length) return null;
  const cards = list.data.map((c) => (
    <Card key={`${c.pluginId}/${c.view}`} className="plugin-card" as="aside">
      <p className="overline">{t('pluginUi.from', { name: c.pluginName })}</p>
      <PluginView c={c} params={params} />
    </Card>
  ));
  if (!heading) return <>{cards}</>;
  return (
    <section className="progress-section" aria-labelledby={`slot-${slot}-h`}>
      <h2 id={`slot-${slot}-h`}>{heading}</h2>
      {cards}
    </section>
  );
}

/** Progress → reports from plugins (the `progress.report` slot), for the student on screen. */
export function PluginReports({ studentId }: { studentId?: string }) {
  return (
    <PluginSlot
      slot="progress.report"
      params={studentId ? { student_id: studentId } : {}}
      heading={t('pluginUi.moreReports')}
    />
  );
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
