import { AiCompose } from './AiCompose';
import { AskHearth } from './AskHearth';
import { AiLog } from './AiLog';
import { DraftsInbox } from './DraftsInbox';
import { SpeechCard } from './SpeechCard';
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router';
import { useQueryClient } from '@tanstack/react-query';
import { call, isTauri, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import {
  Button,
  Card,
  Checkbox,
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
import { has, t } from '../../i18n';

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
  /** What a model must be able to do ('images': photos are sent, S335). */
  needs?: string[];
  available: boolean;
  /** A speech feature (S347): 'listen' (speech-to-text) or 'speak' (text-to-speech). */
  speech?: 'listen' | 'speak' | null;
  /** Only a speech engine on this Hearth answers it: no model or cloud choice. */
  engineOnly?: boolean;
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
  /** Minutes a day; null means the default (20). Only the minute-capped helpers. */
  dailyMinutes: number | null;
  /** The hint tutor's hints per problem; null means the default (3). */
  hintsPerProblem?: number | null;
  /** The household switch: a helper needs it and the student's (S349). */
  householdOn?: boolean;
  /** Something here can serve it for this student (a probed local model; dictation: speech-to-text). */
  ready?: boolean;
  /** Younger-student mode keeps it off (S352). */
  youngBlocked?: boolean;
}
export interface StudentRow {
  id: string;
  name: string;
  /** Younger-student mode: voice and read-aloud only. */
  younger?: boolean;
  /** Helper conversations to read, and how many had a blocked reply. */
  conversations?: number;
  blocked?: number;
  features: StudentFeature[];
  /** What the student is into, for interest-based word problems (S333). */
  interests?: string[];
}
export interface AiOverview {
  secrets: 'keychain' | 'encrypted_file' | 'memory';
  hosted: boolean;
  providers: Provider[];
  features: Feature[];
  plugins: PluginRow[];
  students: StudentRow[];
  privateTerms: string[];
}

const INVALIDATE = ['ai.', 'draft.', 'tutor.'];
/** The helpers younger-student mode allows: voice and read-aloud (`YOUNG_HELPERS`). */
const YOUNG_HELPERS = ['word_help', 'dictation'];
/** Helpers with a daily minute limit (`MINUTE_HELPERS`). */
const MINUTE_HELPERS = ['hint_tutor', 'writing_coach', 'practice_quiz'];
const DEFAULT_MINUTES = 20;
const DEFAULT_HINTS = 3;
const TABS = ['providers', 'features', 'students', 'apps', 'inbox', 'log'] as const;
type Tab = (typeof TABS)[number];

/** Names the inbox shows for features, plugins and providers. */
function names(o: AiOverview) {
  return {
    features: Object.fromEntries(o.features.map((f) => [f.key, f.label])),
    plugins: Object.fromEntries(o.plugins.map((p) => [p.pluginId, p.name])),
    providers: Object.fromEntries(o.providers.map((p) => [p.id, { label: p.label, local: p.locality === 'local' }])),
  };
}

const logFeatures = (o: AiOverview, apps: Connection[]) => [
  ...o.features.map((f) => ({ key: f.key, label: f.label })),
  ...o.plugins.map((p) => ({ key: `plugin:${p.pluginId}`, label: p.name })),
  ...apps.map((a) => ({ key: `app:${a.id}`, label: a.appName })),
];

/** The AI log, filterable by feature, plugin or connected AI app (S313). */
function LogTab({ o }: { o: AiOverview }) {
  const apps = useCommand<Connection[]>('mcp.connection.list', {});
  return <AiLog features={logFeatures(o, apps.data ?? [])} />;
}

const dollars = (cents: number) => `$${(cents / 100).toFixed(2)}`;

/** Settings → AI (AI_INTEGRATION §7, AISettings.dc.html): off until you turn it on. */
export function AISettings() {
  const data = useCommand<AiOverview>('ai.settings', {});
  // `?tab=inbox` (the link under an AI action) opens that tab.
  const [params] = useSearchParams();
  const asked = params.get('tab');
  const [tab, setTab] = useState<Tab>(TABS.find((x) => x === asked) ?? 'providers');
  const o = data.data;
  const on = [...(o?.features ?? []).map((f) => f.setting), ...(o?.plugins ?? []).map((p) => p.setting)].filter(
    (s) => s.enabled,
  );
  const cloud = on.filter((s) => s.allowCloud).length;
  return (
    <div className="stack ai-settings">
      <p className="muted">{t('aiSettings.intro')}</p>
      {o && (
        <div className="ai-leaves" role="status">
          <strong>{t('aiSettings.leavesTitle')}</strong>
          <span>{t('aiSettings.leavesLocal', { n: on.length - cloud })}</span>
          <span>{cloud ? t('aiSettings.leavesCloud', { n: cloud }) : t('aiSettings.leavesNone')}</span>
          <span>{t('aiSettings.namesReplaced')}</span>
        </div>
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
        {o && tab === 'apps' && <AppsTab hosted={o.hosted} />}
        {tab === 'inbox' && (
          <>
            <AskHearth />
            <AiCompose />
            <DraftsInbox names={o && names(o)} />
          </>
        )}
        {o && tab === 'log' && <LogTab o={o} />}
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
      {/* The mockup's grid: local, cloud and the dashed "Add a provider" card side by side. */}
      <div className="ai-providers">
        {/* Shown without local providers too, so speech can be set up on its own (S346). */}
        <section aria-labelledby="ai-local-h" className="stack">
          <h2 id="ai-local-h">{t('aiSettings.local')}</h2>
          {local.map((p) => (
            <ProviderCard key={p.id} p={p} o={o} />
          ))}
          <SpeechCard hosted={o.hosted} />
        </section>
        {cloud.length > 0 && (
          <section aria-labelledby="ai-cloud-h" className="stack">
            <h2 id="ai-cloud-h">{t('aiSettings.cloud')}</h2>
            {cloud.map((p) => (
              <ProviderCard key={p.id} p={p} o={o} />
            ))}
          </section>
        )}
        <Card className="ai-add-provider" title={t('aiSettings.addTitle')}>
          <p className="small muted">{t('aiSettings.addBody')}</p>
          <div className="row">
            <Button variant="primary" onClick={() => setAdding('local')}>
              {t('aiSettings.addLocal')}
            </Button>
            <Button onClick={() => setAdding('cloud')}>{t('aiSettings.addCloud')}</Button>
          </div>
        </Card>
      </div>
      <PrivateWords terms={o.privateTerms} />
      {adding && <AddProvider where={adding} hosted={o.hosted} onClose={() => setAdding(null)} />}
    </div>
  );
}

function ProviderCard({ p, o }: { p: Provider; o: AiOverview }) {
  const toast = useToast();
  const refresh = useMutationCommand('ai.provider.refreshModels', INVALIDATE);
  const remove = useMutationCommand('ai.provider.remove', INVALIDATE);
  const [editing, setEditing] = useState(false);
  const fail = (e: unknown) => toast.show((e as ApiError).message, { tone: 'error' });
  const used = o.features.filter((f) => f.setting.enabled && p.models.some((m) => m.id === f.setting.modelId)).length;
  const keyWhere = t(`aiSettings.key_${o.secrets}`);
  // The header pill: a local provider is connected once it listed models (adding it and Re-check
  // both list them, so none means none were found); a cloud one says how many features use it.
  const status =
    p.locality === 'local' ? (
      p.models.length > 0 ? (
        <Pill tone="success">{t('aiSettings.connected')}</Pill>
      ) : (
        <Pill tone="warn">{t('aiSettings.noModelsPill')}</Pill>
      )
    ) : used > 0 ? (
      <Pill tone="warn">{used === 1 ? t('aiSettings.usedByOne') : t('aiSettings.usedBy', { n: used })}</Pill>
    ) : null;
  return (
    <Card title={p.label} actions={status}>
      <p className="small muted">
        {`${p.baseUrl} · ${t(`aiSettings.kind_${p.kind}`)}`}
        {p.locality === 'cloud' && ` · ${p.hasKey ? keyWhere : t('aiSettings.noKey')}`}
      </p>
      {p.locality === 'cloud' && (
        <div className="ai-spend">
          <p className="small">
            {p.monthlyBudgetCents != null
              ? t('aiSettings.spent', { spent: dollars(p.spentCents), budget: dollars(p.monthlyBudgetCents) })
              : t('aiSettings.spentNoBudget', { spent: dollars(p.spentCents) })}
          </p>
          {/* The line above says the same, so the bar is hidden from screen readers. */}
          {p.monthlyBudgetCents != null && p.monthlyBudgetCents > 0 && (
            <div className="ai-budget" aria-hidden="true" data-testid="ai-budget">
              <div style={{ width: `${Math.min(100, (p.spentCents / p.monthlyBudgetCents) * 100)}%` }} />
            </div>
          )}
        </div>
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
        {/* The mockup: "Re-check models" and "Edit" side by side on both cards. */}
        <Button size="small" onClick={() => setEditing(true)}>
          {t('aiSettings.editProvider')}
          <span className="visually-hidden">{`: ${p.label}`}</span>
        </Button>
        <Button size="small" onClick={() => remove.mutate({ id: p.id }, { onError: fail })}>
          {t('aiSettings.remove')}
          <span className="visually-hidden">{`: ${p.label}`}</span>
        </Button>
      </div>
      {editing && p.locality === 'cloud' && <EditCloudDialog p={p} onClose={() => setEditing(false)} />}
      {editing && p.locality === 'local' && (
        <EditLocalDialog p={p} hosted={o.hosted} onClose={() => setEditing(false)} />
      )}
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

/** The cloud card's Edit (AISettings.dc.html): a new API key, sent once and never shown, and the
 * monthly budget. A blank key keeps the current one. */
function EditCloudDialog({ p, onClose }: { p: Provider; onClose: () => void }) {
  const set = useMutationCommand('ai.provider.setBudget', INVALIDATE);
  const setKey = useMutationCommand('ai.provider.setKey', INVALIDATE);
  const [v, setV] = useState(p.monthlyBudgetCents != null ? (p.monthlyBudgetCents / 100).toFixed(2) : '');
  const [key, setKeyV] = useState('');
  const [err, setErr] = useState<string | null>(null);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    // Check the budget before anything is sent, so a typo never clears the cap or half-saves.
    const n = Number(v);
    if (v.trim() !== '' && (!Number.isFinite(n) || n < 0)) {
      setErr(t('aiSettings.budgetInvalid'));
      return;
    }
    setErr(null);
    const cents = v.trim() === '' ? null : Math.round(n * 100);
    const saveBudget = () => set.mutate({ id: p.id, monthlyBudgetCents: cents }, { onSuccess: onClose });
    // A blank or whitespace-only key keeps the current one (the server would treat it as "delete").
    const k = key.trim();
    if (k) setKey.mutate({ id: p.id, apiKey: k }, { onSuccess: saveBudget });
    else saveBudget();
  };
  return (
    <Dialog open title={t('aiSettings.editTitle', { name: p.label })} onClose={onClose}>
      <form onSubmit={submit} className="stack">
        <Field
          label={t('aiSettings.newKey')}
          hint={t(p.hasKey ? 'aiSettings.newKeyHint' : 'aiSettings.newKeyHintNone')}
          type="password"
          autoComplete="off"
          value={key}
          onChange={(e) => setKeyV(e.target.value)}
          error={setKey.error ? (setKey.error as ApiError).message : null}
        />
        <Field
          label={t('aiSettings.budgetLabel')}
          hint={t('aiSettings.budgetHint')}
          inputMode="decimal"
          value={v}
          onChange={(e) => setV(e.target.value)}
          error={err ?? (set.error ? (set.error as ApiError).message : null)}
        />
        <div className="dialog-actions">
          <Button type="button" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" variant="primary" disabled={set.isPending || setKey.isPending}>
            {t('common.save')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

interface UpdateResult {
  id: string;
  urlChanged: boolean;
  reachable: boolean | null;
  models: number | null;
  probed: number;
}

/** The local card's Edit (AISettings.dc.html, ADR-164): the add-local form, filled in with the
 * provider's name and address. A new address lists its models again (`ai.provider.update`), which
 * can take a while, so the dialog stays open (Cancel and Escape wait) and says so until it is done.
 * On a hosted Hearth only the name can change, as the server refuses every new address there. */
function EditLocalDialog({ p, hosted, onClose }: { p: Provider; hosted: boolean; onClose: () => void }) {
  const update = useMutationCommand<UpdateResult>('ai.provider.update', INVALIDATE);
  const toast = useToast();
  const [label, setLabel] = useState(p.label);
  const [url, setUrl] = useState(p.baseUrl);
  // Read through a ref so `close` stays the same function and the dialog keeps its focus.
  const pending = useRef(false);
  useEffect(() => {
    pending.current = update.isPending;
  }, [update.isPending]);
  const close = useCallback(() => {
    if (!pending.current) onClose();
  }, [onClose]);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    update.mutate(
      { id: p.id, label, baseUrl: hosted ? p.baseUrl : url },
      {
        onSuccess: (r) => {
          toast.show(
            !r.urlChanged
              ? t('aiSettings.providerSaved')
              : r.reachable
                ? t('aiSettings.movedFound', { n: r.models ?? 0 })
                : t('aiSettings.movedUnreachable'),
          );
          onClose();
        },
      },
    );
  };
  // A refused name or address is shown on its field; anything else under the form.
  const error = update.error as ApiError | null;
  const field = error?.details?.field;
  const on = (f: string) => (error && field === f ? error.message : null);
  return (
    <Dialog open title={t('aiSettings.editTitle', { name: p.label })} onClose={close}>
      <form onSubmit={submit} className="stack">
        <Field
          label={t('aiSettings.name')}
          value={label}
          onChange={(e) => setLabel(e.target.value)}
          error={on('label')}
          required
        />
        <Field
          label={t('aiSettings.url')}
          hint={hosted ? t('aiSettings.hostedEdit') : t('aiSettings.urlLocalHint')}
          value={hosted ? p.baseUrl : url}
          onChange={(e) => setUrl(e.target.value)}
          readOnly={hosted}
          error={on('baseUrl')}
          required
        />
        {error && field !== 'label' && field !== 'baseUrl' && <p role="alert">{error.message}</p>}
        <p role="status" className={update.isPending ? 'muted' : 'visually-hidden'}>
          {update.isPending ? t('aiSettings.savingProvider') : null}
        </p>
        <div className="dialog-actions">
          <Button type="button" onClick={close} disabled={update.isPending}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" variant="primary" disabled={update.isPending}>
            {update.isPending ? t('aiSettings.saving') : t('common.save')}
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
  const row = (
    key: string,
    name: string,
    cls: DataClass,
    available: boolean,
    s: Setting,
    photos = false,
    engine: 'listen' | 'speak' | null = null,
    /** A feature that hears a recording here and sends only the words (voice logging, S348). */
    said = false,
  ) => (
    <tr key={key}>
      <th scope="row">
        <div className="ai-feature-name">
          <span className="ai-feature-label">
            {name}
            {!available && (
              <>
                {' '}
                <Pill tone="neutral">{t('aiSettings.notYet')}</Pill>
              </>
            )}
          </span>
          {has(`aiSettings.featureDesc_${key}`) && (
            <span className="small muted">{t(`aiSettings.featureDesc_${key}`)}</span>
          )}
        </div>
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
        {engine ? (
          <Pill tone="success">
            {t(engine === 'speak' ? 'aiSettings.speech.runsVoice' : 'aiSettings.speech.runsSpeech')}
          </Pill>
        ) : (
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
        )}
      </td>
      <td>
        <p className="small">{t(`aiSettings.class_${cls}`)}</p>
        {photos && <p className="small">{t('ai.photosAsTaken')}</p>}
        {said && <p className="small">{t('aiSettings.features.dataSaid')}</p>}
        {engine ? (
          <p className="small">{t('aiSettings.features.dataNeverLeaves')}</p>
        ) : (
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
        )}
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
            <tbody>
              {o.features.map((f) =>
                row(
                  f.key,
                  f.label,
                  f.class,
                  f.available,
                  f.setting,
                  f.class === 'D2' && (f.needs ?? []).includes('images'),
                  f.engineOnly ? (f.speech ?? 'speak') : null,
                  !f.engineOnly && f.speech === 'listen',
                ),
              )}
            </tbody>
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

/** What a student is into, for interest-based word problems (S333): one per line, like the private
 * words. Shown only once the word problems feature ships. */
function Interests({ studentId, name, interests }: { studentId: string; name: string; interests: string[] }) {
  const set = useMutationCommand('ai.student.setInterests', INVALIDATE);
  const toast = useToast();
  const [text, setText] = useState(interests.join('\n'));
  return (
    <form
      className="stack"
      onSubmit={(e) => {
        e.preventDefault();
        set.mutate(
          { studentId, interests: text.split('\n') },
          {
            onSuccess: () => toast.show(t('aiSettings.interestsSaved')),
            onError: (er) => toast.show((er as ApiError).message, { tone: 'error' }),
          },
        );
      }}
    >
      <TextAreaField
        label={t('aiSettings.interestsLabel', { name })}
        hint={t('aiSettings.interestsHint')}
        rows={3}
        value={text}
        onChange={(e) => setText(e.target.value)}
      />
      <div>
        <Button type="submit">{t('common.save')}</Button>
      </div>
    </form>
  );
}

/** A number field's value: null when blank (the default applies). */
function limitValue(v: string): number | null {
  const n = Number.parseInt(v, 10);
  return v.trim() === '' || Number.isNaN(n) ? null : n;
}

/** One student's helpers (S349, ADR-149): a switch per helper, the limits behind "Change limits",
 * the mockup's note from the student's own numbers, and the link to read their conversations.
 * Every control sends the switch and both limits, because the server keeps exactly what it gets. */
function StudentCard({ s, interests }: { s: StudentRow; interests: boolean }) {
  const set = useMutationCommand('ai.student.set', INVALIDATE);
  const toast = useToast();
  const [limitsOpen, setLimitsOpen] = useState(false);
  const younger = s.younger === true;
  const save = (
    f: StudentFeature,
    patch: { enabled?: boolean; dailyMinutes?: number | null; hintsPerProblem?: number | null },
  ) =>
    set.mutate(
      {
        studentId: s.id,
        key: f.key,
        enabled: f.enabled,
        // Only the helpers that have a limit send one (the server refuses it for the others).
        dailyMinutes: MINUTE_HELPERS.includes(f.key) ? f.dailyMinutes : null,
        hintsPerProblem: f.key === 'hint_tutor' ? (f.hintsPerProblem ?? null) : null,
        ...patch,
      },
      { onError: (e) => toast.show((e as ApiError).message, { tone: 'error' }) },
    );
  const hint = s.features.find((f) => f.key === 'hint_tutor');
  const timed = s.features.filter((f) => MINUTE_HELPERS.includes(f.key));
  const conversations = s.conversations ?? 0;
  const blocked = s.blocked ?? 0;
  return (
    <Card title={s.name}>
      <ul className="plain-list stack">
        {s.features.map((f) => {
          const youngBlocked = f.youngBlocked ?? (younger && !YOUNG_HELPERS.includes(f.key));
          return (
            <li key={f.key} className="stack">
              <div className="row wrap">
                <Switch
                  on={f.enabled}
                  disabled={!f.enabled && (!f.available || youngBlocked)}
                  label={t('aiSettings.helperFor', { helper: f.label, name: s.name })}
                  onChange={(v) => save(f, { enabled: v })}
                />
                <span>
                  <strong>{f.label}</strong> <span className="small muted">{t(`aiSettings.helper_${f.key}`)}</span>
                </span>
                {!f.available && <Pill tone="neutral">{t('aiSettings.notYet')}</Pill>}
                {f.available && f.ready === false && !youngBlocked && (
                  <span className="row">
                    <Pill tone="neutral">{t('aiSettings.notReady')}</Pill>
                    <span className="small muted">{t('aiSettings.notReadyHint')}</span>
                  </span>
                )}
              </div>
              {f.enabled && f.householdOn === false && <p className="small muted">{t('aiSettings.householdOff')}</p>}
            </li>
          );
        })}
      </ul>
      {younger ? (
        <p className="small muted">{t('aiSettings.youngerNote')}</p>
      ) : (
        <>
          {hint && (
            <p className="small muted">
              {t('aiSettings.tutorNote', {
                minutes: hint.dailyMinutes ?? DEFAULT_MINUTES,
                hints: hint.hintsPerProblem ?? DEFAULT_HINTS,
              })}
            </p>
          )}
          <div>
            <Button size="small" aria-expanded={limitsOpen} onClick={() => setLimitsOpen((v) => !v)}>
              {t('aiSettings.changeLimits')}
            </Button>
          </div>
          {limitsOpen && (
            <div className="row wrap">
              {timed.map((f) => (
                <Field
                  key={f.key}
                  type="number"
                  inputMode="numeric"
                  min={1}
                  max={600}
                  label={t('aiSettings.dailyMinutesFor', { helper: f.label, name: s.name })}
                  placeholder={String(DEFAULT_MINUTES)}
                  defaultValue={f.dailyMinutes ?? ''}
                  onBlur={(e) => {
                    const v = limitValue(e.target.value);
                    if (v !== f.dailyMinutes) save(f, { dailyMinutes: v });
                  }}
                />
              ))}
              {hint && (
                <Field
                  type="number"
                  inputMode="numeric"
                  min={1}
                  max={10}
                  label={t('aiSettings.hintsFor', { name: s.name })}
                  placeholder={String(DEFAULT_HINTS)}
                  defaultValue={hint.hintsPerProblem ?? ''}
                  onBlur={(e) => {
                    const v = limitValue(e.target.value);
                    if (v !== (hint.hintsPerProblem ?? null)) save(hint, { hintsPerProblem: v });
                  }}
                />
              )}
            </div>
          )}
        </>
      )}
      {conversations > 0 && (
        <p>
          <Link to={`/settings/ai/conversations?student=${encodeURIComponent(s.id)}`}>
            {blocked > 0
              ? t('aiSettings.readConversationsBlocked', { n: conversations, blocked })
              : t('aiSettings.readConversations', { n: conversations })}
          </Link>
        </p>
      )}
      {interests && <Interests studentId={s.id} name={s.name} interests={s.interests ?? []} />}
    </Card>
  );
}

function StudentsTab({ o }: { o: AiOverview }) {
  const interests = o.features.some((f) => f.key === 'word_problems' && f.available);
  if (o.students.length === 0) return <EmptyState>{t('aiSettings.noStudents')}</EmptyState>;
  return (
    <div className="stack">
      <p className="small muted">{t('aiSettings.studentsBody')}</p>
      <div className="ai-students">
        {o.students.map((s) => (
          <StudentCard key={s.id} s={s} interests={interests} />
        ))}
      </div>
    </div>
  );
}

type Scope = 'read' | 'draft' | 'admin';
type Transport = 'stdio' | 'http' | 'oauth';

/** A connected AI app (`mcp.connection.list`); the token itself is never listed. */
export interface Connection {
  id: string;
  appName: string;
  scope: Scope;
  transport: Transport;
  createdBy: string;
  createdAt: string;
  expiresAt: string;
  lastUsedAt: string | null;
  revokedAt: string | null;
}
/** `server.mcpInfo` (desktop only): how an app on this computer starts `hearth-mcp`. */
interface McpInfo {
  command: string;
  exists: boolean;
  householdId: string;
  running: boolean;
}
interface ServerStatus {
  enabled: boolean;
  port: number;
  urls: string[];
}
interface Created {
  connection: Connection;
  token: string;
  householdId: string;
}

const SCOPE_LABEL: Record<Scope, string> = {
  read: 'aiSettings.scopeRead',
  draft: 'aiSettings.scopeDraft',
  admin: 'aiSettings.scopeAdmin',
};
const WHERE_LABEL: Record<Transport, string> = {
  stdio: 'aiSettings.whereStdio',
  http: 'aiSettings.whereHttp',
  oauth: 'aiSettings.whereOauth',
};

/** "2 hours ago", "yesterday": how long since an app last used its connection. */
function ago(iso: string, now: number): string {
  const mins = Math.max(0, Math.floor((now - Date.parse(iso)) / 60_000));
  if (mins < 1) return t('aiSettings.agoNow');
  if (mins < 60) return mins === 1 ? t('aiSettings.agoMinute') : t('aiSettings.agoMinutes', { n: mins });
  const hours = Math.floor(mins / 60);
  if (hours < 24) return hours === 1 ? t('aiSettings.agoHour') : t('aiSettings.agoHours', { n: hours });
  const days = Math.floor(hours / 24);
  return days === 1 ? t('aiSettings.agoYesterday') : t('aiSettings.agoDays', { n: days });
}

const monthDay = (iso: string) => new Date(iso).toLocaleDateString('en-US', { month: 'short', day: 'numeric' });

function CodeBlock({ children }: { children: string }) {
  return (
    <pre className="mcp-code">
      <code>{children}</code>
    </pre>
  );
}

/**
 * Where an app on another device reaches `/mcp`: null while the household server is off, undefined
 * while the desktop is still asking.
 */
function useHttpUrl(desktop: boolean): string | null | undefined {
  const status = useCommand<ServerStatus>('server.status', {}, { enabled: desktop });
  if (!desktop) return `${window.location.origin}/mcp`;
  if (!status.data) return status.isError ? null : undefined;
  const base = status.data.urls[0];
  return base ? `${base}/mcp` : null;
}

/**
 * Settings → AI → Connected apps (AISettings.dc.html, apps tab; AI_INTEGRATION §3.3): the apps a
 * guardian connected over MCP, and a token to connect another. The token is shown once.
 */
function AppsTab({ hosted }: { hosted: boolean }) {
  const desktop = isTauri();
  const list = useCommand<Connection[]>('mcp.connection.list', {});
  const info = useCommand<McpInfo>('server.mcpInfo', {}, { enabled: desktop });
  const httpUrl = useHttpUrl(desktop);
  const revoke = useMutationCommand<Connection, { id: string }>('mcp.connection.revoke', ['mcp.connection.']);
  const toast = useToast();
  const [creating, setCreating] = useState(false);
  const apps = list.data ?? [];
  // Ages are as of when the list was fetched (a refetch moves them on).
  const now = list.dataUpdatedAt;
  const stdio = desktop && !hosted ? info.data : undefined;
  return (
    <div className="mcp-apps">
      <Card title={t('aiSettings.appsTitle')} className="mcp-apps-list">
        {list.isPending && <p className="muted">{t('common.loading')}</p>}
        {list.data && apps.length === 0 && <EmptyState>{t('aiSettings.noApps')}</EmptyState>}
        {apps.length > 0 && (
          <ul className="plain-list stack" aria-label={t('aiSettings.appsList')}>
            {apps.map((a) => {
              const expired = Date.parse(a.expiresAt) <= now;
              return (
                <li key={a.id} className="mcp-app">
                  <div className="mcp-app-text">
                    <strong>{a.appName}</strong>
                    <span className="small muted">
                      {[
                        t(WHERE_LABEL[a.transport]),
                        a.lastUsedAt
                          ? t('aiSettings.lastUsed', { when: ago(a.lastUsedAt, now) })
                          : t('aiSettings.neverUsed'),
                        t('aiSettings.expires', { date: monthDay(a.expiresAt) }),
                      ].join(' · ')}
                    </span>
                  </div>
                  <div className="row">
                    {expired ? (
                      <Pill tone="neutral">{t('aiSettings.expired')}</Pill>
                    ) : (
                      <Pill tone="primary">{t(SCOPE_LABEL[a.scope])}</Pill>
                    )}
                    <Button
                      size="small"
                      className="mcp-revoke"
                      disabled={revoke.isPending}
                      onClick={() =>
                        revoke.mutate(
                          { id: a.id },
                          { onError: (e) => toast.show((e as ApiError).message, { tone: 'error' }) },
                        )
                      }
                    >
                      {t('aiSettings.revoke')}
                      <span className="visually-hidden">{`: ${a.appName}`}</span>
                    </Button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
        <p className="small muted">{t('aiSettings.appsBody')}</p>
      </Card>
      <Card title={t('aiSettings.connectTitle')} className="mcp-connect">
        {stdio && (
          <>
            <span className="small">{t('aiSettings.stdioLabel')}</span>
            {stdio.exists ? (
              <>
                <CodeBlock>{`hearth-mcp --household ${stdio.householdId}`}</CodeBlock>
                <p className="small muted">{t('aiSettings.stdioNotice')}</p>
              </>
            ) : (
              <p className="small muted">{t('aiSettings.mcpNotInstalled')}</p>
            )}
          </>
        )}
        <span className="small">{t('aiSettings.httpLabel')}</span>
        {httpUrl ? (
          <CodeBlock>{httpUrl}</CodeBlock>
        ) : (
          httpUrl === null && <p className="small muted">{t('aiSettings.turnOnServerFirst')}</p>
        )}
        {hosted ? (
          <p className="small muted">{t('aiSettings.hostedConnect')}</p>
        ) : (
          <div>
            <Button variant="primary" onClick={() => setCreating(true)}>
              {t('aiSettings.createToken')}
            </Button>
          </div>
        )}
      </Card>
      {creating && (
        <CreateConnection
          stdio={stdio?.exists ? stdio : undefined}
          httpUrl={httpUrl ?? null}
          onClose={() => setCreating(false)}
        />
      )}
    </div>
  );
}

/**
 * Create a connection, then show its token and setup once. The token is kept only in this
 * dialog's state: the create call goes around react-query so no cache holds it (Critique C11),
 * and closing the dialog drops it.
 */
function CreateConnection({
  stdio,
  httpUrl,
  onClose,
}: {
  stdio: McpInfo | undefined;
  httpUrl: string | null;
  onClose: () => void;
}) {
  const qc = useQueryClient();
  const [appName, setAppName] = useState('');
  const [transport, setTransport] = useState<'stdio' | 'http'>(stdio ? 'stdio' : 'http');
  const [scope, setScope] = useState<Scope>('read');
  const [understand, setUnderstand] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<Created | null>(null);
  const close = () => {
    setCreated(null);
    onClose();
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    call<Created>('mcp.connection.create', { appName, scope, transport, acknowledgeAdmin: scope === 'admin' })
      .then((r) => {
        setCreated(r);
        void qc.invalidateQueries({
          predicate: (q) => typeof q.queryKey[0] === 'string' && q.queryKey[0].startsWith('mcp.connection.'),
        });
      })
      .catch((er: unknown) => setError((er as ApiError).message))
      .finally(() => setBusy(false));
  };
  if (created) {
    const c = created.connection;
    const setup =
      c.transport === 'stdio'
        ? {
            mcpServers: {
              hearth: {
                command: stdio?.command ?? 'hearth-mcp',
                args: ['--household', created.householdId],
                env: { HEARTH_MCP_TOKEN: created.token },
              },
            },
          }
        : httpUrl
          ? { url: httpUrl, headers: { Authorization: `Bearer ${created.token}` } }
          : null;
    const setupText = setup ? JSON.stringify(setup, null, 2) : '';
    return (
      <Dialog open title={t('aiSettings.createdTitle', { name: c.appName })} onClose={close}>
        <div className="stack">
          <p role="status">
            <strong>{t('aiSettings.tokenOnce')}</strong>
          </p>
          <span className="small">{t('aiSettings.tokenLabel')}</span>
          <CodeBlock>{created.token}</CodeBlock>
          <div>
            <Button size="small" onClick={() => void navigator.clipboard?.writeText(created.token)}>
              {t('aiSettings.copy')}
              <span className="visually-hidden">{`: ${t('aiSettings.tokenLabel')}`}</span>
            </Button>
          </div>
          <span className="small">{t('aiSettings.setupLabel')}</span>
          {setup ? (
            <>
              <CodeBlock>{setupText}</CodeBlock>
              <div>
                <Button size="small" onClick={() => void navigator.clipboard?.writeText(setupText)}>
                  {t('aiSettings.copy')}
                  <span className="visually-hidden">{`: ${t('aiSettings.setupLabel')}`}</span>
                </Button>
              </div>
            </>
          ) : (
            <p className="small muted">{t('aiSettings.turnOnServerFirst')}</p>
          )}
          {c.transport === 'stdio' && <p className="small muted">{t('aiSettings.stdioNotice')}</p>}
          <div className="dialog-actions">
            <Button variant="primary" onClick={close}>
              {t('aiSettings.done')}
            </Button>
          </div>
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog open title={t('aiSettings.createTitle')} onClose={close}>
      <form onSubmit={submit} className="stack">
        <Field
          label={t('aiSettings.appName')}
          value={appName}
          maxLength={80}
          onChange={(e) => setAppName(e.target.value)}
          required
        />
        <SelectField
          label={t('aiSettings.connectsFrom')}
          value={transport}
          onChange={(e) => setTransport(e.target.value as 'stdio' | 'http')}
        >
          {stdio && <option value="stdio">{t('aiSettings.whereStdio')}</option>}
          <option value="http">{t('aiSettings.whereHttp')}</option>
        </SelectField>
        <SelectField label={t('aiSettings.access')} value={scope} onChange={(e) => setScope(e.target.value as Scope)}>
          <option value="read">{t('aiSettings.scopeRead')}</option>
          <option value="draft">{t('aiSettings.scopeDraft')}</option>
          {understand && <option value="admin">{t('aiSettings.scopeAdmin')}</option>}
        </SelectField>
        <Checkbox
          label={t('aiSettings.adminUnderstand')}
          checked={understand}
          onChange={(e) => {
            setUnderstand(e.target.checked);
            if (!e.target.checked && scope === 'admin') setScope('draft');
          }}
        />
        <p className="small muted">{t('aiSettings.adminHelp')}</p>
        <p className="small">{t('aiSettings.cloudNotice')}</p>
        {error && <p role="alert">{error}</p>}
        <div className="dialog-actions">
          <Button type="button" onClick={close}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" variant="primary" disabled={busy}>
            {t('aiSettings.createToken')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
