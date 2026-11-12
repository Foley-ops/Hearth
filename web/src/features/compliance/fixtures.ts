// What `program.windows` returns for fixtures/feeds/us-tx.{projected,announced,open,closed}.json
// (the server computes these; values match crates/hearth-core/src/programs/window.rs tests).
import type { ComplianceStatus, Coverage, ProgramWindow, Windows } from './types';

const months = ['Nov', 'Dec', 'Jan', 'Feb', 'Mar', 'Apr', 'May'].map((label, i) => ({
  label,
  left: [0, 14.15, 28.77, 43.4, 56.6, 71.23, 85.38][i],
}));

const base: Omit<ProgramWindow, 'status' | 'pill' | 'headline' | 'sub' | 'official' | 'link' | 'countdown'> = {
  id: 'us-tx/tefa/2027-28',
  program: 'Texas Education Freedom Accounts',
  cycle: '2027-28 application',
  opensAt: null,
  closesAt: null,
  timeline: { start: '2026-11-01', end: '2027-06-01', months, band: null, today: 5.19 },
  reminders: [],
  sources: [
    {
      url: 'https://educationfreedom.texas.gov',
      name: 'Texas Comptroller · TEFA program site',
      kind: 'Official · primary',
      role: 'primary',
      checkedAt: '2026-11-12T14:00:00Z',
      result: 'No 2027–28 dates posted',
    },
    {
      url: 'https://comptroller.texas.gov/about/media-center/news/',
      name: 'Comptroller news releases',
      kind: 'Official · secondary',
      role: 'secondary',
      checkedAt: '2026-11-12T14:00:00Z',
      result: 'No announcement',
    },
    {
      url: 'https://capitol.texas.gov',
      name: 'Texas Legislature, 2027 session (Jan 12 – May 31)',
      kind: 'Watch · rules may change',
      role: 'watch',
      checkedAt: '2026-11-12T14:00:00Z',
      result: 'Watching',
    },
  ],
  history: [
    {
      date: '2026-03',
      change:
        '2026–27 close extended from Mar 17 to Mar 31. Two official pages disagreed for a while, so changes are reviewed before they ship.',
    },
    { date: '2026-02-04', change: '2026–27 window opened at 9:00 a.m. CT.' },
  ],
  feedVersion: '2026.11.12.1',
  lastCheckedAt: '2026-11-12T14:00:00Z',
  following: false,
};

const official = { opensAt: '2027-02-03T09:00:00-06:00', closesAt: '2027-03-30T23:59:00-05:00' };
const officialBand = { left: 43.87, width: 26.42, official: true };

export const windowStates: Record<ProgramWindow['status'], ProgramWindow> = {
  projected: {
    ...base,
    status: 'projected',
    pill: 'Not announced',
    headline: 'Official 2027–28 dates have not been announced.',
    sub: 'Projected: opens early February 2027, based on how the 2026 cycle ran. Hearth will replace this estimate with official dates the day the Comptroller posts them.',
    countdown: null,
    official: false,
    timeline: { ...base.timeline, band: { left: 43.4, width: 27.83, official: false } },
    link: ['Join the state’s update list', 'https://educationfreedom.texas.gov'],
  },
  announced: {
    ...base,
    ...official,
    status: 'announced',
    pill: 'Announced',
    headline: 'Opens Wed, Feb 3, 2027, 9:00 a.m. CT · closes Tue, Mar 30, 11:59 p.m. CT',
    sub: 'Reminders go out 1 day before opening and 7 days before closing.',
    countdown: 'opens in 83 days',
    official: true,
    timeline: { ...base.timeline, band: officialBand },
    link: ['Official announcement', 'https://comptroller.texas.gov/about/media-center/news/'],
  },
  open: {
    ...base,
    ...official,
    status: 'open',
    pill: 'Open now',
    headline: 'Applications are open · closes in 38 days (Mar 30, 11:59 p.m. CT)',
    sub: 'Hearth can pre-fill your students’ names and grades; you submit on the state’s site.',
    countdown: 'closes in 38 days',
    official: true,
    timeline: { ...base.timeline, band: officialBand, today: 52.36 },
    link: ['Apply on the official site', 'https://educationfreedom.texas.gov'],
  },
  closed: {
    ...base,
    ...official,
    status: 'closed',
    pill: 'Closed',
    headline: 'The 2027–28 window closed Mar 30. Award notices are tracked next.',
    sub: 'The next cycle shows as a projection until it is announced.',
    countdown: null,
    official: true,
    timeline: { ...base.timeline, band: officialBand, today: 77.83 },
    link: ['Check award status', 'https://educationfreedom.texas.gov'],
  },
};

export function windows(state: ProgramWindow['status'], overrides: Partial<Windows['feed']> = {}): Windows {
  return {
    jurisdiction: 'US-TX',
    windows: [windowStates[state]],
    feed: {
      enabled: true,
      disabledReason: null,
      version: windowStates[state].feedVersion,
      lastCheckedAt: new Date(Date.now() - 2 * 3600_000).toISOString(),
      lastSuccessAt: null,
      lastError: null,
      signatureVerified: true,
      ...overrides,
    },
  };
}

const TX = [
  'https://tea.texas.gov/about-tea/news-and-multimedia/correspondence/taa-letters/home-schools',
  'https://thsc.org',
];

export const status: ComplianceStatus = {
  jurisdiction: {
    id: 'US-TX',
    name: 'Texas',
    packVersion: '2026.11.0',
    lastVerified: '2026-11-12',
    verified: true,
    summary: 'Texas treats a homeschool as a private school: no registration, no testing, no reporting.',
    sources: TX,
  },
  compliant: true,
  requirements: [
    {
      key: 'tx-bona-fide-curriculum',
      title: 'Curriculum in visual form (books, workbooks, video, online)',
      body: 'Curriculum in visual form (books, workbooks, video, online)',
      level: 'required',
      kind: 'continuous',
      sources: TX,
      lastVerified: '2026-11-12',
      state: 'ongoing',
      tasks: [],
      subjects: ['reading', 'spelling', 'grammar', 'mathematics', 'good_citizenship'],
      template: null,
      windowFeed: null,
    },
    {
      key: 'tx-withdrawal-letter',
      title: 'Send written withdrawal letter to the school stating the homeschool start date',
      body: 'Send written withdrawal letter to the school stating the homeschool start date',
      level: 'required',
      kind: 'one_time',
      sources: TX,
      lastVerified: '2026-11-12',
      state: 'done',
      tasks: [
        {
          id: 't1',
          requirementId: 'r',
          studentId: 'eli',
          dueOn: null,
          status: 'done',
          evidenceJson: '[]',
          completedAt: null,
        },
        {
          id: 't2',
          requirementId: 'r',
          studentId: 'june',
          dueOn: null,
          status: 'done',
          evidenceJson: '[]',
          completedAt: null,
        },
      ],
      subjects: [],
      template: 'templates/tx-withdrawal-letter.md',
      windowFeed: null,
    },
    {
      key: 'tx-tefa-application',
      title: 'Texas Education Freedom Account application window (homeschool award)',
      body: 'Texas Education Freedom Account application window (homeschool award)',
      level: 'optional',
      kind: 'annual',
      sources: TX,
      lastVerified: '2026-11-12',
      state: 'window',
      tasks: [],
      subjects: [],
      template: null,
      windowFeed: 'us-tx/tefa',
    },
    {
      key: 'rec-attendance-log',
      title: 'Keep attendance and a portfolio of work samples',
      body: 'Keep attendance and a portfolio of work samples',
      level: 'recommended',
      kind: 'continuous',
      sources: TX,
      lastVerified: '2026-11-12',
      state: 'ongoing',
      tasks: [],
      subjects: [],
      template: null,
      windowFeed: null,
    },
  ],
};

const cover = (eli: string[], june: string[]) => [
  { studentId: 'eli', coveredBy: eli },
  { studentId: 'june', coveredBy: june },
];
export const coverage: Coverage = {
  subjects: [
    { subject: 'reading', label: 'Reading', students: cover(['Language Arts 5'], ['Reading 1']) },
    { subject: 'spelling', label: 'Spelling', students: cover(['Language Arts 5'], ['Reading 1']) },
    { subject: 'grammar', label: 'Grammar', students: cover(['Language Arts 5'], []) },
    { subject: 'mathematics', label: 'Mathematics', students: cover(['Math 5'], ['Math 1']) },
    {
      subject: 'good_citizenship',
      label: 'Good citizenship',
      students: cover(['Civics block'], ['Read-aloud & history']),
    },
  ],
  gaps: [{ subject: 'grammar', studentId: 'june' }],
};

export const letter = {
  requirementKey: 'tx-withdrawal-letter',
  title: 'Withdrawal letter',
  markdown:
    'August 14, 2026\n\n[PRINCIPAL NAME], Principal\n[SCHOOL NAME]\n[SCHOOL ADDRESS]\n\nDear [PRINCIPAL NAME],\n\nPlease accept this letter as notice that we are withdrawing Eli [LAST NAME] (grade 5) and June [LAST NAME] (grade 1) from [SCHOOL NAME], effective August 14, 2026.',
  note: 'Filled from household data. Template comes from the Texas pack and is not legal advice.',
};
