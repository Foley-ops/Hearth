import { useId, useState, type FormEvent } from 'react';
import { Link } from 'react-router';
import { Button, Checkbox, Dialog, Field, SelectField } from '../../../components';
import { t } from '../../../i18n';
import './plugin-ui.css';

/** Plugin API v1 §8: a plugin's view is JSON that Hearth renders with its own components. */
export type Cell = string | number | null;

export type Block =
  | { type: 'text'; text: string }
  | { type: 'stat'; label: string; value: string | number; note?: string }
  | { type: 'table'; caption?: string; columns: string[]; rows: Cell[][] }
  | {
      type: 'chart';
      kind: 'bar' | 'line' | 'dot';
      title?: string;
      x: (string | number)[];
      series: { name: string; values: (number | null)[] }[];
    }
  | { type: 'list'; ordered?: boolean; items: string[] }
  | { type: 'form'; schema: FormSchema; action: string; submit_label?: string }
  | { type: 'button'; label: string; action: string; params?: Record<string, unknown> }
  | { type: 'link'; label: string; href: string }
  | { type: 'divider' };

export interface FormSchema {
  type?: 'object';
  properties?: Record<string, FieldSchema>;
  required?: string[];
}

export interface FieldSchema {
  type?: 'string' | 'number' | 'integer' | 'boolean';
  title?: string;
  description?: string;
  enum?: (string | number)[];
  default?: string | number | boolean;
  minimum?: number;
  maximum?: number;
  maxLength?: number;
}

export interface UiDocument {
  ui: '1';
  title: string;
  blocks: Block[];
}

const KINDS = ['text', 'stat', 'table', 'chart', 'list', 'form', 'button', 'link', 'divider'] as const;
const ACTION = /^[a-z][a-z0-9_]*$/;
// A Hearth route (one leading slash, never `//host`) or an https URL.
const HREF = /^(\/([A-Za-z0-9_?=&.-][A-Za-z0-9/_?=&.-]*)?|https:\/\/\S+)$/;

const isStr = (v: unknown): v is string => typeof v === 'string';
const isScalar = (v: unknown) => typeof v === 'string' || typeof v === 'number';

/** Check a document before rendering anything. Unknown block types reject the whole view. */
export function checkDocument(doc: unknown): { ok: true; doc: UiDocument } | { ok: false; error: string } {
  const d = doc as Partial<UiDocument> | null;
  if (!d || typeof d !== 'object' || d.ui !== '1') return { ok: false, error: 'not a version 1 UI document' };
  if (!isStr(d.title) || !Array.isArray(d.blocks)) return { ok: false, error: 'a document has a title and blocks' };
  for (const [i, raw] of d.blocks.entries()) {
    const b = raw as Record<string, unknown>;
    const at = `block ${i + 1}`;
    if (!b || !KINDS.includes(b.type as (typeof KINDS)[number])) {
      return { ok: false, error: `${at}: unknown block type ${JSON.stringify(b?.type)}` };
    }
    const bad = (what: string) => ({ ok: false as const, error: `${at} (${String(b.type)}): ${what}` });
    switch (b.type) {
      case 'text':
        if (!isStr(b.text)) return bad('text is required');
        break;
      case 'stat':
        if (!isStr(b.label) || !isScalar(b.value)) return bad('label and value are required');
        break;
      case 'table':
        if (!Array.isArray(b.columns) || !Array.isArray(b.rows) || !b.rows.every(Array.isArray)) {
          return bad('columns and rows are lists');
        }
        break;
      case 'chart':
        if (!['bar', 'line', 'dot'].includes(b.kind as string)) return bad('kind is bar, line or dot');
        if (!Array.isArray(b.x) || !Array.isArray(b.series) || b.series.length === 0)
          return bad('x and series are required');
        break;
      case 'list':
        if (!Array.isArray(b.items) || !b.items.every(isStr)) return bad('items is a list of text');
        break;
      case 'form':
        if (!b.schema || typeof b.schema !== 'object' || !isStr(b.action) || !ACTION.test(b.action)) {
          return bad('schema and action are required');
        }
        break;
      case 'button':
        if (!isStr(b.label) || !isStr(b.action) || !ACTION.test(b.action)) return bad('label and action are required');
        break;
      case 'link':
        if (!isStr(b.label) || !isStr(b.href) || !HREF.test(b.href)) {
          return bad('href is a Hearth route or an https URL');
        }
        break;
    }
  }
  return { ok: true, doc: d as UiDocument };
}

export type ActionHandler = (action: string, params: Record<string, unknown>) => void;

const W = 560;
const H = 200;
const PAD = 36;
const COLORS = ['blue', 'amber', 'plum', 'teal'];
const DASHES = ['', '6 4', '2 3', '10 3 2 3'];

function Chart({ b }: { b: Extract<Block, { type: 'chart' }> }) {
  const all = b.series.flatMap((s) => s.values).filter((v): v is number => typeof v === 'number');
  const max = Math.max(0, ...all);
  const min = Math.min(0, ...all);
  const span = max - min || 1;
  const n = Math.max(b.x.length, 1);
  const step = (W - 2 * PAD) / n;
  const xAt = (i: number) => PAD + step * i + step / 2;
  const yAt = (v: number) => H - PAD - ((v - min) / span) * (H - 2 * PAD);
  const label = b.title ?? t('pluginUi.chart', { n: b.series.length });
  const barW = Math.max(2, (step * 0.8) / b.series.length);
  return (
    <figure className="plugin-chart">
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={label}>
        <line x1={PAD} y1={yAt(0)} x2={W - PAD} y2={yAt(0)} className="axis" />
        <text x={4} y={yAt(max) + 4} className="tick">
          {max}
        </text>
        {b.x.map((x, i) => (
          <text key={i} x={xAt(i)} y={H - PAD + 16} className="tick" textAnchor="middle">
            {x}
          </text>
        ))}
        {b.series.map((s, si) => {
          const cls = `series-${COLORS[si % COLORS.length]}`;
          const pts = s.values
            .map((v, i) => (typeof v === 'number' ? ([xAt(i), yAt(v)] as const) : null))
            .filter((p): p is readonly [number, number] => p !== null);
          if (b.kind === 'bar') {
            return (
              <g key={s.name} className={cls}>
                {s.values.map((v, i) =>
                  typeof v === 'number' ? (
                    <rect
                      key={i}
                      x={xAt(i) - (step * 0.8) / 2 + si * barW}
                      y={Math.min(yAt(v), yAt(0))}
                      width={barW - 1}
                      height={Math.abs(yAt(0) - yAt(v))}
                    />
                  ) : null,
                )}
              </g>
            );
          }
          return (
            <g key={s.name} className={cls}>
              {b.kind === 'line' && (
                <polyline
                  fill="none"
                  strokeWidth={2}
                  strokeDasharray={DASHES[si % DASHES.length]}
                  points={pts.map((p) => p.join(',')).join(' ')}
                />
              )}
              {pts.map((p, i) => (
                <circle key={i} cx={p[0]} cy={p[1]} r={4} />
              ))}
            </g>
          );
        })}
      </svg>
      <figcaption className="row wrap small muted">
        {b.series.map((s, si) => (
          <span key={s.name} className={`legend series-${COLORS[si % COLORS.length]}`}>
            <svg width="16" height="10" aria-hidden="true">
              <rect width="16" height="10" />
            </svg>
            {s.name}
          </span>
        ))}
      </figcaption>
      {/* The same numbers as a table, for screen readers. */}
      <table className="visually-hidden">
        <caption>{label}</caption>
        <thead>
          <tr>
            <th scope="col">{t('pluginUi.x')}</th>
            {b.series.map((s) => (
              <th key={s.name} scope="col">
                {s.name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {b.x.map((x, i) => (
            <tr key={i}>
              <th scope="row">{x}</th>
              {b.series.map((s) => (
                <td key={s.name}>{s.values[i] ?? '—'}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </figure>
  );
}

const scalar = (o: unknown) => typeof o === 'string' || typeof o === 'number';
const textOrNone = (o: unknown) => o === undefined || typeof o === 'string';

/**
 * The fields the form block can draw (Plugin API v1 §8): `boolean`, `string`, `number` and
 * `integer` properties, and choice lists of strings or numbers, with a text `title` and
 * `description`. Anything else (objects, arrays, untyped, other choices) is not shown and keeps
 * its default.
 */
export function formFields(schema: FormSchema): [string, FieldSchema][] {
  return Object.entries(schema.properties ?? {}).filter(([, f]) => {
    if (!f || typeof f !== 'object' || !textOrNone(f.title) || !textOrNone(f.description)) return false;
    if (f.type === 'boolean') return true;
    if (f.enum !== undefined) return Array.isArray(f.enum) && f.enum.every(scalar);
    return ['string', 'number', 'integer'].includes(f.type ?? '');
  });
}

/** A yes/no field, with its description and the server's error tied to the checkbox. */
function BoolField({
  label,
  hint,
  error,
  checked,
  onChange,
}: {
  label: string;
  hint?: string;
  error?: string;
  checked: boolean;
  onChange: (v: boolean) => void;
}) {
  const id = useId();
  const [hintId, errId] = [`${id}-hint`, `${id}-err`];
  const describedBy = [hint ? hintId : null, error ? errId : null].filter(Boolean).join(' ') || undefined;
  return (
    <div className="field plugin-check">
      <Checkbox
        label={label}
        checked={checked}
        aria-invalid={error ? true : undefined}
        aria-describedby={describedBy}
        onChange={(e) => onChange(e.target.checked)}
      />
      {hint && (
        <span id={hintId} className="hint">
          {hint}
        </span>
      )}
      {error && (
        <span id={errId} className="error" role="alert">
          {error}
        </span>
      )}
    </div>
  );
}

/**
 * The `form` block: fields from a JSON Schema, submitted to an action. Settings → Plugins draws a
 * plugin's `config_schema` with it too, passing the current `initial` values and the server's
 * field `errors`.
 */
export function PluginForm({
  b,
  onAction,
  initial,
  errors = {},
  busy = false,
}: {
  b: Extract<Block, { type: 'form' }>;
  onAction: ActionHandler;
  initial?: Record<string, unknown>;
  errors?: Record<string, string>;
  busy?: boolean;
}) {
  const props = formFields(b.schema);
  const required = new Set(b.schema.required ?? []);
  const [values, setValues] = useState<Record<string, unknown>>(() =>
    Object.fromEntries(props.map(([k, f]) => [k, initial?.[k] ?? f.default ?? (f.type === 'boolean' ? false : '')])),
  );
  const set = (k: string, v: unknown) => setValues((x) => ({ ...x, [k]: v }));
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const out: Record<string, unknown> = {};
    for (const [k, f] of props) {
      const v = values[k];
      // A choice goes back as the schema's own value (a number stays a number); none chosen is null.
      if (f.enum) out[k] = v === '' ? null : (f.enum.find((o) => String(o) === String(v)) ?? v);
      else if (f.type === 'number' || f.type === 'integer') out[k] = v === '' ? null : Number(v);
      else out[k] = v;
    }
    onAction(b.action, out);
  };
  return (
    <form className="plugin-form stack" onSubmit={submit}>
      {props.map(([k, f]) => {
        const label = f.title ?? k;
        if (f.type === 'boolean') {
          return (
            <BoolField
              key={k}
              label={label}
              hint={f.description}
              error={errors[k]}
              checked={Boolean(values[k])}
              onChange={(v) => set(k, v)}
            />
          );
        }
        if (f.enum) {
          return (
            <SelectField
              key={k}
              label={label}
              hint={f.description}
              error={errors[k]}
              required={required.has(k)}
              value={String(values[k] ?? '')}
              onChange={(e) => set(k, e.target.value)}
            >
              {!required.has(k) && <option value="">—</option>}
              {f.enum.map((o) => (
                <option key={String(o)} value={String(o)}>
                  {o}
                </option>
              ))}
            </SelectField>
          );
        }
        const numeric = f.type === 'number' || f.type === 'integer';
        return (
          <Field
            key={k}
            label={label}
            hint={f.description}
            error={errors[k]}
            type={numeric ? 'number' : 'text'}
            step={f.type === 'integer' ? 1 : undefined}
            min={f.minimum}
            max={f.maximum}
            maxLength={f.maxLength}
            required={required.has(k)}
            value={String(values[k] ?? '')}
            onChange={(e) => set(k, e.target.value)}
          />
        );
      })}
      <div className="row">
        <Button type="submit" variant="primary" disabled={busy}>
          {b.submit_label ?? t('pluginUi.submit')}
        </Button>
      </div>
    </form>
  );
}

/** A link to a Hearth route, or to an https site after the guardian confirms leaving Hearth. */
function PluginLink({ b }: { b: Extract<Block, { type: 'link' }> }) {
  const [asking, setAsking] = useState(false);
  if (b.href.startsWith('/') && !b.href.startsWith('//')) return <Link to={b.href}>{b.label}</Link>;
  const host = new URL(b.href).host;
  return (
    <>
      <Button size="small" onClick={() => setAsking(true)}>
        {b.label} <span className="small muted">({host})</span>
      </Button>
      {asking && (
        <Dialog open title={t('pluginUi.leaveTitle')} onClose={() => setAsking(false)}>
          <p>{t('pluginUi.leaveBody', { host })}</p>
          <div className="row">
            <Button
              variant="primary"
              onClick={() => {
                setAsking(false);
                window.open(b.href, '_blank', 'noopener,noreferrer');
              }}
            >
              {t('pluginUi.leaveGo', { host })}
            </Button>
            <Button onClick={() => setAsking(false)}>{t('common.cancel')}</Button>
          </div>
        </Dialog>
      )}
    </>
  );
}

function BlockView({ b, onAction }: { b: Block; onAction: ActionHandler }) {
  switch (b.type) {
    case 'text':
      return <p className="plugin-text">{b.text}</p>;
    case 'stat':
      return (
        <div className="plugin-stat">
          <span className="small muted">{b.label}</span>
          <strong>{b.value}</strong>
          {b.note && <span className="small muted">{b.note}</span>}
        </div>
      );
    case 'table':
      return (
        <div className="plugin-table">
          <table>
            {b.caption && <caption>{b.caption}</caption>}
            <thead>
              <tr>
                {b.columns.map((c) => (
                  <th key={c} scope="col">
                    {c}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {b.rows.map((r, i) => (
                <tr key={i}>
                  {b.columns.map((c, j) => (
                    <td key={c}>{r[j] ?? '—'}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    case 'chart':
      return <Chart b={b} />;
    case 'list': {
      const items = b.items.map((x, i) => <li key={i}>{x}</li>);
      return b.ordered ? <ol>{items}</ol> : <ul>{items}</ul>;
    }
    case 'form':
      return <PluginForm b={b} onAction={onAction} />;
    case 'button':
      return (
        <div>
          <Button onClick={() => onAction(b.action, b.params ?? {})}>{b.label}</Button>
        </div>
      );
    case 'link':
      return (
        <div>
          <PluginLink b={b} />
        </div>
      );
    case 'divider':
      return <hr className="plugin-divider" />;
  }
}

/** Render a plugin's UI document, or say plainly why it cannot be shown. */
export function PluginDocument({
  doc,
  onAction,
  headingLevel = 2,
}: {
  doc: unknown;
  onAction: ActionHandler;
  headingLevel?: 2 | 3;
}) {
  const checked = checkDocument(doc);
  if (!checked.ok) {
    return (
      <div className="plugin-doc-error" role="alert">
        {t('pluginUi.rejected', { why: checked.error })}
      </div>
    );
  }
  const Heading = headingLevel === 2 ? 'h2' : 'h3';
  return (
    <section className="plugin-doc stack" aria-label={checked.doc.title}>
      <Heading>{checked.doc.title}</Heading>
      {checked.doc.blocks.map((b, i) => (
        <BlockView key={i} b={b} onAction={onAction} />
      ))}
    </section>
  );
}
