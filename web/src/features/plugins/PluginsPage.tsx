import { useState } from 'react';
import { call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, EmptyState, useToast } from '../../components';
import { t } from '../../i18n';
import { fileToBase64 } from '../../lib/download';
import { CodePlugins } from './CodePlugins';
import './plugins.css';

export interface PackView {
  id: string;
  title: string;
  version: string;
  enabled: boolean;
  provides: string[];
  license: string | null;
  installedAt: string;
}

/** `/plugins`: content packs (data only: courses, templates, resources, studies, calendar overlays…). */
export function PluginsPage() {
  const toast = useToast();
  const packs = useCommand<PackView[]>('pack.list', {});
  const setEnabled = useMutationCommand('pack.setEnabled', [
    'pack.',
    'library.',
    'schedule.',
    'template.',
    'assessment.',
  ]);
  const uninstall = useMutationCommand('pack.uninstall', [
    'pack.',
    'library.',
    'schedule.',
    'course.',
    'template.',
    'assessment.',
  ]);
  const [busy, setBusy] = useState(false);
  const install = async (file: File) => {
    setBusy(true);
    try {
      const v = await call<PackView>('pack.install', { dataBase64: await fileToBase64(file) });
      toast.show(t('plugins.installed', { title: v.title }));
      await packs.refetch();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBusy(false);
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
      <CodePlugins />
      {packs.data && packs.data.length === 0 && <EmptyState>{t('plugins.none')}</EmptyState>}
      {(packs.data ?? []).map((p) => (
        <Card
          key={p.id}
          title={p.title}
          actions={
            <label className="row">
              <input
                type="checkbox"
                role="switch"
                checked={p.enabled}
                onChange={(e) => setEnabled.mutate({ id: p.id, enabled: e.target.checked })}
              />
              {t('plugins.enabled')}
              <span className="visually-hidden">{`: ${p.title}`}</span>
            </label>
          }
        >
          <p className="small muted">{[p.id, `v${p.version}`, p.license].filter(Boolean).join(' · ')}</p>
          <div className="row wrap">
            <span className="small strong">{t('plugins.provides')}</span>
            {p.provides.map((x) => (
              <span key={x} className="tag-chip">
                {t(`plugins.kind_${x.replace('-', '_')}`)}
              </span>
            ))}
          </div>
          <div className="row">
            <Button size="small" onClick={() => uninstall.mutate({ id: p.id })}>
              {t('plugins.uninstall')}
              <span className="visually-hidden">{`: ${p.title}`}</span>
            </Button>
          </div>
        </Card>
      ))}
    </main>
  );
}
