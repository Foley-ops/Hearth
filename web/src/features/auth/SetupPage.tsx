import { useQueryClient } from '@tanstack/react-query';
import { useMemo, useState, type FormEvent } from 'react';
import { Navigate, useNavigate } from 'react-router';
import { z } from 'zod';
import { call, type ApiError } from '../../api/call';
import { useSession } from '../../app/session';
import { Button, Card, Field, SelectField } from '../../components';
import { t } from '../../i18n';
import { ImportPanel } from '../settings/ExportImport';
import './auth.css';

const schema = z.object({
  guardianName: z.string().trim().min(1, t('setup.errors.name')),
  login: z.string().trim().min(1, t('setup.errors.login')),
  password: z.string().min(8, t('setup.errors.password')),
  householdName: z.string().trim().min(1, t('setup.errors.household')),
  jurisdictionId: z.string().min(1),
  timezone: z.string().min(1),
});

type Form = z.infer<typeof schema>;

export function browserTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'America/Chicago';
  } catch {
    return 'America/Chicago';
  }
}

function timeZones(current: string): string[] {
  const all = typeof Intl.supportedValuesOf === 'function' ? Intl.supportedValuesOf('timeZone') : [current];
  return all.includes(current) ? all : [current, ...all];
}

/** `/setup` (first run of a desktop Hearth) or, with `signup`, `/signup` on a hosted Hearth. */
export function SetupPage({ signup = false }: { signup?: boolean }) {
  const session = useSession();
  const navigate = useNavigate();
  const qc = useQueryClient();
  const tz = useMemo(() => browserTimeZone(), []);
  const [form, setForm] = useState<Form>({
    guardianName: '',
    login: '',
    password: '',
    householdName: '',
    jurisdictionId: 'US-TX',
    timezone: tz,
  });
  const [errors, setErrors] = useState<Partial<Record<keyof Form, string>>>({});
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  if (signup ? session.data?.signedIn : session.data && !session.data.setupNeeded) {
    return <Navigate to="/today" replace />;
  }
  const jurisdictions = session.data?.jurisdictions ?? [];

  const set = (k: keyof Form) => (e: { target: { value: string } }) => setForm((f) => ({ ...f, [k]: e.target.value }));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const parsed = schema.safeParse(form);
    if (!parsed.success) {
      const errs: Partial<Record<keyof Form, string>> = {};
      for (const issue of parsed.error.issues) errs[issue.path[0] as keyof Form] = issue.message;
      setErrors(errs);
      return;
    }
    setErrors({});
    setBusy(true);
    setFailure(null);
    try {
      await call(signup ? 'auth.signup' : 'auth.setupGuardian', parsed.data);
      await qc.invalidateQueries();
      navigate('/today', { replace: true });
    } catch (err) {
      setFailure((err as ApiError).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="auth-page">
      <div className="auth-brand">Hearth</div>
      <Card as="div" className="auth-card">
        <h1>{signup ? t('signup.title') : t('setup.title')}</h1>
        <p className="muted">{signup ? t('signup.intro') : t('setup.intro')}</p>
        <form onSubmit={submit} className="auth-form" noValidate>
          <Field
            label={t('setup.guardianName')}
            value={form.guardianName}
            onChange={set('guardianName')}
            error={errors.guardianName}
            autoComplete="name"
          />
          <Field
            label={t('setup.login')}
            value={form.login}
            onChange={set('login')}
            error={errors.login}
            autoComplete="username"
          />
          <Field
            label={t('setup.password')}
            type="password"
            value={form.password}
            onChange={set('password')}
            error={errors.password}
            hint={t('setup.passwordHint')}
            autoComplete="new-password"
          />
          <Field
            label={t('setup.householdName')}
            value={form.householdName}
            onChange={set('householdName')}
            error={errors.householdName}
            placeholder={t('setup.householdPlaceholder')}
          />
          <SelectField
            label={t('setup.jurisdiction')}
            value={form.jurisdictionId}
            onChange={set('jurisdictionId')}
            hint={t('setup.jurisdictionHint')}
          >
            {jurisdictions.map((j) => (
              <option key={j.id} value={j.id}>
                {j.name}
              </option>
            ))}
          </SelectField>
          <SelectField label={t('setup.timezone')} value={form.timezone} onChange={set('timezone')}>
            {timeZones(tz).map((z) => (
              <option key={z} value={z}>
                {z}
              </option>
            ))}
          </SelectField>
          {failure && (
            <p className="error" role="alert">
              {failure}
            </p>
          )}
          <Button type="submit" variant="primary" disabled={busy}>
            {busy ? t('setup.working') : t('setup.submit')}
          </Button>
        </form>
        <details className="restore">
          <summary>{t('export.restoreInstead')}</summary>
          <ImportPanel onRestored={() => navigate('/login', { replace: true })} />
        </details>
      </Card>
    </main>
  );
}
