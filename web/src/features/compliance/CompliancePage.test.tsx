import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, renderAt, signedInGuardian } from '../../test/render';
import { CompliancePage } from './CompliancePage';
import { coverage, letter, status, windows } from './fixtures';
import type { ProgramWindow } from './types';

function setup(state: ProgramWindow['status'], feed = {}) {
  return signedInGuardian({
    'compliance.status': status,
    'compliance.coverage': coverage,
    'program.windows': windows(state, feed),
    'program.syncNow': windows(state, feed),
    'program.follow': { following: true },
    'student.list': fixtures.students,
    'compliance.generateDocument': letter,
    'attachment.list': [],
  });
}

const CASES: [ProgramWindow['status'], string, RegExp, string, boolean][] = [
  ['projected', 'Not announced', /have not been announced/, 'Join the state’s update list', false],
  ['announced', 'Announced', /Opens Wed, Feb 3, 2027, 9:00 a\.m\. CT/, 'Official announcement', true],
  ['open', 'Open now', /closes in 38 days/, 'Apply on the official site', true],
  ['closed', 'Closed', /window closed Mar 30/, 'Check award status', true],
];

test.each(CASES)('window state %s', async (state, pill, headline, link, official) => {
  setup(state);
  const { container } = renderAt(<CompliancePage />);
  const card = await screen.findByRole('region', { name: /Texas Education Freedom Accounts · 2027–28 application/ });
  expect(within(card).getByText(pill)).toBeInTheDocument();
  expect(within(card).getByText(headline)).toBeInTheDocument();
  expect(within(card).getByRole('link', { name: link })).toBeInTheDocument();
  const band = within(card).getByTestId('window-band');
  expect(band).toHaveClass(official ? 'official' : 'projected');
  expect(within(card).getByText('Texas Comptroller · TEFA program site')).toBeInTheDocument();
  expect(within(card).getByText('Program feed us-tx/tefa · signature verified')).toBeInTheDocument();
  expect(within(card).getAllByText(/checked 2 hours ago/).length).toBe(3);
  expect(await axeViolations(container)).toEqual([]);
});

test('header, banner, requirements, coverage gap, letter, actions', async () => {
  const calls = setup('projected');
  renderAt(<CompliancePage />);
  expect(await screen.findByRole('heading', { name: 'Compliance · Texas', level: 1 })).toBeInTheDocument();
  expect(screen.getByText('Jurisdiction pack US-TX · v2026.11 · rules last verified Nov 12, 2026')).toBeInTheDocument();
  expect(
    screen.getByText(
      'You’re compliant. Texas treats a homeschool as a private school: no registration, no testing, no reporting.',
    ),
  ).toBeInTheDocument();
  // Coverage: June has nothing for Grammar.
  const table = await screen.findByRole('table');
  const grammar = within(table).getByRole('row', { name: /Grammar/ });
  expect(within(grammar).getByText('Not mapped yet')).toHaveClass('gap');
  expect(screen.getByText('1 gap')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Map a course to Grammar' })).toHaveAttribute('href', '/settings/courses');
  expect(screen.getAllByText('done').length).toBe(2);
  expect(await screen.findByRole('heading', { name: 'Withdrawal letter · generated' })).toBeInTheDocument();
  expect(screen.getByText(/withdrawing Eli \[LAST NAME\] \(grade 5\)/)).toBeInTheDocument();

  fireEvent.click(screen.getByRole('button', { name: 'Check sources now' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'program.syncNow')).toBe(true));
  fireEvent.click(screen.getByRole('button', { name: 'Add projected window to calendar' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'program.follow')?.payload).toEqual({ windowId: 'us-tx/tefa/2027-28' }),
  );

  // Filters: Recommended hides required cards and the window card.
  fireEvent.click(screen.getByRole('button', { name: 'Recommended' }));
  expect(screen.getByRole('button', { name: 'Recommended' })).toHaveAttribute('aria-pressed', 'true');
  expect(screen.queryByRole('region', { name: /Freedom Accounts/ })).not.toBeInTheDocument();
  expect(screen.getByRole('heading', { name: 'Keep attendance and a portfolio of work samples' })).toBeInTheDocument();
  expect(screen.queryByRole('table')).not.toBeInTheDocument();
});

test('a failed check keeps the last state and says so', async () => {
  setup('announced', { lastError: 'The feed signature does not match' });
  renderAt(<CompliancePage />);
  expect(await screen.findByText(/Last check failed: The feed signature does not match/)).toBeInTheDocument();
  expect(screen.getByText('Announced')).toBeInTheDocument();
});

const letterOn = {
  'ai.features': { features: [{ key: 'compliance_letter', label: 'Compliance letter' }], inbox: true },
  'ai.run': { runId: 'run1' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['d1'], summary: 'Withdrawal letter', status: 'pending' },
    error: null,
  },
};

test('write it in my words (AI): only on the requirement with a pack letter, and only when on', async () => {
  for (const [why, features, shown] of [
    ['off', { features: [], inbox: true }, false],
    ['on', letterOn['ai.features'], true],
  ] as const) {
    const calls = signedInGuardian({
      'compliance.status': status,
      'compliance.coverage': coverage,
      'program.windows': windows('projected'),
      'student.list': fixtures.students,
      'compliance.generateDocument': letter,
      'attachment.list': [],
      'ai.features': features,
    });
    const view = renderAt(<CompliancePage />);
    expect(await screen.findByRole('heading', { name: 'Compliance · Texas', level: 1 })).toBeInTheDocument();
    await waitFor(() => expect(calls.some((c) => c.command === 'ai.features')).toBe(true));
    if (shown) await screen.findByRole('button', { name: 'Write it in my words (AI)' });
    const buttons = screen.queryAllByRole('button', { name: 'Write it in my words (AI)' });
    expect(buttons.length, why).toBe(shown ? 1 : 0);
    expect(screen.queryAllByLabelText('Tone').length, why).toBe(shown ? 1 : 0);
    if (shown) {
      const card = screen.getByRole('region', { name: /Send written withdrawal letter/ });
      expect(within(card).getByRole('button', { name: 'Write it in my words (AI)' })).toBeInTheDocument();
    }
    view.unmount();
  }
});

test('write it in my words (AI): asks for that requirement in the tone picked; nothing is completed', async () => {
  const calls = signedInGuardian({
    'compliance.status': status,
    'compliance.coverage': coverage,
    'program.windows': windows('projected'),
    'student.list': fixtures.students,
    'compliance.generateDocument': letter,
    'attachment.list': [],
    ...letterOn,
  });
  const { container } = renderAt(<CompliancePage />);
  const go = await screen.findByRole('button', { name: 'Write it in my words (AI)' });
  fireEvent.change(screen.getByLabelText('Tone'), { target: { value: 'warm' } });
  fireEvent.click(go);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'compliance_letter', input: { requirementKey: 'tx-withdrawal-letter', tone: 'warm' } },
    }),
  );
  expect(await screen.findByText(/Draft ready: Withdrawal letter/)).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'compliance.completeTask')).toBe(false);
  expect(await axeViolations(container)).toEqual([]);
});

const qaAnswer = {
  id: 'qa1',
  source: 'ai',
  featureKey: 'compliance_qa',
  targetType: 'documents',
  status: 'pending',
  payload: {
    op: 'create',
    data: {
      kind: 'compliance_qa',
      title: 'Compliance: Do we have to do state testing?',
      body: 'No. The Texas pack says Texas treats a homeschool as a private school, with no registration, no testing and no reporting.\n\nFrom the Texas pack (last verified 2026-11-12). Not legal advice.',
      question: 'Do we have to do state testing?',
      inPack: true,
      citations: [{ type: 'jurisdiction pack', key: 'US-TX', title: 'Texas pack' }],
      sources: [{ title: 'tea.texas.gov', url: 'https://tea.texas.gov/home-schools' }],
    },
    meta: {},
  },
};

const qaOn = {
  'ai.features': { features: [{ key: 'compliance_qa', label: 'Compliance qa' }], inbox: true },
  'ai.run': { runId: 'run1' },
  'ai.run.poll': {
    seq: 1,
    done: true,
    result: { draftIds: ['qa1'], summary: 'Compliance: Do we have to do state testing?', status: 'pending' },
    error: null,
  },
  'draft.get': qaAnswer,
};

const page = {
  'compliance.status': status,
  'compliance.coverage': coverage,
  'program.windows': windows('projected'),
  'student.list': fixtures.students,
  'compliance.generateDocument': letter,
  'attachment.list': [],
};

test('ask (AI): hidden when compliance Q&A is off; nothing else on the page changes', async () => {
  const calls = signedInGuardian({ ...page, 'ai.features': { features: [], inbox: true } });
  renderAt(<CompliancePage />);
  expect(await screen.findByRole('heading', { name: 'Compliance · Texas', level: 1 })).toBeInTheDocument();
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.features')).toBe(true));
  expect(screen.queryByRole('button', { name: 'Ask (AI)' })).toBeNull();
  expect(screen.queryByLabelText('Ask about Texas rules')).toBeNull();
});

test('ask (AI): asks once the question is long enough and shows the pack answer with its sources', async () => {
  const calls = signedInGuardian({ ...page, ...qaOn });
  const { container } = renderAt(<CompliancePage />);
  const go = await screen.findByRole('button', { name: 'Ask (AI)' });
  expect(go).toBeDisabled();
  const field = screen.getByLabelText('Ask about Texas rules');
  // Typed questions may reach the model the guardian set up: say so (C-6).
  expect(field).toHaveAccessibleDescription(/Don't include health or learning details/);
  fireEvent.change(field, { target: { value: ' hi ' } });
  expect(go).toBeDisabled();
  fireEvent.change(field, { target: { value: ' Do we have to do state testing? ' } });
  fireEvent.click(go);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'compliance_qa', input: { question: 'Do we have to do state testing?' } },
    }),
  );
  const shown = await screen.findByRole('region', { name: 'AI answer' });
  expect(within(shown).getByText(/no registration, no testing and no reporting/)).toBeInTheDocument();
  expect(within(shown).getByText('state pack · Texas pack')).toBeInTheDocument();
  const src = within(shown).getByRole('link', { name: 'tea.texas.gov' });
  expect(src).toHaveAttribute('href', 'https://tea.texas.gov/home-schools');
  expect(src).toHaveAttribute('rel', 'noreferrer');
  expect(calls.some((c) => c.command.startsWith('draft.accept') || c.command === 'compliance.completeTask')).toBe(
    false,
  );
  expect(await axeViolations(container)).toEqual([]);
});

test('ask (AI): a question with health or learning details warns as it is typed, and still asks', async () => {
  const calls = signedInGuardian({
    ...page,
    ...qaOn,
    'ai.sensitiveCheck': (p: { text: string }) => ({ classes: /IEP/.test(p.text) ? ['D3'] : [], categories: [] }),
  });
  const { container } = renderAt(<CompliancePage />);
  const field = await screen.findByLabelText('Ask about Texas rules');
  fireEvent.change(field, { target: { value: 'Do we have to do state testing?' } });
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.sensitiveCheck')).toBe(true));
  expect(screen.queryByText(/This may include health or learning details/)).toBeNull();

  const q = 'Does the state need his IEP?';
  fireEvent.change(field, { target: { value: q } });
  expect(await screen.findByText(/This may include health or learning details \(D3\)/)).toBeInTheDocument();
  expect(field).toHaveAccessibleDescription(/It will still be sent to the AI model you set up if you continue/);
  // Warn-only: the question goes as typed.
  fireEvent.click(screen.getByRole('button', { name: 'Ask (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'ai.run', payload: { feature: 'compliance_qa', input: { question: q } } }),
  );
  expect(
    calls.filter((c) => c.command === 'ai.sensitiveCheck').every((c) => Object.keys(c.payload).join() === 'text'),
  ).toBe(true);
  expect(await axeViolations(container)).toEqual([]);
});
