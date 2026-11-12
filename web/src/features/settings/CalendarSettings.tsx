import { useEffect, useState, type FormEvent } from 'react';
import { call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Card, Field, SelectField, useToast } from '../../components';
import { t } from '../../i18n';

interface ProviderState {
  provider: 'google' | 'microsoft' | 'caldav';
  configured: boolean;
  connected: boolean;
}

interface Link {
  id: string;
  provider: string;
  calendarId: string;
  calendarName: string | null;
  studentId: string | null;
  push: boolean;
  lastSyncedAt: string | null;
}

interface RemoteCalendar {
  id: string;
  name: string;
}

function FeedRow({ label, scope }: { label: string; scope: { scope: string; studentId?: string } }) {
  const feed = useCommand<{ path: string }>('calendar.icsUrl', scope);
  const rotate = useMutationCommand('calendar.rotateIcsToken', ['calendar.icsUrl']);
  const url = feed.data ? `${window.location.origin}${feed.data.path}` : '';
  return (
    <div className="feed-row">
      <span className="strong">{label}</span>
      <code className="feed-url">{url}</code>
      <Button size="small" onClick={() => void navigator.clipboard?.writeText(url)}>
        {t('calendars.copy')} <span className="visually-hidden">{label}</span>
      </Button>
      <Button size="small" onClick={() => rotate.mutate(scope)}>
        {t('calendars.rotate')} <span className="visually-hidden">{label}</span>
      </Button>
    </div>
  );
}

function AddLink({ provider, students }: { provider: string; students: Student[] }) {
  const cals = useCommand<RemoteCalendar[]>('calendar.remoteCalendars', { provider });
  const add = useMutationCommand('calendar.addLink', ['calendar.']);
  const [calendarId, setCalendarId] = useState('');
  const [who, setWho] = useState('');
  const [push, setPush] = useState(false);
  const chosen = calendarId || cals.data?.[0]?.id || '';
  if (cals.error) return <p className="error small">{cals.error.message}</p>;
  return (
    <form
      className="row wrap add-link"
      aria-label={t('calendars.addCalendar')}
      onSubmit={(e) => {
        e.preventDefault();
        add.mutate({
          provider,
          calendarId: chosen,
          calendarName: cals.data?.find((c) => c.id === chosen)?.name ?? null,
          ...(who ? { studentId: who } : {}),
          push,
        });
      }}
    >
      <SelectField label={t('calendars.calendar')} value={chosen} onChange={(e) => setCalendarId(e.target.value)}>
        {(cals.data ?? []).map((c) => (
          <option key={c.id} value={c.id}>
            {c.name}
          </option>
        ))}
      </SelectField>
      <SelectField label={t('calendars.belongsTo')} value={who} onChange={(e) => setWho(e.target.value)}>
        <option value="">{t('calendars.household')}</option>
        {students.map((s) => (
          <option key={s.id} value={s.id}>
            {s.displayName}
          </option>
        ))}
      </SelectField>
      <label className="row">
        <input type="checkbox" checked={push} onChange={(e) => setPush(e.target.checked)} />
        {t('calendars.push')}
      </label>
      <Button type="submit" disabled={!chosen}>
        {t('calendars.add')}
      </Button>
    </form>
  );
}

function CalDavForm() {
  const toast = useToast();
  const [url, setUrl] = useState('');
  const [user, setUser] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    try {
      await call('calendar.connect', { provider: 'caldav', url, user, password });
      window.dispatchEvent(new Event('hearth:calendars-changed'));
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBusy(false);
    }
  };
  return (
    <form className="form-grid" onSubmit={(e) => void submit(e)} aria-label={t('calendars.caldavForm')}>
      <Field
        label={t('calendars.caldavUrl')}
        value={url}
        onChange={(e) => setUrl(e.target.value)}
        placeholder="https://"
      />
      <Field label={t('calendars.caldavUser')} value={user} onChange={(e) => setUser(e.target.value)} />
      <Field
        label={t('calendars.caldavPassword')}
        type="password"
        autoComplete="off"
        value={password}
        onChange={(e) => setPassword(e.target.value)}
        hint={t('calendars.appPasswordHint')}
      />
      <div className="row">
        <Button type="submit" variant="primary" disabled={busy || !url || !user || !password}>
          {t('calendars.connect')}
        </Button>
      </div>
    </form>
  );
}

/** Settings → Calendars: read-only ICS feeds, and two-way sync with Google, Microsoft and CalDAV. */
export function CalendarSettings() {
  const toast = useToast();
  const providers = useCommand<ProviderState[]>('calendar.providers', {});
  const links = useCommand<Link[]>('calendar.links', {});
  const students = useCommand<Student[]>('student.list', {});
  const remove = useMutationCommand('calendar.removeLink', ['calendar.']);
  const disconnect = useMutationCommand('calendar.disconnect', ['calendar.']);
  const sync = useMutationCommand('calendar.sync', ['calendar.', 'schedule.']);
  const [waiting, setWaiting] = useState<string | null>(null);
  useEffect(() => {
    const refresh = () => void providers.refetch();
    window.addEventListener('hearth:calendars-changed', refresh);
    return () => window.removeEventListener('hearth:calendars-changed', refresh);
  }, [providers]);
  // While a browser sign-in is open, check every few seconds for the account.
  useEffect(() => {
    if (!waiting) return;
    const id = setInterval(() => void providers.refetch(), 3000);
    return () => clearInterval(id);
  }, [waiting, providers]);
  useEffect(() => {
    if (waiting && providers.data?.find((p) => p.provider === waiting)?.connected) setWaiting(null);
  }, [waiting, providers.data]);
  const kids = students.data ?? [];
  const name = (id: string | null) =>
    id ? (kids.find((s) => s.id === id)?.displayName ?? '') : t('calendars.household');
  const start = async (provider: string) => {
    try {
      const r = await call<{ authUrl: string }>('calendar.connect', { provider });
      window.open(r.authUrl, '_blank', 'noopener');
      setWaiting(provider);
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  return (
    <>
      <Card title={t('calendars.feeds')}>
        <p className="small muted">{t('calendars.feedsBody')}</p>
        <FeedRow label={t('calendars.household')} scope={{ scope: 'household' }} />
        {kids.map((s) => (
          <FeedRow key={s.id} label={s.displayName} scope={{ scope: 'student', studentId: s.id }} />
        ))}
      </Card>
      {(providers.data ?? []).map((p) => {
        const mine = (links.data ?? []).filter((l) => l.provider === p.provider);
        return (
          <Card
            key={p.provider}
            title={t(`calendars.name_${p.provider}`)}
            actions={
              p.connected ? (
                <Button size="small" onClick={() => disconnect.mutate({ provider: p.provider })}>
                  {t('calendars.disconnect')}
                </Button>
              ) : null
            }
          >
            {!p.configured ? (
              <p className="muted">{t('calendars.notConfigured')}</p>
            ) : !p.connected ? (
              p.provider === 'caldav' ? (
                <CalDavForm />
              ) : waiting === p.provider ? (
                <p role="status">{t('calendars.finishInBrowser')}</p>
              ) : (
                <Button variant="primary" onClick={() => void start(p.provider)}>
                  {t('calendars.connect')}
                </Button>
              )
            ) : (
              <>
                <ul className="plain-list">
                  {mine.map((l) => (
                    <li key={l.id} className="link-row">
                      <span>
                        <strong>{l.calendarName ?? l.calendarId}</strong> → {name(l.studentId)}
                        {l.push ? ` · ${t('calendars.twoWay')}` : ` · ${t('calendars.readOnly')}`}
                      </span>
                      <Button size="small" onClick={() => remove.mutate({ id: l.id })}>
                        {t('calendars.stop')} <span className="visually-hidden">{l.calendarName ?? l.calendarId}</span>
                      </Button>
                    </li>
                  ))}
                </ul>
                <AddLink provider={p.provider} students={kids} />
              </>
            )}
          </Card>
        );
      })}
      {(links.data ?? []).length > 0 && (
        <div className="row">
          <Button variant="primary" disabled={sync.isPending} onClick={() => sync.mutate({})}>
            {sync.isPending ? t('calendars.syncing') : t('calendars.syncNow')}
          </Button>
        </div>
      )}
    </>
  );
}
