import { useQueryClient } from '@tanstack/react-query';
import { createContext, useContext, useEffect, useState } from 'react';
import { Navigate, NavLink, Outlet, useNavigate } from 'react-router';
import { call } from '../../api/call';
import { useCommand } from '../../api/hooks';
import type { Me } from '../../api/types';
import { useSession } from '../../app/session';
import { Avatar, Button } from '../../components';
import { t } from '../../i18n';
import { A11yProvider } from '../a11y/A11yProvider';
import { ReadingOptions } from '../a11y/ReadingOptions';
import { isKiosk, KioskUnlock } from './Kiosk';
import { HearOffCtx, HelperBar } from './helpers/HelperBar';
import './student.css';

export type StudentLayout = 'desktop' | 'tablet' | 'phone' | 'young';

/** PROJECT §B6: desktop ≥1100px with a fine pointer; tablet 600–1099px or coarse pointer;
 * phone below 600px; younger-student mode always gets the young tablet layout. */
export function pickLayout(width: number, coarse: boolean, simplified: boolean): StudentLayout {
  if (simplified) return 'young';
  if (width < 600) return 'phone';
  if (width >= 1100 && !coarse) return 'desktop';
  return 'tablet';
}

function viewport() {
  const coarse = typeof window.matchMedia === 'function' && window.matchMedia('(pointer: coarse)').matches;
  return { width: window.innerWidth, coarse };
}

export function useLayout(simplified: boolean): StudentLayout {
  const [vp, setVp] = useState(viewport);
  useEffect(() => {
    const on = () => setVp(viewport());
    window.addEventListener('resize', on);
    return () => window.removeEventListener('resize', on);
  }, []);
  return pickLayout(vp.width, vp.coarse, simplified);
}

interface StudentCtx {
  me: Me;
  layout: StudentLayout;
  studentId: string;
}
const Ctx = createContext<StudentCtx | null>(null);

export function useStudent(): StudentCtx {
  const c = useContext(Ctx);
  if (!c) throw new Error('useStudent outside StudentShell');
  return c;
}

export const STUDENT_TABS: { to: string; key: string; phone?: boolean }[] = [
  { to: '/student/today', key: 'portal.today', phone: true },
  { to: '/student/work', key: 'portal.assignments', phone: true },
  { to: '/student/books', key: 'portal.books', phone: true },
  { to: '/student/progress', key: 'portal.progress' },
  { to: '/student/grades', key: 'portal.grades' },
  { to: '/student/portfolio', key: 'portal.portfolio' },
  { to: '/student/me', key: 'portal.aboutMe' },
];

export function SignOut({ label, className }: { label: string; className?: string }) {
  const qc = useQueryClient();
  const navigate = useNavigate();
  // A desktop student window is left with a guardian password, not a sign-out button.
  if (isKiosk()) return null;
  return (
    <Button
      size={className ? 'normal' : 'small'}
      className={className}
      onClick={async () => {
        await call('auth.logout', {}).catch(() => undefined);
        await qc.invalidateQueries();
        navigate('/login?student=1', { replace: true });
      }}
    >
      {label}
    </Button>
  );
}

/** Student portal frame. Never renders guardian navigation. The student's reading preferences
 * (display, Hear it) apply to every page (S355). */
export function StudentShell() {
  return (
    <A11yProvider>
      <PortalFrame />
    </A11yProvider>
  );
}

function PortalFrame() {
  const session = useSession();
  const s = session.data;
  const me = s?.me;
  const simplified = me?.student?.simplifiedMode ?? false;
  const layout = useLayout(simplified);
  // A reading or ELA check turns "Hear it" off while it shows (S352).
  const [hearOff, setHearOff] = useState(false);
  // "My progress" shows only when a guardian turned it on (PROGRESS_ANALYTICS §6).
  const progress = useCommand<{ enabled: boolean }>(
    'progress.studentView',
    {},
    {
      enabled: me?.role === 'student',
      staleTime: 300_000,
    },
  );
  const progressOn = progress.data?.enabled ?? false;
  if (session.isLoading) return <div className="shell-loading">{t('common.loading')}</div>;
  if (!s?.signedIn || !me) return <Navigate to="/login?student=1" replace />;
  if (me.role !== 'student' || !me.student) return <Navigate to="/today" replace />;
  const student = me.student;
  const ctx: StudentCtx = { me, layout, studentId: student.id };
  const today = new Date().toLocaleDateString('en-US', { weekday: 'long', month: 'long', day: 'numeric' });

  if (layout === 'young') {
    return (
      <Ctx.Provider value={ctx}>
        <div className="student-app young" data-layout="young">
          <KioskUnlock />
          <Outlet />
        </div>
      </Ctx.Provider>
    );
  }
  if (layout === 'phone') {
    return (
      <Ctx.Provider value={ctx}>
        <div className="student-app phone" data-layout="phone">
          <KioskUnlock />
          <header className="phone-head">
            <Avatar name={student.displayName} color={student.color} size={40} />
            <div className="who">
              <strong>{t('portal.hi', { name: student.displayName })}</strong>
              <span className="small muted">{today}</span>
            </div>
            <SignOut label={t('portal.switch')} />
          </header>
          <div className="phone-body">
            <Outlet />
          </div>
          <nav aria-label={t('portal.sections')} className="phone-tabs">
            {STUDENT_TABS.filter((x) => x.phone).map((x) => (
              <NavLink key={x.to} to={x.to} className={({ isActive }) => (isActive ? 'active' : '')}>
                {t(x.key + 'Short')}
              </NavLink>
            ))}
          </nav>
        </div>
      </Ctx.Provider>
    );
  }
  return (
    <Ctx.Provider value={ctx}>
      <div className={`student-app ${layout}`} data-layout={layout}>
        <KioskUnlock />
        <header className="portal-bar">
          <div className="brand">
            <span className="wordmark">Hearth</span>
            <span className="small muted">{t('portal.subtitle', { household: me.household.name })}</span>
          </div>
          <nav aria-label={t('portal.nav')} className="portal-tabs">
            {STUDENT_TABS.filter((x) => x.key !== 'portal.grades' || student.canSeeGrades)
              .filter((x) => x.key !== 'portal.progress' || progressOn)
              .map((x) => (
                <NavLink key={x.to} to={x.to} className={({ isActive }) => (isActive ? 'active' : '')}>
                  {t(x.key)}
                </NavLink>
              ))}
          </nav>
          <div className="row">
            <ReadingOptions />
            <Avatar name={student.displayName} color={student.color} size={32} />
            <span style={{ fontWeight: 600 }}>{student.displayName}</span>
            <SignOut label={t('portal.signOut')} />
          </div>
        </header>
        <HelperBar hearOff={hearOff} />
        <main className="portal-main">
          <HearOffCtx.Provider value={setHearOff}>
            <Outlet />
          </HearOffCtx.Provider>
        </main>
      </div>
    </Ctx.Provider>
  );
}
