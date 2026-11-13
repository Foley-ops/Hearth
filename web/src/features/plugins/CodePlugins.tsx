import { useState } from 'react';
import { call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, Checkbox, Dialog, EmptyState, useToast } from '../../components';
import { t } from '../../i18n';
import { fileToBase64 } from '../../lib/download';

interface Capability {
  capability: string;
  description: string;
}

interface Inspected {
  id: string;
  title: string;
  version: string;
  description: string;
  capabilities: Capability[];
  reports: { id: string; title: string }[];
}

export interface CodePluginView {
  id: string;
  title: string;
  version: string;
  enabled: boolean;
  granted: Capability[];
  reports: { id: string; title: string }[];
  installedAt: string;
}

interface Report {
  title: string;
  columns: string[];
  rows: (string | number | null)[][];
}

function ApproveDialog({
  plugin,
  data,
  onClose,
  onInstalled,
}: {
  plugin: Inspected;
  data: string;
  onClose: () => void;
  onInstalled: () => void;
}) {
  const toast = useToast();
  const [approved, setApproved] = useState<string[]>(plugin.capabilities.map((c) => c.capability));
  const toggle = (c: string, on: boolean) => setApproved((a) => (on ? [...a, c] : a.filter((x) => x !== c)));
  const install = async () => {
    try {
      await call('codeplugin.install', { dataBase64: data, approved });
      toast.show(t('codeplugins.installed', { title: plugin.title }));
      onInstalled();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  return (
    <Dialog open title={t('codeplugins.approveTitle', { title: plugin.title })} onClose={onClose}>
      {plugin.description && <p>{plugin.description}</p>}
      <p className="small muted">{t('codeplugins.approveBody')}</p>
      {plugin.capabilities.length === 0 ? (
        <p>{t('codeplugins.noCapabilities')}</p>
      ) : (
        <fieldset className="capabilities">
          <legend>{t('codeplugins.asksTo')}</legend>
          {plugin.capabilities.map((c) => (
            <Checkbox
              key={c.capability}
              label={c.description}
              checked={approved.includes(c.capability)}
              onChange={(e) => toggle(c.capability, e.target.checked)}
            />
          ))}
        </fieldset>
      )}
      <div className="row">
        <Button variant="primary" onClick={() => void install()}>
          {t('codeplugins.installWith', { n: approved.length })}
        </Button>
        <Button onClick={onClose}>{t('codeplugins.cancel')}</Button>
      </div>
    </Dialog>
  );
}

function ReportTable({ r }: { r: Report }) {
  return (
    <div className="table-wrap" tabIndex={0} role="region" aria-label={r.title}>
      <table>
        <thead>
          <tr>
            {r.columns.map((c) => (
              <th key={c} scope="col">
                {c}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {r.rows.map((row, i) => (
            <tr key={i}>
              {row.map((v, j) => (
                <td key={j}>{v == null ? '—' : String(v)}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Code plugins on the Plugins page: install with approval, permissions, reports. */
export function CodePlugins() {
  const toast = useToast();
  const list = useCommand<CodePluginView[]>('codeplugin.list', {});
  const setEnabled = useMutationCommand('codeplugin.setEnabled', ['codeplugin.']);
  const uninstall = useMutationCommand('codeplugin.uninstall', ['codeplugin.']);
  const [pending, setPending] = useState<{ plugin: Inspected; data: string } | null>(null);
  const [report, setReport] = useState<Report | null>(null);
  const pick = async (file: File) => {
    try {
      const data = await fileToBase64(file);
      setPending({ plugin: await call<Inspected>('codeplugin.inspect', { dataBase64: data }), data });
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const run = async (pluginId: string, reportId: string) => {
    try {
      setReport(await call<Report>('codeplugin.runReport', { pluginId, reportId }));
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  return (
    <Card
      title={t('codeplugins.title')}
      actions={
        <label className="btn">
          {t('codeplugins.install')}
          <input
            className="visually-hidden"
            type="file"
            accept=".hplugin,application/zip"
            onChange={(e) => {
              const f = e.target.files?.[0];
              e.target.value = '';
              if (f) void pick(f);
            }}
          />
        </label>
      }
    >
      <p className="small muted">{t('codeplugins.body')}</p>
      {list.data && list.data.length === 0 && <EmptyState>{t('codeplugins.none')}</EmptyState>}
      {(list.data ?? []).map((p) => (
        <div key={p.id} className="code-plugin">
          <div className="row wrap">
            <span className="strong">{p.title}</span>
            <span className="small muted">{`${p.id} · v${p.version}`}</span>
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
          </div>
          <p className="small">
            {t('codeplugins.allowed')}{' '}
            {p.granted.length ? p.granted.map((g) => g.description).join('; ') : t('codeplugins.nothing')}
          </p>
          <div className="row wrap">
            {p.reports.map((r) => (
              <Button key={r.id} size="small" disabled={!p.enabled} onClick={() => void run(p.id, r.id)}>
                {t('codeplugins.run', { title: r.title })}
              </Button>
            ))}
            <Button size="small" onClick={() => uninstall.mutate({ id: p.id })}>
              {t('plugins.uninstall')}
              <span className="visually-hidden">{`: ${p.title}`}</span>
            </Button>
          </div>
        </div>
      ))}
      {report && <ReportTable r={report} />}
      {pending && (
        <ApproveDialog
          plugin={pending.plugin}
          data={pending.data}
          onClose={() => setPending(null)}
          onInstalled={() => {
            setPending(null);
            void list.refetch();
          }}
        />
      )}
    </Card>
  );
}
