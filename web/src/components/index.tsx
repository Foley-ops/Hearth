// Shared UI kit. Styled only with design tokens (styles/ui.css); 44px minimum targets.
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type InputHTMLAttributes,
  type ReactNode,
  type SelectHTMLAttributes,
  type TextareaHTMLAttributes,
} from 'react';
import { createPortal } from 'react-dom';

export type Tone = 'success' | 'danger' | 'warn' | 'neutral' | 'optional' | 'inverse' | 'primary' | 'outline';

function cx(...parts: (string | false | null | undefined)[]): string {
  return parts.filter(Boolean).join(' ');
}

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: 'primary' | 'secondary' | 'danger' | 'link';
  size?: 'normal' | 'small';
};

export function Button({ variant = 'secondary', size = 'normal', className, type, ...rest }: ButtonProps) {
  return (
    <button
      type={type ?? 'button'}
      className={cx(
        'btn',
        variant === 'primary' && 'btn-primary',
        variant === 'danger' && 'btn-danger',
        variant === 'link' && 'btn-link',
        size === 'small' && 'btn-small',
        className,
      )}
      {...rest}
    />
  );
}

export function Pill({
  tone = 'neutral',
  children,
  style,
}: {
  tone?: Tone;
  children: ReactNode;
  style?: React.CSSProperties;
}) {
  return (
    <span className={cx('pill', `tone-${tone}`)} style={style}>
      {children}
    </span>
  );
}

export function Chip({
  tone = 'neutral',
  children,
  style,
}: {
  tone?: Tone;
  children: ReactNode;
  style?: React.CSSProperties;
}) {
  return (
    <span className={cx('chip', `tone-${tone}`)} style={style}>
      {children}
    </span>
  );
}

export function Card({
  title,
  titleId,
  actions,
  children,
  className,
  style,
  as = 'section',
}: {
  title?: ReactNode;
  titleId?: string;
  actions?: ReactNode;
  children?: ReactNode;
  className?: string;
  style?: React.CSSProperties;
  as?: 'section' | 'div' | 'article' | 'aside';
}) {
  const autoId = useId();
  const id = titleId ?? autoId;
  const Tag = as;
  return (
    <Tag className={cx('card', className)} style={style} aria-labelledby={title ? id : undefined}>
      {(title || actions) && (
        <div className="card-head">
          {title && <h2 id={id}>{title}</h2>}
          {actions}
        </div>
      )}
      {children}
    </Tag>
  );
}

export function SegmentedControl<T extends string>({
  label,
  options,
  value,
  onChange,
}: {
  label: string;
  options: { value: T; label: string }[];
  value: T;
  onChange: (v: T) => void;
}) {
  return (
    <div className="segmented" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={o.value} type="button" aria-pressed={o.value === value} onClick={() => onChange(o.value)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Tabs<T extends string>({
  label,
  tabs,
  value,
  onChange,
  idPrefix = 'tab',
  className,
}: {
  label: string;
  tabs: { value: T; label: string }[];
  value: T;
  onChange: (v: T) => void;
  idPrefix?: string;
  /** Extra classes, e.g. `tabs-underline` for a page's section tabs. */
  className?: string;
}) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const onKey = (e: React.KeyboardEvent, i: number) => {
    const delta = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
    if (!delta) return;
    e.preventDefault();
    const next = (i + delta + tabs.length) % tabs.length;
    onChange(tabs[next].value);
    refs.current[next]?.focus();
  };
  return (
    <div className={cx('tabs', className)} role="tablist" aria-label={label}>
      {tabs.map((t, i) => (
        <button
          key={t.value}
          ref={(el) => {
            refs.current[i] = el;
          }}
          id={`${idPrefix}-${t.value}`}
          type="button"
          role="tab"
          aria-selected={t.value === value}
          aria-controls={`${idPrefix}-panel-${t.value}`}
          tabIndex={t.value === value ? 0 : -1}
          onClick={() => onChange(t.value)}
          onKeyDown={(e) => onKey(e, i)}
        >
          {t.label}
        </button>
      ))}
    </div>
  );
}

export function TabPanel({
  idPrefix = 'tab',
  value,
  children,
}: {
  idPrefix?: string;
  value: string;
  children: ReactNode;
}) {
  return (
    <div role="tabpanel" id={`${idPrefix}-panel-${value}`} aria-labelledby={`${idPrefix}-${value}`}>
      {children}
    </div>
  );
}

type FieldBase = { label: ReactNode; error?: string | null; hint?: ReactNode };

function useFieldIds(id?: string) {
  const auto = useId();
  const fid = id ?? auto;
  return { fid, hintId: `${fid}-hint`, errId: `${fid}-err` };
}

function describedBy(hint: unknown, error: unknown, hintId: string, errId: string) {
  return cx(hint ? hintId : null, error ? errId : null) || undefined;
}

export function Field({ label, error, hint, id, ...input }: FieldBase & InputHTMLAttributes<HTMLInputElement>) {
  const { fid, hintId, errId } = useFieldIds(id);
  return (
    <div className="field">
      <label htmlFor={fid}>{label}</label>
      <input
        id={fid}
        aria-invalid={error ? true : undefined}
        aria-describedby={describedBy(hint, error, hintId, errId)}
        {...input}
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

export function SelectField({
  label,
  error,
  hint,
  id,
  children,
  ...select
}: FieldBase & SelectHTMLAttributes<HTMLSelectElement>) {
  const { fid, hintId, errId } = useFieldIds(id);
  return (
    <div className="field">
      <label htmlFor={fid}>{label}</label>
      <select
        id={fid}
        aria-invalid={error ? true : undefined}
        aria-describedby={describedBy(hint, error, hintId, errId)}
        {...select}
      >
        {children}
      </select>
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

export function TextAreaField({
  label,
  error,
  hint,
  id,
  ...ta
}: FieldBase & TextareaHTMLAttributes<HTMLTextAreaElement>) {
  const { fid, hintId, errId } = useFieldIds(id);
  return (
    <div className="field">
      <label htmlFor={fid}>{label}</label>
      <textarea
        id={fid}
        aria-invalid={error ? true : undefined}
        aria-describedby={describedBy(hint, error, hintId, errId)}
        {...ta}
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

export function Checkbox({
  label,
  ...input
}: { label: ReactNode } & Omit<InputHTMLAttributes<HTMLInputElement>, 'type'>) {
  return (
    <label className="check">
      <input type="checkbox" {...input} />
      <span>{label}</span>
    </label>
  );
}

export function ProgressBar({
  value,
  max = 100,
  label,
  color,
}: {
  value: number;
  max?: number;
  label: string;
  color?: string;
}) {
  const pct = max > 0 ? Math.max(0, Math.min(100, (value / max) * 100)) : 0;
  return (
    <div
      className="progress"
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={max}
      aria-valuenow={value}
    >
      <div style={{ width: `${pct}%`, background: color }} />
    </div>
  );
}

export function EmptyState({ children }: { children: ReactNode }) {
  return <div className="empty">{children}</div>;
}

export function Dialog({
  open,
  title,
  onClose,
  children,
  actions,
}: {
  open: boolean;
  title: string;
  onClose: () => void;
  children?: ReactNode;
  actions?: ReactNode;
}) {
  const titleId = useId();
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const previous = document.activeElement as HTMLElement | null;
    const first = ref.current?.querySelector<HTMLElement>(
      'input, select, textarea, button, [href], [tabindex]:not([tabindex="-1"])',
    );
    first?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
      previous?.focus?.();
    };
  }, [open, onClose]);
  if (!open) return null;
  return createPortal(
    <div className="dialog-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div ref={ref} className="dialog" role="dialog" aria-modal="true" aria-labelledby={titleId}>
        <h2 id={titleId}>{title}</h2>
        {children}
        {actions && <div className="dialog-actions">{actions}</div>}
      </div>
    </div>,
    document.body,
  );
}

type ToastItem = { id: number; message: string; tone: 'info' | 'error'; action?: ToastAction };
type ToastAction = { label: string; onClick: () => void };
type ToastApi = {
  show: (message: string, opts?: { tone?: 'info' | 'error'; action?: ToastAction }) => void;
};

const ToastContext = createContext<ToastApi>({ show: () => {} });

export function ToastProvider({ children }: { children: ReactNode }) {
  const [items, setItems] = useState<ToastItem[]>([]);
  const next = useRef(1);
  const dismiss = useCallback((id: number) => setItems((xs) => xs.filter((x) => x.id !== id)), []);
  const show = useCallback<ToastApi['show']>(
    (message, opts = {}) => {
      const id = next.current++;
      setItems((xs) => [...xs.slice(-3), { id, message, tone: opts.tone ?? 'info', action: opts.action }]);
      setTimeout(() => dismiss(id), 6000);
    },
    [dismiss],
  );
  const api = useMemo(() => ({ show }), [show]);
  return (
    <ToastContext.Provider value={api}>
      {children}
      <div className="toasts" role="status" aria-live="polite">
        {items.map((t) => (
          <div key={t.id} className={cx('toast', t.tone === 'error' && 'tone-danger')}>
            <span>{t.message}</span>
            {t.action && (
              <button
                type="button"
                onClick={() => {
                  t.action?.onClick();
                  dismiss(t.id);
                }}
              >
                {t.action.label}
              </button>
            )}
            <button type="button" aria-label="Dismiss" onClick={() => dismiss(t.id)}>
              ×
            </button>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast(): ToastApi {
  return useContext(ToastContext);
}

/** Student palette (tokens): solid, onSolid, tint, ink, border. */
export function studentColors(color: string) {
  const name = ['blue', 'amber', 'plum', 'teal'].includes(color) ? color : 'blue';
  return {
    solid: `var(--student-${name}-solid)`,
    onSolid: `var(--student-${name}-on-solid)`,
    tint: `var(--student-${name}-tint)`,
    ink: `var(--student-${name}-ink)`,
    border: `var(--student-${name}-border)`,
  };
}

export function Avatar({ name, color, size = 32 }: { name: string; color: string; size?: number }) {
  const c = studentColors(color);
  return (
    <span
      aria-hidden="true"
      className="avatar"
      style={{
        background: c.solid,
        color: c.onSolid,
        width: size,
        height: size,
        fontSize: Math.round(size * 0.4),
      }}
    >
      {name.slice(0, 1).toUpperCase()}
    </span>
  );
}
