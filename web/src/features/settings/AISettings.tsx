import { AiLog } from './AiLog';
import { DraftsInbox } from './DraftsInbox';
import { useState, type FormEvent } from 'react';
import type { ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import {
  Button,
  Card,
  Dialog,
  EmptyState,
  Field,
  Pill,
  SelectField,
  TabPanel,
  Tabs,
  TextAreaField,
  useToast,
} from '../../components';
import { t } from '../../i18n';

type Locality = 'local' | 'cloud';
type DataClass = 'D0' | 'D1' | 'D2' | 'D3';
type Tier = 'small' | 'vision' | 'long';

interface Caps {
  tools: boolean;
  jsonSchema: boolean;
  images: boolean;
  contextTokens: number | null;
}
interface Model {
  id: string;
  name: string;
  tier: Tier | null;
  caps: Caps | null;
  probedAt: string | null;
  priceInCentsPerMtok: number | null;
  priceOutCentsPerMtok: number | null;
}
interface Provider {
  id: string;
  kind: 'openai_compat' | 'anthropic';
  label: string;
  baseUrl: string;
  locality: Locality;
  hasKey: boolean;
  monthlyBudgetCents: number | null;
  spentCents: number;
  models: Model[];
}
interface Setting {
  enabled: boolean;
  modelId: string | null;
  allowCloud: DataClass | null;
  monthlyBudgetCents: number | null;
}
interface Feature {
  key: string;
  label: string;
  class: DataClass;
  tier: Tier;
  audience: string;
  available: boolean;
  setting: Setting;
}
interface PluginRow {
  pluginId: string;
  name: string;
  setting: Setting;
}
interface StudentFeature {
  key: string;
  label: string;
  available: boolean;
  enabled: boolean;
  dailyMinutes: number | null;
}
export interface AiOverview {
  secrets: 'keychain' | 'encrypted_file' | 'memory';
  hosted: boolean;
  providers: Provider[];
  features: Feature[];
  plugins: PluginRow[];
  students: { id: string; name: string; features: StudentFeature[] }[];
  privateTerms: string[];
}

const INVALIDATE = ['ai.', 'draft.'];
type Tab = 'providers' | 'features' | 'students' | 'apps' | 'inbox' | 'log';

/** Names the inbox shows for features, plugins and providers. */
function names(o: AiOverview) {
  return {
    features: Object.fromEntries(o.features.map((f) => [f.key, f.label])),
    plugins: Object.fromEntries(o.plugins.map((p) => [p.pluginId, p.name])),
    providers: Object.fromEntries(o.providers.map((p) => [p.id, { label: p.label, local: p.locality === 'local' }])),
  };
}

const logFeatures = (o: AiOverview) => [
  ...o.features.map((f) => ({ key: f.key, label: f.label })),
  ...o.plugins.map((p) => ({ key: `plugin:${p.pluginId}`, label: p.name })),
];

const dollars = (cents: number) => `$${(cents / 100).toFixed(2)}`;

/** Settings → AI (AI_INTEGRATION §7, AISettings.dc.html): off until you turn it on. */
export function AISettings() {
  const data = useCommand<AiOverview>('ai.settings', {});
  const [tab, setTab] = useState<Tab>('providers');
  const o = data.data;
  const on = [...(o?.features ?? []).map((f) => f.setting), ...(o?.plugins ?? []).map((p) => p.setting)].filter(
    (s) => s.enabled,
  );
  const cloud = on.filter((s) => s.allowCloud).length;
  return (
    <div className="stack ai-settings">
      <p className="muted">{t('aiSettings.intro')}</p>
      {o && (
        <Card title={t('aiSettings.leavesTitle')}>
          <p>{t('aiSettings.leavesLocal', { n: on.length - cloud })}</p>
          <p>{cloud ? t('aiSettings.leavesCloud', { n: cloud }) : t('aiSettings.leavesNone')}</p>
          <p className="small muted">{t('aiSettings.namesReplaced')}</p>
        </Card>
      )}
      <Tabs
        label={t('aiSettings.tabs')}
        idPrefix="ai"
        value={tab}
        onChange={setTab}
        tabs={[
          { value: 'providers', label: t('aiSettings.tab_providers') },
          { value: 'features', label: t('aiSettings.tab_features') },
          { value: 'students', label: t('aiSettings.tab_students') },
          { value: 'apps', label: t('aiSettings.tab_apps') },
          { value: 'inbox', label: t('aiSettings.tab_inbox') },
          { value: 'log', label: t('aiSettings.tab_log') },
        ]}
      />
      <TabPanel idPrefix="ai" value={tab}>
        {data.isPending && <p className="muted">{t('common.loading')}</p>}
        {o && tab === 'providers' && <ProvidersTab o={o} />}
        {o && tab === 'features' && <FeaturesTab o={o} />}
        {o && tab === 'students' && <StudentsTab o={o} />}
        {tab === 'apps' && <AppsTab />}
        {tab === 'inbox' && <DraftsInbox names={o && names(o)} />}
        {o && tab === 'log' && <AiLog features={logFeatures(o)} />}
      </TabPanel>
    </div>
  );
}

function CapChip({ ok, label }: { ok: boolean; label: string }) {
  return <Pill tone={ok ? 'success' : 'neutral'}>{`${ok ? '✓' : '✗'} ${label}`}</Pill>;
}

function ProvidersTab({ o }: { o: AiOverview }) {
  const [adding, setAdding] = useState<Locality | null>(null);
  const local = o.providers.filter((p) => p.locality === 'local');
  const cloud = o.providers.filter((p) => p.locality === 'cloud');
  return (
    <div className="stack">
      {o.providers.length === 0 && <EmptyState>{t('aiSettings.noProviders')}</EmptyState>}
      {local.length > 0 && (
        <section aria-labelledby="ai-local-h" className="stack">
          <h2 id="ai-local-h">{t('aiSettings.local')}</h2>
          {local.map((p) => (
            <ProviderCard key={p.id} p={p} o={o} />
          ))}
        </section>
      )}
      {cloud.length > 0 && (
        <section aria-labelledby="ai-cloud-h" className="stack">
          <h2 id="ai-cloud-h">{t('aiSettings.cloud')}</h2>
          {cloud.map((p) => (
            <ProviderCard key={p.id} p={p} o={o} />
          ))}
        </section>
      )}
      <Card title={t('aiSettings.addTitle')}>
        <p className="small muted">{t('aiSettings.addBody')}</p>
        <div className="row">
          <Button onClick={() => setAdding('local')}>{t('aiSettings.addLocal')}</Button>
          <Button onClick={() => setAdding('cloud')}>{t('aiSettings.addCloud')}</Button>
        </div>
      </Card>
      <PrivateWords terms={o.privateTerms} />
      {adding && <AddProvider where={adding} hosted={o.hosted} onClose={() => setAdding(null)} />}
    </div>
  );
}

function ProviderCard({ p, o }: { p: Provider; o: AiOverview }) {
  const toast = useToast();
  const refresh = useMutationCommand('ai.provider.refreshModels', INVALIDATE);
  const remove = useMutationCommand('ai.provider.remove', INVALIDATE);
  const [budget, setBudget] = useState(false);
  const fail = (e: unknown) => toast.show((e as ApiError).message, { tone: 'error' });
  const used = o.features.filter((f) => f.setting.enabled && p.models.some((m) => m.id === f.setting.modelId)).length;
  const keyWhere = t(`aiSettings.key_${o.secrets}`);
  return (
    <Card title={p.label}>
      <p className="small muted">
        {`${p.baseUrl} · ${t(`aiSettings.kind_${p.kind}`)}`}
        {p.locality === 'cloud' && ` · ${p.hasKey ? keyWhere : t('aiSettings.noKey')}`}
      </p>
      {p.locality === 'cloud' && (
        <p className="small">
          {p.monthlyBudgetCents != null
            ? t('aiSettings.spent', { spent: dollars(p.spentCents), budget: dollars(p.monthlyBudgetCents) })
            : t('aiSettings.spentNoBudget', { spent: dollars(p.spentCents) })}
          {used > 0 && ` · ${t('aiSettings.usedBy', { n: used })}`}
        </p>
      )}
      {p.models.length === 0 && <p className="small muted">{t('aiSettings.noModels')}</p>}
      <ul className="plain-list stack" aria-label={t('aiSettings.modelsOf', { name: p.label })}>
        {p.models.map((m) => (
          <ModelRow key={m.id} m={m} cloud={p.locality === 'cloud'} />
        ))}
      </ul>
      {p.locality === 'cloud' && <p className="small muted">{t('aiSettings.cloudNote')}</p>}
      <div className="row wrap">
        <Button size="small" onClick={() => refresh.mutate({ id: p.id }, { onError: fail })}>
          {t('aiSettings.recheck')}
          <span className="visually-hidden">{`: ${p.label}`}</span>
        </Button>
        {p.locality === 'cloud' && (
          <Button size="small" onClick={() => setBudget(true)}>
            {t('aiSettings.editBudget')}
            <span className="visually-hidden">{`: ${p.label}`}</span>
          </Button>
        )}
        <Button size="small" onClick={() => remove.mutate({ id: p.id }, { onError: fail })}>
          {t('aiSettings.remove')}
          <span className="visually-hidden">{`: ${p.label}`}</span>
        </Button>
      </div>
      {budget && <BudgetDialog p={p} onClose={() => setBudget(false)} />}
    </Card>
  );
}

function ModelRow({ m, cloud }: { m: Model; cloud: boolean }) {
  const toast = useToast();
  const probe = useMutationCommand('ai.model.probe', INVALIDATE);
  const update = useMutationCommand('ai.model.update', INVALIDATE);
  const save = (patch: Partial<Model>) =>
    update.mutate(
      {
        id: m.id,
        tier: patch.tier !== undefined ? patch.tier : m.tier,
        priceInCentsPerMtok:
          patch.priceInCentsPerMtok !== undefined ? patch.priceInCentsPerMtok : m.priceInCentsPerMtok,
        priceOutCentsPerMtok:
          patch.priceOutCentsPerMtok !== undefined ? patch.priceOutCentsPerMtok : m.priceOutCentsPerMtok,
      },
      { onError: (e) => toast.show((e as ApiError).message, { tone: 'error' }) },
    );
  const price = (v: string) => (v.trim() === '' ? null : Math.round(Number(v) * 100));
  return (
    <li className="ai-model">
      <div className="row wrap">
        <strong>{m.name}</strong>
        {m.caps ? (
          <>
            <CapChip ok={m.caps.tools} label={t('aiSettings.capTools')} />
            <CapChip ok={m.caps.jsonSchema} label={t('aiSettings.capJson')} />
            <CapChip ok={m.caps.images} label={t('aiSettings.capImages')} />
            {m.caps.contextTokens && (
              <Pill tone="neutral">{t('aiSettings.context', { k: Math.round(m.caps.contextTokens / 1000) })}</Pill>
            )}
          </>
        ) : (
          <Pill tone="warn">{t('aiSettings.unchecked')}</Pill>
        )}
        <Button
          size="small"
          onClick={() =>
            probe.mutate({ id: m.id }, { onError: (e) => toast.show((e as ApiError).message, { tone: 'error' }) })
          }
        >
          {probe.isPending ? t('aiSettings.checking') : t('aiSettings.check')}
          <span className="visually-hidden">{`: ${m.name}`}</span>
        </Button>
      </div>
      <div className="row wrap ai-model-fields">
        <SelectField
          label={t('aiSettings.tier')}
          value={m.tier ?? ''}
          onChange={(e) => save({ tier: (e.target.value || null) as Tier | null })}
        >
          <option value="">{t('aiSettings.tierAny')}</option>
          <option value="small">{t('aiSettings.tier_small')}</option>
          <option value="vision">{t('aiSettings.tier_vision')}</option>
          <option value="long">{t('aiSettings.tier_long')}</option>
        </SelectField>
        {cloud && (
          <>
            <Field
              label={t('aiSettings.priceIn')}
              inputMode="decimal"
              defaultValue={m.priceInCentsPerMtok != null ? (m.priceInCentsPerMtok / 100).toString() : ''}
              onBlur={(e) => save({ priceInCentsPerMtok: price(e.target.value) })}
            />
            <Field
              label={t('aiSettings.priceOut')}
              inputMode="decimal"
              defaultValue={m.priceOutCentsPerMtok != null ? (m.priceOutCentsPerMtok / 100).toString() : ''}
              onBlur={(e) => save({ priceOutCentsPerMtok: price(e.target.value) })}
            />
          </>
        )}
      </div>
    </li>
  );
}

function BudgetDialog({ p, onClose }: { p: Provider; onClose: () => void }) {
  const set = useMutationCommand('ai.provider.setBudget', INVALIDATE);
  const [v, setV] = useState(p.monthlyBudgetCents != null ? (p.monthlyBudgetCents / 100).toFixed(2) : '');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const cents = v.trim() === '' ? null : Math.round(Number(v) * 100);
    set.mutate({ id: p.id, monthlyBudgetCents: cents }, { onSuccess: onClose });
  };
  return (
    <Dialog open title={t('aiSettings.budgetTitle', { name: p.label })} onClose={onClose}>
      <form onSubmit={submit} className="stack">
        <Field
          label={t('aiSettings.budgetLabel')}
          hint={t('aiSettings.budgetHint')}
          inputMode="decimal"
          value={v}
          onChange={(e) => setV(e.target.value)}
          error={set.error ? (set.error as ApiError).message : null}
        />
        <div className="dialog-actions">
          <Button type="button" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" variant="primary">
            {t('common.save')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function AddProvider({ where, hosted, onClose }: { where: Locality; hosted: boolean; onClose: () => void }) {
  const add = useMutationCommand<{ id: string; models: number; reachable: boolean }>('ai.provider.add', INVALIDATE);
  const toast = useToast();
  const [kind, setKind] = useState<'openai_compat' | 'anthropic'>(where === 'local' ? 'openai_compat' : 'anthropic');
  const [label, setLabel] = useState(where === 'local' ? 'Ollama' : 'Anthropic API');
  const [url, setUrl] = useState(where === 'local' ? 'http://localhost:11434/v1' : 'https://api.anthropic.com');
  const [key, setKey] = useState('');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    add.mutate(
      { kind, label, baseUrl: url, apiKey: key || undefined },
      {
        onSuccess: (r) => {
          toast.show(r.reachable ? t('aiSettings.added', { n: r.models }) : t('aiSettings.addedUnreachable'));
          onClose();
        },
      },
    );
  };
  return (
    <Dialog
      open
      title={where === 'local' ? t('aiSettings.addLocalTitle') : t('aiSettings.addCloudTitle')}
      onClose={onClose}
    >
      <form onSubmit={submit} className="stack">
        {where === 'local' && hosted && <p role="alert">{t('aiSettings.hostedLocal')}</p>}
        <SelectField
          label={t('aiSettings.kind')}
          value={kind}
          onChange={(e) => setKind(e.target.value as 'openai_compat' | 'anthropic')}
        >
          <option value="openai_compat">{t('aiSettings.kind_openai_compat')}</option>
          <option value="anthropic">{t('aiSettings.kind_anthropic')}</option>
        </SelectField>
        <Field label={t('aiSettings.name')} value={label} onChange={(e) => setLabel(e.target.value)} required />
        <Field
          label={t('aiSettings.url')}
          hint={where === 'local' ? t('aiSettings.urlLocalHint') : t('aiSettings.urlCloudHint')}
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          required
        />
        {where === 'cloud' && (
          <Field
            label={t('aiSettings.apiKey')}
            hint={t('aiSettings.apiKeyHint')}
            type="password"
            autoComplete="off"
            value={key}
            onChange={(e) => setKey(e.target.value)}
          />
        )}
        {add.error && <p role="alert">{(add.error as ApiError).message}</p>}
        <div className="dialog-actions">
          <Button type="button" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" variant="primary" disabled={add.isPending}>
            {t('aiSettings.add')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function PrivateWords({ terms }: { terms: string[] }) {
  const set = useMutationCommand('ai.privateTerms.set', INVALIDATE);
  const toast = useToast();
  const [text, setText] = useState(terms.join('\n'));
  return (
    <Card title={t('aiSettings.privateTitle')}>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault();
          set.mutate(
            { terms: text.split('\n') },
            {
              onSuccess: () => toast.show(t('aiSettings.privateSaved')),
              onError: (er) => toast.show((er as ApiError).message, { tone: 'error' }),
            },
          );
        }}
      >
        <TextAreaField
          label={t('aiSettings.privateLabel')}
          hint={t('aiSettings.privateHint')}
          rows={4}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
        <div>
          <Button type="submit">{t('common.save')}</Button>
        </div>
      </form>
    </Card>
  );
}

function Switch({
  on,
  disabled,
  label,
  onChange,
}: {
  on: boolean;
  disabled?: boolean;
  label: string;
  onChange: (v: boolean) => void;
}) {
  return (
    <input
      type="checkbox"
      role="switch"
      aria-label={label}
      checked={on}
      disabled={disabled}
      onChange={(e) => onChange(e.target.checked)}
    />
  );
}

function FeaturesTab({ o }: { o: AiOverview }) {
  const set = useMutationCommand('ai.feature.set', INVALIDATE);
  const toast = useToast();
  const models = o.providers.flatMap((p) => p.models.map((m) => ({ ...m, provider: p })));
  const save = (key: string, s: Setting) =>
    set.mutate({ key, ...s }, { onError: (e) => toast.show((e as ApiError).message, { tone: 'error' }) });
  const row = (key: string, name: string, cls: DataClass, available: boolean, s: Setting) => (
    <tr key={key}>
      <th scope="row">
        {name}
        {!available && (
          <>
            {' '}
            <Pill tone="neutral">{t('aiSettings.notYet')}</Pill>
          </>
        )}
      </th>
      <td>
        <Switch
          on={s.enabled}
          disabled={!available && !s.enabled}
          label={t(s.enabled ? 'aiSettings.turnOff' : 'aiSettings.turnOn', { name })}
          onChange={(v) => save(key, { ...s, enabled: v })}
        />
      </td>
      <td>
        <SelectField
          label={t('aiSettings.runsOnFor', { name })}
          value={s.modelId ?? ''}
          onChange={(e) => save(key, { ...s, modelId: e.target.value || null })}
        >
          <option value="">{t('aiSettings.automatic')}</option>
          {models.map((m) => (
            <option key={m.id} value={m.id}>{`${m.name} · ${t(`aiSettings.where_${m.provider.locality}`)}`}</option>
          ))}
        </SelectField>
      </td>
      <td>
        <p className="small">{t(`aiSettings.class_${cls}`)}</p>
        <SelectField
          label={t('aiSettings.cloudFor', { name })}
          value={s.allowCloud ?? ''}
          onChange={(e) => save(key, { ...s, allowCloud: (e.target.value || null) as DataClass | null })}
        >
          <option value="">{t('aiSettings.cloudNever')}</option>
          {(['D0', 'D1', 'D2'] as DataClass[])
            .filter((c) => c <= cls)
            .map((c) => (
              <option key={c} value={c}>
                {t(`aiSettings.cloudUpTo_${c}`)}
              </option>
            ))}
        </SelectField>
      </td>
    </tr>
  );
  return (
    <div className="stack">
      <Card title={t('aiSettings.featuresTitle')}>
        <p className="small muted">{t('aiSettings.featuresBody')}</p>
        <div className="table-scroll">
          <table className="data-table">
            <caption className="visually-hidden">{t('aiSettings.featuresTitle')}</caption>
            <thead>
              <tr>
                <th scope="col">{t('aiSettings.colFeature')}</th>
                <th scope="col">{t('aiSettings.colOn')}</th>
                <th scope="col">{t('aiSettings.colRuns')}</th>
                <th scope="col">{t('aiSettings.colData')}</th>
              </tr>
            </thead>
            <tbody>{o.features.map((f) => row(f.key, f.label, f.class, f.available, f.setting))}</tbody>
          </table>
        </div>
      </Card>
      <Card title={t('aiSettings.pluginsTitle')}>
        {o.plugins.length === 0 ? (
          <EmptyState>{t('aiSettings.noPlugins')}</EmptyState>
        ) : (
          <div className="table-scroll">
            <table className="data-table">
              <caption className="visually-hidden">{t('aiSettings.pluginsTitle')}</caption>
              <thead>
                <tr>
                  <th scope="col">{t('aiSettings.colPlugin')}</th>
                  <th scope="col">{t('aiSettings.colOn')}</th>
                  <th scope="col">{t('aiSettings.colRuns')}</th>
                  <th scope="col">{t('aiSettings.colData')}</th>
                </tr>
              </thead>
              <tbody>{o.plugins.map((p) => row(`plugin:${p.pluginId}`, p.name, 'D2', true, p.setting))}</tbody>
            </table>
          </div>
        )}
      </Card>
    </div>
  );
}

function StudentsTab({ o }: { o: AiOverview }) {
  const set = useMutationCommand('ai.student.set', INVALIDATE);
  const toast = useToast();
  if (o.students.length === 0) return <EmptyState>{t('aiSettings.noStudents')}</EmptyState>;
  return (
    <div className="stack">
      <p className="small muted">{t('aiSettings.studentsBody')}</p>
      {o.students.map((s) => (
        <Card key={s.id} title={s.name}>
          <ul className="plain-list stack">
            {s.features.map((f) => (
              <li key={f.key} className="row wrap">
                <Switch
                  on={f.enabled}
                  disabled={!f.available && !f.enabled}
                  label={t('aiSettings.helperFor', { helper: f.label, name: s.name })}
                  onChange={(v) =>
                    set.mutate(
                      { studentId: s.id, key: f.key, enabled: v, dailyMinutes: f.dailyMinutes },
                      { onError: (e) => toast.show((e as ApiError).message, { tone: 'error' }) },
                    )
                  }
                />
                <span>
                  <strong>{f.label}</strong> <span className="small muted">{t(`aiSettings.helper_${f.key}`)}</span>
                </span>
                {!f.available && <Pill tone="neutral">{t('aiSettings.notYet')}</Pill>}
              </li>
            ))}
          </ul>
        </Card>
      ))}
    </div>
  );
}

function AppsTab() {
  return (
    <div className="stack">
      <Card title={t('aiSettings.appsTitle')}>
        <EmptyState>{t('aiSettings.noApps')}</EmptyState>
        <p className="small muted">{t('aiSettings.appsBody')}</p>
      </Card>
      <Card title={t('aiSettings.connectTitle')}>
        <p className="small muted">{t('aiSettings.connectLater')}</p>
      </Card>
    </div>
  );
}
