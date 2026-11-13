import { useQueryClient } from '@tanstack/react-query';
import { useState, type FormEvent } from 'react';
import { Navigate, useNavigate, Link } from 'react-router';
import { call, type ApiError } from '../../api/call';
import type { StudentTile } from '../../api/types';
import { householdCode, useSession } from '../../app/session';
import { Avatar, Button, Card, Field } from '../../components';
import { t } from '../../i18n';
import './auth.css';

function GuardianLogin({ onDone }: { onDone: () => void }) {
  const [login, setLogin] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await call('auth.login', { login, password });
      onDone();
    } catch (err) {
      setError((err as ApiError).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Card as="section" className="auth-card" title={t('login.guardianTitle')}>
      <form className="auth-form" onSubmit={submit}>
        <Field
          label={t('login.login')}
          value={login}
          onChange={(e) => setLogin(e.target.value)}
          autoComplete="username"
        />
        <Field
          label={t('login.password')}
          type="password"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          autoComplete="current-password"
        />
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        <Button type="submit" variant="primary" disabled={busy}>
          {t('login.signIn')}
        </Button>
      </form>
    </Card>
  );
}

const KEYS = ['1', '2', '3', '4', '5', '6', '7', '8', '9'];

function StudentSignIn({ tiles, onDone }: { tiles: StudentTile[]; onDone: () => void }) {
  const [picked, setPicked] = useState<StudentTile | null>(null);
  const [pin, setPin] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async (value: string) => {
    if (!picked) return;
    setBusy(true);
    setError(null);
    try {
      const household = householdCode();
      await call('auth.loginStudentPin', { studentId: picked.id, pin: value, ...(household ? { household } : {}) });
      onDone();
    } catch (err) {
      setError((err as ApiError).message);
      setPin('');
    } finally {
      setBusy(false);
    }
  };
  const press = (k: string) => {
    if (busy) return;
    const next = (pin + k).slice(0, 6);
    setPin(next);
  };

  return (
    <Card as="section" className="auth-card" title={t('login.studentTitle')}>
      {tiles.length === 0 ? (
        <p className="muted">{t('login.noStudents')}</p>
      ) : (
        <>
          <div className="student-tiles" role="group" aria-label={t('login.pickName')}>
            {tiles.map((s) => (
              <button
                key={s.id}
                type="button"
                className="student-tile"
                aria-pressed={picked?.id === s.id}
                onClick={() => {
                  setPicked(s);
                  setPin('');
                  setError(null);
                }}
              >
                <Avatar name={s.displayName} color={s.color} size={40} />
                {s.displayName}
              </button>
            ))}
          </div>
          {picked && (
            <div className="auth-form">
              <p>{t('login.enterPin', { name: picked.displayName })}</p>
              <div className="pin-dots" aria-label={t('login.digits', { n: pin.length })} role="img">
                {[0, 1, 2, 3, 4, 5].map((i) => (
                  <span key={i} className={i < pin.length ? 'filled' : ''} />
                ))}
              </div>
              <div className="keypad">
                {KEYS.map((k) => (
                  <button key={k} type="button" onClick={() => press(k)}>
                    {k}
                  </button>
                ))}
                <button type="button" onClick={() => setPin(pin.slice(0, -1))} aria-label={t('login.backspace')}>
                  ←
                </button>
                <button type="button" onClick={() => press('0')}>
                  0
                </button>
                <button
                  type="button"
                  onClick={() => submit(pin)}
                  disabled={busy || pin.length < 4}
                  aria-label={t('login.go')}
                >
                  ✓
                </button>
              </div>
              {error && (
                <p className="error" role="alert">
                  {error}
                </p>
              )}
            </div>
          )}
        </>
      )}
    </Card>
  );
}

export function LoginPage() {
  const session = useSession();
  const navigate = useNavigate();
  const qc = useQueryClient();
  const s = session.data;
  if (s?.setupNeeded) return <Navigate to="/setup" replace />;
  const done = (to: string) => async () => {
    await qc.invalidateQueries();
    navigate(to, { replace: true });
  };
  return (
    <main className="auth-page">
      <h1 className="auth-brand">{s?.householdName ?? 'Hearth'}</h1>
      <div className="auth-panels">
        <GuardianLogin onDone={done('/today')} />
        <StudentSignIn tiles={s?.studentTiles ?? []} onDone={done('/student/today')} />
      </div>
      {s?.hosted && (
        <p className="auth-foot">
          {t('signup.prompt')} <Link to="/signup">{t('signup.link')}</Link>
        </p>
      )}
    </main>
  );
}
