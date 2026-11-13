import '../plugins/ui/plugin-ui.css';
import { useState } from 'react';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, EmptyState, Pill, SelectField } from '../../components';
import { t } from '../../i18n';
import type { PackView } from '../plugins/PluginsPage';

interface LoggedCall {
  pluginId: string;
  function: string;
  capability: string | null;
  allowed: boolean;
  bytesIn: number;
  bytesOut: number;
  at: string;
}

const INVALIDATE = ['pack.', 'plugin.'];

/** Settings → Plugins (Plugin API v1 §10): the kill switch, per-plugin pause, and the host-call log. */
export function PluginSettings() {
  const settings = useCommand<{ killSwitch: boolean }>('plugin.settings', {});
  const packs = useCommand<PackView[]>('pack.list', {});
  const [filter, setFilter] = useState('');
  const log = useCommand<LoggedCall[]>('plugin.callLog', filter ? { pluginId: filter, limit: 200 } : { limit: 200 });
  const kill = useMutationCommand('plugin.setKillSwitch', INVALIDATE);
  const pause = useMutationCommand('pack.pause', INVALIDATE);
  const resume = useMutationCommand('pack.resume', INVALIDATE);
  const code = (packs.data ?? []).filter((p) => p.kind === 'code');
  const name = (id: string) => code.find((p) => p.id === id)?.name ?? id;
  const off = settings.data?.killSwitch ?? false;
  return (
    <div className="stack">
      <Card title={t('pluginSettings.killTitle')}>
        <p className="small muted">{t('pluginSettings.killBody')}</p>
        <label className="row">
          <input
            type="checkbox"
            role="switch"
            checked={off}
            disabled={!settings.data}
            onChange={(e) => kill.mutate({ on: e.target.checked })}
          />
          {t('pluginSettings.killLabel')}
        </label>
        {off && (
          <p className="small" role="status">
            {t('pluginSettings.killOn')}
          </p>
        )}
      </Card>
      <Card title={t('pluginSettings.codeTitle')}>
        {packs.data && code.length === 0 && <EmptyState>{t('pluginSettings.noCode')}</EmptyState>}
        <ul className="plain-list stack">
          {code.map((p) => {
            const state = !p.enabled ? 'off' : p.paused ? 'paused' : off ? 'stopped' : 'running';
            return (
              <li key={p.id} className="row wrap">
                <strong>{p.name}</strong>
                <Pill tone={state === 'running' ? 'success' : state === 'off' ? 'neutral' : 'warn'}>
                  {t(`pluginSettings.state_${state}`)}
                </Pill>
                {p.enabled &&
                  (p.paused ? (
                    <Button size="small" onClick={() => resume.mutate({ id: p.id })}>
                      {t('plugins.resume')}
                      <span className="visually-hidden">{`: ${p.name}`}</span>
                    </Button>
                  ) : (
                    <Button size="small" onClick={() => pause.mutate({ id: p.id })}>
                      {t('pluginSettings.pause')}
                      <span className="visually-hidden">{`: ${p.name}`}</span>
                    </Button>
                  ))}
              </li>
            );
          })}
        </ul>
      </Card>
      <Card title={t('pluginSettings.logTitle')}>
        <p className="small muted">{t('pluginSettings.logBody')}</p>
        <SelectField label={t('pluginSettings.logFilter')} value={filter} onChange={(e) => setFilter(e.target.value)}>
          <option value="">{t('pluginSettings.allPlugins')}</option>
          {code.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </SelectField>
        {log.data && log.data.length === 0 && <EmptyState>{t('pluginSettings.noCalls')}</EmptyState>}
        {log.data && log.data.length > 0 && (
          <div className="plugin-table">
            <table>
              <caption className="visually-hidden">{t('pluginSettings.logTitle')}</caption>
              <thead>
                <tr>
                  <th scope="col">{t('pluginSettings.colAt')}</th>
                  <th scope="col">{t('pluginSettings.colPlugin')}</th>
                  <th scope="col">{t('pluginSettings.colFunction')}</th>
                  <th scope="col">{t('pluginSettings.colCapability')}</th>
                  <th scope="col">{t('pluginSettings.colResult')}</th>
                  <th scope="col">{t('pluginSettings.colSize')}</th>
                </tr>
              </thead>
              <tbody>
                {log.data.map((c, i) => (
                  <tr key={i}>
                    <td>{new Date(c.at).toLocaleString('en-US', { dateStyle: 'medium', timeStyle: 'short' })}</td>
                    <td>{name(c.pluginId)}</td>
                    <td>
                      <code>{c.function}</code>
                    </td>
                    <td>{c.capability ?? '—'}</td>
                    <td>
                      <Pill tone={c.allowed ? 'success' : 'danger'}>
                        {c.allowed ? t('pluginSettings.allowed') : t('pluginSettings.denied')}
                      </Pill>
                    </td>
                    <td>{t('pluginSettings.bytes', { in: c.bytesIn, out: c.bytesOut })}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>
    </div>
  );
}
