import { useState } from 'react';
import { useCommand } from '../../api/hooks';
import { Button, Card, EmptyState, Field, SelectField } from '../../components';
import { toCsv } from '../../components/charts/charts';
import { t } from '../../i18n';
import { saveFile } from '../../lib/download';

export interface LogRow {
  id: string;
  at: string;
  actor: string;
  who: string;
  featureKey: string | null;
  mcpAppId: string | null;
  dataClass: string;
  providerId: string | null;
  provider: string | null;
  local: boolean | null;
  model: string | null;
  tokensIn: number | null;
  tokensOut: number | null;
  costCents: number | null;
  outcome: string;
  /** A speech engine call's audio length (S346). */
  audioMs?: number | null;
}

/** Seconds of audio, to one decimal. */
const seconds = (ms: number) => Math.round(ms / 100) / 10;

/** A plain word for an outcome; refusals by reason, anything unfamiliar as it was logged. */
function outcome(o: string): string {
  const key = `aiLog.outcome_${o}`;
  const v = t(key);
  if (v !== key) return v;
  return o.startsWith('denied_') ? t('aiLog.outcome_denied', { why: o.slice(7).replace(/_/g, ' ') }) : o;
}

/** A connected AI app's call (`mcp:<tool, listing, resource or prompt>`, S313); the app is in Who. */
function mcpCall(key: string): string | null {
  if (!key.startsWith('mcp:')) return null;
  const what = key.slice(4);
  return what === 'auth' ? t('aiLog.mcpAuth') : t('aiLog.mcpCall', { what });
}

const when = (iso: string) =>
  new Date(iso).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });

/** The AI log (AI_INTEGRATION §7): every model call and refusal, who asked, what data class, where
 * it went, tokens and outcome. Never the text itself. Exportable as CSV. */
export function AiLog({ features }: { features: { key: string; label: string }[] }) {
  const [feature, setFeature] = useState('');
  const [kind, setKind] = useState('');
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const filter = {
    ...(feature ? { feature } : {}),
    ...(kind ? { kind } : {}),
    ...(from ? { from } : {}),
    ...(to ? { to } : {}),
  };
  const log = useCommand<LogRow[]>('ai.log', filter);
  const rows = log.data ?? [];
  const label = (k: string | null) => (k ? (features.find((f) => f.key === k)?.label ?? mcpCall(k) ?? k) : '');
  const where = (r: LogRow) =>
    r.provider
      ? `${r.local ? t('aiLog.local') : t('aiLog.cloud')} · ${r.provider}${r.model ? ` · ${r.model}` : ''}`
      : '';
  const columns = [
    t('aiLog.when'),
    t('aiLog.who'),
    t('aiLog.feature'),
    t('aiLog.data'),
    t('aiLog.where'),
    t('aiLog.tokens'),
    t('aiLog.cost'),
    t('aiLog.outcome'),
  ];
  // Speech engine calls carry audio, not tokens: the screen shows it in the tokens cell, and the
  // CSV also gets its own column.
  const tokens = (r: LogRow) =>
    r.audioMs != null
      ? t('aiLog.audio', { seconds: seconds(r.audioMs) })
      : r.tokensIn != null || r.tokensOut != null
        ? `${r.tokensIn ?? 0} / ${r.tokensOut ?? 0}`
        : '';
  const cells = (r: LogRow) => [
    r.at,
    r.who,
    label(r.featureKey) || r.mcpAppId || '',
    r.dataClass,
    where(r),
    tokens(r),
    r.costCents != null ? `$${(r.costCents / 100).toFixed(2)}` : '',
    outcome(r.outcome),
  ];
  const download = () => {
    const bytes = new TextEncoder().encode(
      toCsv(
        [...columns, t('aiLog.audioColumn')],
        rows.map((r) => [...cells(r), r.audioMs != null ? String(seconds(r.audioMs)) : '']),
      ),
    );
    let bin = '';
    bytes.forEach((b) => (bin += String.fromCharCode(b)));
    saveFile({ fileName: 'ai-log.csv', mime: 'text/csv', dataBase64: btoa(bin) });
  };
  return (
    <Card title={t('aiLog.title')}>
      <p className="small muted">{t('aiLog.body')}</p>
      <div className="row wrap ai-log-filters">
        <SelectField label={t('aiLog.feature')} value={feature} onChange={(e) => setFeature(e.target.value)}>
          <option value="">{t('aiLog.allFeatures')}</option>
          {features.map((f) => (
            <option key={f.key} value={f.key}>
              {f.label}
            </option>
          ))}
        </SelectField>
        <SelectField label={t('aiLog.kind')} value={kind} onChange={(e) => setKind(e.target.value)}>
          <option value="">{t('aiLog.kind_all')}</option>
          <option value="answered">{t('aiLog.kind_answered')}</option>
          <option value="refused">{t('aiLog.kind_refused')}</option>
          <option value="failed">{t('aiLog.kind_failed')}</option>
        </SelectField>
        <Field label={t('aiLog.from')} type="date" value={from} onChange={(e) => setFrom(e.target.value)} />
        <Field label={t('aiLog.to')} type="date" value={to} onChange={(e) => setTo(e.target.value)} />
        <Button onClick={download} disabled={rows.length === 0}>
          {t('aiLog.download')}
        </Button>
      </div>
      {log.isPending && <p className="muted">{t('common.loading')}</p>}
      {log.data && rows.length === 0 && <EmptyState>{t('aiLog.empty')}</EmptyState>}
      {rows.length > 0 && (
        <div className="table-scroll">
          <table className="data-table">
            <caption className="visually-hidden">{t('aiLog.title')}</caption>
            <thead>
              <tr>
                {columns.map((c) => (
                  <th key={c} scope="col">
                    {c}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => {
                const c = cells(r);
                return (
                  <tr key={r.id}>
                    <th scope="row">{when(r.at)}</th>
                    {c.slice(1).map((v, i) => (
                      <td key={i}>{v}</td>
                    ))}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  );
}
