import { useState } from 'react';
import { call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, Dialog, EmptyState, useToast } from '../../components';
import { t } from '../../i18n';
import { fileToBase64 } from '../../lib/download';
import { InstallDialog, type Preview } from './InstallDialog';
import { usePluginAction, type PluginAction } from './ui/usePluginAction';
import './plugins.css';

export interface PackView {
  id: string;
  name: string;
  version: string;
  api: string;
  kind: 'content' | 'code';
  enabled: boolean;
  paused: boolean;
  description: string;
  authors: string[];
  license: string | null;
  provides: string[];
  granted: string[];
  requested: string[];
  events: string[];
  actions: PluginAction[];
  /** The manifest declares a `config_schema` (Settings → Plugins shows its settings form). */
  hasConfig?: boolean;
  /** The manifest offers its actions to AI apps (`mcp.expose_actions`, Plugin API §9). */
  exposesActions?: boolean;
  /** The guardian's "Allow in AI apps" switch (ADR-172); off by default. */
  aiAppsAllowed?: boolean;
  pending: { version: string; blob: string; requested: string[]; added: string[] } | null;
  signature: { status?: string };
  installedAt: string;
  updatedAt: string;
}

export interface UninstallSummary {
  pluginId: string;
  name: string;
  removes: Record<string, number>;
  keeps: Record<string, string[]>;
}

const INVALIDATE = ['pack.', 'library.', 'schedule.', 'course.', 'template.', 'assessment.', 'category.'];

function UninstallDialog({
  summary,
  onClose,
  onDone,
}: {
  summary: UninstallSummary;
  onClose: () => void;
  onDone: () => void;
}) {
  const toast = useToast();
  const uninstall = useMutationCommand('pack.uninstall', INVALIDATE);
  const removes = Object.entries(summary.removes);
  const keeps = Object.entries(summary.keeps);
  return (
    <Dialog open title={t('plugins.uninstallTitle', { title: summary.name })} onClose={onClose}>
      {removes.length > 0 ? (
        <>
          <p>{t('plugins.uninstallRemoves')}</p>
          <ul>
            {removes.map(([k, n]) => (
              <li key={k}>{t(`plugins.removes_${k}`, { n })}</li>
            ))}
          </ul>
        </>
      ) : (
        <p>{t('plugins.uninstallNothing')}</p>
      )}
      {keeps.length > 0 && (
        <>
          <p>{t('plugins.uninstallKeeps')}</p>
          <ul>
            {keeps.map(([k, names]) => (
              <li key={k}>
                {t(`plugins.keeps_${k}`)}: {names.join(', ')}
              </li>
            ))}
          </ul>
        </>
      )}
      <div className="row">
        <Button
          variant="danger"
          onClick={() =>
            uninstall.mutate(
              { id: summary.pluginId, confirm: true },
              {
                onSuccess: () => {
                  toast.show(t('plugins.uninstalled', { title: summary.name }));
                  onDone();
                },
                onError: (e) => toast.show(e.message, { tone: 'error' }),
              },
            )
          }
        >
          {t('plugins.uninstallConfirm')}
        </Button>
        <Button onClick={onClose}>{t('common.cancel')}</Button>
      </div>
    </Dialog>
  );
}

/** `/plugins`: installed plugins (Plugin API v1): enable, update approval, uninstall with a summary. */
export function PluginsPage() {
  const toast = useToast();
  const packs = useCommand<PackView[]>('pack.list', {});
  const setEnabled = useMutationCommand('pack.setEnabled', INVALIDATE);
  const approve = useMutationCommand('pack.approveUpdate', INVALIDATE);
  const resume = useMutationCommand('pack.resume', INVALIDATE);
  const action = usePluginAction();
  const [busy, setBusy] = useState(false);
  const [summary, setSummary] = useState<UninstallSummary | null>(null);
  // The install screen (Plugin API v1 §10): read the package first, install only what the guardian approves.
  const [screen, setScreen] = useState<{ data: string; preview: Preview } | null>(null);
  const install = async (file: File) => {
    setBusy(true);
    try {
      const dataBase64 = await fileToBase64(file);
      setScreen({ data: dataBase64, preview: await call<Preview>('pack.preview', { dataBase64 }) });
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBusy(false);
    }
  };
  const send = async (dataBase64: string, approved: string[], allowUnsigned: boolean) => {
    setBusy(true);
    try {
      const payload = allowUnsigned ? { dataBase64, approved, allowUnsigned } : { dataBase64, approved };
      const v = await call<PackView>('pack.install', payload);
      setScreen(null);
      toast.show(v.pending ? t('plugins.updateWaiting', { title: v.name }) : t('plugins.installed', { title: v.name }));
      await packs.refetch();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBusy(false);
    }
  };
  const askUninstall = async (id: string) => {
    try {
      setSummary(await call<UninstallSummary>('pack.uninstallPreview', { id }));
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  return (
    <main className="page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">{t('plugins.eyebrow')}</span>
          <h1>{t('plugins.title')}</h1>
        </div>
        <label className={busy ? 'btn btn-primary btn-disabled' : 'btn btn-primary'}>
          {busy ? t('plugins.installing') : t('plugins.install')}
          <input
            className="visually-hidden"
            type="file"
            accept=".hpack,application/zip"
            disabled={busy}
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) void install(f);
              e.target.value = '';
            }}
          />
        </label>
      </header>
      <p className="muted small">{t('plugins.body')}</p>
      {packs.data && packs.data.length === 0 && <EmptyState>{t('plugins.none')}</EmptyState>}
      {(packs.data ?? []).map((p) => (
        <Card
          key={p.id}
          title={p.name}
          actions={
            <label className="row">
              <input
                type="checkbox"
                role="switch"
                checked={p.enabled}
                onChange={(e) => setEnabled.mutate({ id: p.id, enabled: e.target.checked })}
              />
              {t('plugins.enabled')}
              <span className="visually-hidden">{`: ${p.name}`}</span>
            </label>
          }
        >
          <p className="small muted">{[p.id, `v${p.version}`, p.license].filter(Boolean).join(' · ')}</p>
          {!p.enabled && <p className="small">{t('plugins.hiddenNote')}</p>}
          {p.enabled && p.paused && (
            <div className="pending-update" role="status">
              <p className="small">{t('plugins.pausedNote')}</p>
              <Button size="small" onClick={() => resume.mutate({ id: p.id })}>
                {t('plugins.resume')}
                <span className="visually-hidden">{`: ${p.name}`}</span>
              </Button>
            </div>
          )}
          <div className="row wrap">
            <span className="small strong">{t('plugins.provides')}</span>
            {p.provides.map((x) => (
              <span key={x} className="tag-chip">
                {t(`plugins.kind_${x.replace('-', '_')}`)}
              </span>
            ))}
          </div>
          {p.pending && (
            <div className="pending-update" role="status">
              <p className="small">
                {t('plugins.pendingUpdate', { version: p.pending.version, caps: p.pending.added.join(', ') })}
              </p>
              <Button
                size="small"
                variant="primary"
                onClick={() => approve.mutate({ id: p.id, approved: p.pending?.requested ?? [] })}
              >
                {t('plugins.approveUpdate', { version: p.pending.version })}
              </Button>
            </div>
          )}
          {p.kind === 'code' && p.enabled && !p.paused && p.actions.length > 0 && (
            <div className="row wrap" role="group" aria-label={t('plugins.actions', { name: p.name })}>
              {p.actions.map((a) => (
                <Button key={a.id} size="small" disabled={action.busy} onClick={() => action.run(p.id, a)}>
                  {a.label}
                </Button>
              ))}
            </div>
          )}
          <div className="row">
            <Button size="small" onClick={() => void askUninstall(p.id)}>
              {t('plugins.uninstall')}
              <span className="visually-hidden">{`: ${p.name}`}</span>
            </Button>
          </div>
        </Card>
      ))}
      {action.dialog}
      {screen && (
        <InstallDialog
          preview={screen.preview}
          busy={busy}
          onClose={() => setScreen(null)}
          onInstall={(approved, allowUnsigned) => void send(screen.data, approved, allowUnsigned)}
        />
      )}
      {summary && (
        <UninstallDialog
          summary={summary}
          onClose={() => setSummary(null)}
          onDone={() => {
            setSummary(null);
            void packs.refetch();
          }}
        />
      )}
    </main>
  );
}
