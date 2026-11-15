import '../plugins/ui/plugin-ui.css';
import { useState } from 'react';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, EmptyState, Pill, SelectField } from '../../components';
import { t } from '../../i18n';
import type { PackView } from '../plugins/PluginsPage';
import { PluginForm, formFields, type FormSchema } from '../plugins/ui/PluginDocument';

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

interface ConfigView {
  pluginId: string;
  schema: FormSchema;
  values: Record<string, unknown>;
}

/**
 * A plugin's settings (its `config_schema`), drawn with the plugin form block. The server checks
 * them against the schema and starts the plugin again with them; its field errors show under the
 * field (ADR-171).
 */
function PluginConfig({ plugin, state }: { plugin: PackView; state: 'running' | 'paused' | 'off' | 'stopped' }) {
  const running = state === 'running';
  // With the kill switch on nothing starts, so the server refuses a save (ADR-171).
  const stopped = state === 'stopped';
  const cfg = useCommand<ConfigView>('plugin.config', { id: plugin.id });
  const save = useMutationCommand<ConfigView, { id: string; values: Record<string, unknown> }>('plugin.setConfig', [
    'plugin.config',
    'plugin.callLog',
  ]);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [failed, setFailed] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const title = t('pluginSettings.configTitle', { name: plugin.name });
  if (cfg.error) {
    return (
      <p className="small" role="alert">
        {t('pluginSettings.configFailed', { why: cfg.error.message })}
      </p>
    );
  }
  if (!cfg.data) return null;
  const fields = formFields(cfg.data.schema);
  const onSave = (_action: string, submitted: Record<string, unknown>) => {
    setErrors({});
    setFailed(null);
    setSaved(false);
    // A text left empty, with no default, is a setting the guardian did not set: send it as unset.
    const values = Object.fromEntries(
      Object.entries(submitted).map(([k, v]) => {
        const f = cfg.data?.schema.properties?.[k];
        return [k, v === '' && f?.default === undefined ? null : v];
      }),
    );
    save.mutate(
      { id: plugin.id, values },
      {
        onSuccess: () => setSaved(true),
        onError: (e) => {
          const field = e.details.field;
          if (typeof field === 'string' && fields.some(([k]) => k === field)) setErrors({ [field]: e.message });
          else setFailed(e.message);
        },
      },
    );
  };
  return (
    <section className="plugin-config stack" aria-label={title}>
      <h3>{title}</h3>
      <p className="small muted">{t('pluginSettings.configBody')}</p>
      {stopped && fields.length > 0 && <p className="small">{t('pluginSettings.configKillSwitch')}</p>}
      {fields.length === 0 ? (
        <p className="small muted">{t('pluginSettings.configNoFields')}</p>
      ) : (
        <PluginForm
          key={JSON.stringify(cfg.data.values)}
          b={{ type: 'form', schema: cfg.data.schema, action: 'save', submit_label: t('pluginSettings.configSave') }}
          initial={cfg.data.values}
          errors={errors}
          busy={save.isPending || stopped}
          onAction={onSave}
        />
      )}
      {failed && (
        <p className="small" role="alert">
          {failed}
        </p>
      )}
      {saved && (
        <p className="small" role="status">
          {t(running ? 'pluginSettings.configSaved' : 'pluginSettings.configSavedLater', { name: plugin.name })}
        </p>
      )}
    </section>
  );
}

/** Whether a code plugin runs now. */
type RunState = 'running' | 'paused' | 'off' | 'stopped';

/** What the "Allow in AI apps" status line says while the switch is on, by the plugin's state. */
const AI_APPS_STATUS: Record<RunState, string> = {
  running: 'pluginSettings.aiAppsOn',
  paused: 'pluginSettings.aiAppsOn_paused',
  off: 'pluginSettings.aiAppsOn_off',
  stopped: 'pluginSettings.aiAppsOn_stopped',
};

/**
 * A plugin's "Allow in AI apps" switch (Plugin API §9, ADR-172), shown only for plugins whose
 * manifest offers their actions. On, connected AI apps with draft access can run its actions, and
 * every change they cause waits in the Drafts inbox; off removes them from the apps at once. While
 * the plugin is not running (off, paused, or the kill switch), AI apps see none of its tools, and
 * the status line says so.
 */
function PluginAiApps({ plugin, state }: { plugin: PackView; state: RunState }) {
  const set = useMutationCommand<PackView, { id: string; on: boolean }>('plugin.setAiApps', INVALIDATE);
  const on = plugin.aiAppsAllowed ?? false;
  const actions = plugin.actions.map((a) => a.label).join(', ');
  const hint = `ai-apps-${plugin.id}`;
  return (
    <div className="stack">
      <label className="row">
        <input
          type="checkbox"
          role="switch"
          checked={on}
          disabled={set.isPending}
          aria-describedby={hint}
          onChange={(e) => set.mutate({ id: plugin.id, on: e.target.checked })}
        />
        {t('pluginSettings.aiAppsLabel')}
        <span className="visually-hidden">{`: ${plugin.name}`}</span>
      </label>
      <p id={hint} className="small muted">
        {t('pluginSettings.aiAppsBody', { actions })}
      </p>
      {on && (
        <p className="small" role="status">
          {t(AI_APPS_STATUS[state], { name: plugin.name })}
        </p>
      )}
      {set.error && (
        <p className="small" role="alert">
          {set.error.message}
        </p>
      )}
    </div>
  );
}

/** Settings → Plugins (Plugin API v1 §10): the kill switch, per-plugin pause, settings, AI apps, and the host-call log. */
export function PluginSettings() {
  const settings = useCommand<{ killSwitch: boolean }>('plugin.settings', {});
  const packs = useCommand<PackView[]>('pack.list', {});
  const [filter, setFilter] = useState('');
  const [open, setOpen] = useState<string | null>(null);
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
            const state: RunState = !p.enabled ? 'off' : p.paused ? 'paused' : off ? 'stopped' : 'running';
            return (
              <li key={p.id} className="stack">
                <div className="row wrap">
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
                  {p.hasConfig && (
                    <Button
                      size="small"
                      aria-expanded={open === p.id}
                      onClick={() => setOpen((o) => (o === p.id ? null : p.id))}
                    >
                      {t('pluginSettings.configure')}
                      <span className="visually-hidden">{`: ${p.name}`}</span>
                    </Button>
                  )}
                </div>
                {p.exposesActions && <PluginAiApps plugin={p} state={state} />}
                {p.hasConfig && open === p.id && <PluginConfig plugin={p} state={state} />}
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
