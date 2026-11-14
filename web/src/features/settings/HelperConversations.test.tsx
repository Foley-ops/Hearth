import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeAll, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, mockApi, renderRoutes } from '../../test/render';
import { HelperConversations, type SessionDetail, type SessionSummary } from './HelperConversations';
import { SettingsPage } from './SettingsPage';

afterEach(() => vi.restoreAllMocks());

const KINDS = ['hint_tutor', 'writing_coach', 'word_help', 'practice_quiz', 'dictation'] as const;
type Kind = (typeof KINDS)[number];

/** What `tutor.session` gives the guardian for each kind: `fixtures/ai/sessions/<kind>.guardian.json`,
 * the files the API test `guardian_reads_match_the_web_fixtures` checks against the server. */
const detail = {} as Record<Kind, SessionDetail>;

beforeAll(async () => {
  const fs = await import(/* @vite-ignore */ 'node:' + 'fs');
  // Tests run from web/ (`npm --prefix web test`).
  const cwd = (globalThis as unknown as { process: { cwd(): string } }).process.cwd();
  for (const k of KINDS) {
    detail[k] = JSON.parse(fs.readFileSync(`${cwd}/../fixtures/ai/sessions/${k}.guardian.json`, 'utf8'));
  }
});

function summary(d: SessionDetail): SessionSummary {
  const { turns: _turns, ...s } = d;
  void _turns;
  return s;
}

/** Newest first, as the server lists them. */
const all = () => KINDS.map((k) => summary(detail[k])).sort((a, b) => (a.startedAt < b.startedAt ? 1 : -1));

const course = {
  id: 'm5',
  title: 'Math 5',
  subjectId: null,
  gradeBand: null,
  gradingScheme: 'points',
  weights: {},
  textbookId: null,
  studentIds: ['eli', 'june'],
};

function setup(extra: Record<string, unknown> = {}) {
  return mockApi({
    'student.list': fixtures.students,
    'tutor.sessions': (p: { studentId?: string; assignmentId?: string; blockedOnly?: boolean }) =>
      all().filter(
        (s) =>
          (!p.studentId || s.studentId === p.studentId) &&
          (!p.assignmentId || s.assignmentId === p.assignmentId) &&
          (!p.blockedOnly || s.blocked > 0),
      ),
    'tutor.session': (p: { id: Kind }) => detail[p.id],
    'tutor.offList': [],
    'tutor.setOff': { ok: true },
    'course.list': [course],
    'assignment.list': (p: { studentId: string }) =>
      p.studentId === 'eli'
        ? [{ id: 'a2', title: 'Section 4.4', courseTitle: 'Math 5', status: 'todo', studentId: 'eli' }]
        : [],
    ...extra,
  });
}

const routes = [{ path: '/settings/ai/conversations', element: <HelperConversations /> }];

/** The session cards, newest first: quiz, coach, hint, word help, dictation. */
async function cards() {
  await screen.findByText('Practice quiz', { selector: '.chip' });
  return screen.getAllByRole('article');
}

async function open(card: HTMLElement) {
  fireEvent.click(within(card).getByRole('button', { name: 'Read the conversation' }));
  return within(card).findByRole('list', { name: /^Conversation of/ });
}

test('lists every kind with its chip, counts and blocked pill, never the transcript', async () => {
  const calls = setup();
  const { container } = renderRoutes(routes, '/settings/ai/conversations');
  const list = await cards();
  expect(list).toHaveLength(5);
  expect(screen.getByRole('heading', { name: 'Helper conversations' })).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Settings › AI › Conversations' })).toHaveAttribute('href', '/settings/ai');
  expect(calls.find((c) => c.command === 'tutor.sessions')?.payload).toEqual({});
  const [quiz, coach, hint, words, dictation] = list;
  expect(within(hint).getByRole('heading', { name: 'Section 4.3' })).toBeInTheDocument();
  expect(within(hint).getByText('Eli · Math 5 · Tuesday, November 10')).toBeInTheDocument();
  expect(within(hint).getByText('Hint tutor')).toBeInTheDocument();
  expect(within(hint).getByText('6 messages · 2 hints · about 5 min')).toBeInTheDocument();
  expect(within(hint).getByText('1 blocked')).toBeInTheDocument();
  expect(within(coach).getByText('Writing coach')).toBeInTheDocument();
  expect(within(coach).getByText('4 messages · about 3 min')).toBeInTheDocument();
  expect(within(quiz).getByText('Practice quiz')).toBeInTheDocument();
  expect(within(words).getByRole('heading', { name: 'Any page of the portal' })).toBeInTheDocument();
  expect(within(words).getByText('Read-aloud and word help')).toBeInTheDocument();
  expect(within(words).getByText('June · Tuesday, November 10')).toBeInTheDocument();
  expect(within(dictation).getByText('Dictation')).toBeInTheDocument();
  expect(within(dictation).queryByText(/blocked/)).toBeNull();
  // The transcript itself is never in the list.
  expect(screen.queryByText('The answer is 3/4.')).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('?student= (the Students tab link) preselects the pill and sends {studentId}', async () => {
  const calls = setup();
  renderRoutes(routes, '/settings/ai/conversations?student=june');
  await screen.findByText('Read-aloud and word help');
  const group = screen.getByRole('group', { name: 'Show conversations of' });
  expect(within(group).getByRole('button', { name: 'June' })).toHaveAttribute('aria-pressed', 'true');
  expect(within(group).getByRole('button', { name: 'All students' })).toHaveAttribute('aria-pressed', 'false');
  expect(calls.find((c) => c.command === 'tutor.sessions')?.payload).toEqual({ studentId: 'june' });
  expect(screen.getAllByRole('article')).toHaveLength(1);
  fireEvent.click(within(group).getByRole('button', { name: 'All students' }));
  await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(5));
  expect(calls.filter((c) => c.command === 'tutor.sessions').at(-1)?.payload).toEqual({});
});

test('opening a session shows the transcript; a blocked reply is flagged and its original hidden until asked', async () => {
  const calls = setup();
  const { container } = renderRoutes(routes, '/settings/ai/conversations');
  const hint = (await cards())[2];
  const toggle = within(hint).getByRole('button', { name: 'Read the conversation' });
  expect(toggle).toHaveAttribute('aria-expanded', 'false');
  const transcript = await open(hint);
  expect(toggle).toHaveAttribute('aria-expanded', 'true');
  expect(toggle).toHaveTextContent('Hide the conversation');
  expect(calls.find((c) => c.command === 'tutor.session')?.payload).toEqual({ id: 'hint_tutor' });
  const turns = within(transcript).getAllByRole('listitem');
  expect(turns).toHaveLength(6);
  expect(within(turns[0]).getByText('Eli')).toBeInTheDocument();
  expect(within(turns[0]).getByText('Problem 4.3.1')).toBeInTheDocument();
  expect(within(turns[1]).getByText('AI helper')).toBeInTheDocument();
  expect(within(turns[3]).getByText('Hearth')).toBeInTheDocument();
  expect(within(turns[3]).getByText('Blocked: gave the answer')).toBeInTheDocument();
  expect(within(turns[5]).getByText("The helper couldn't answer")).toBeInTheDocument();
  expect(within(turns[5]).getByText('Problem 4.3.2')).toBeInTheDocument();
  // What the AI wrote stays hidden until the guardian asks for it.
  expect(screen.queryByText('The answer is 3/4.')).toBeNull();
  const reveal = within(turns[3]).getByRole('button', { name: 'Show what the AI wrote (hidden from Eli)' });
  expect(reveal).toHaveAttribute('aria-expanded', 'false');
  fireEvent.click(reveal);
  expect(within(turns[3]).getByText('The answer is 3/4.').closest('blockquote')).not.toBeNull();
  expect(within(turns[3]).getByRole('button', { name: 'Hide what the AI wrote' })).toHaveAttribute(
    'aria-expanded',
    'true',
  );
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(toggle);
  expect(within(hint).queryByRole('list', { name: /^Conversation of/ })).toBeNull();
});

test('"Only conversations with blocked replies" asks for blocked ones only', async () => {
  const calls = setup();
  renderRoutes(routes, '/settings/ai/conversations');
  expect(await cards()).toHaveLength(5);
  fireEvent.click(screen.getByLabelText('Only conversations with blocked replies'));
  await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(4));
  expect(calls.filter((c) => c.command === 'tutor.sessions').at(-1)?.payload).toEqual({ blockedOnly: true });
  expect(screen.queryByText('Dictation', { selector: '.chip' })).toBeNull();
});

test('an assignment filter shows its chip and can be cleared', async () => {
  const calls = setup();
  renderRoutes(routes, '/settings/ai/conversations?student=eli&assignment=a1');
  await screen.findByText('On Section 4.3');
  expect(calls.find((c) => c.command === 'tutor.sessions')?.payload).toEqual({ studentId: 'eli', assignmentId: 'a1' });
  expect(screen.getAllByRole('article')).toHaveLength(3);
  fireEvent.click(screen.getByRole('button', { name: 'Show every assignment' }));
  await waitFor(() => expect(screen.getAllByRole('article')).toHaveLength(4));
  await waitFor(() => expect(screen.queryByText('On Section 4.3')).toBeNull());
  expect(calls.filter((c) => c.command === 'tutor.sessions').at(-1)?.payload).toEqual({ studentId: 'eli' });
});

test('word help, read-aloud, the quiz, a student flag, dictation and the coach each read as they happened', async () => {
  setup();
  const { container } = renderRoutes(routes, '/settings/ai/conversations');
  const [quiz, coach, , words, dictation] = await cards();

  const w = within(await open(words)).getAllByRole('listitem');
  expect(within(w[0]).getByText('Listened to')).toBeInTheDocument();
  expect(within(w[0]).getByText('Read the story about the big red hen.')).toBeInTheDocument();
  expect(within(w[1]).getByText('Asked about “hen”')).toBeInTheDocument();
  expect(within(w[1]).getByText('In: “Read the story about the big red hen.”')).toBeInTheDocument();
  expect(within(w[2]).getByText('A hen is a grown-up girl chicken.')).toBeInTheDocument();
  expect(within(w[2]).getByText('Example: The hen sat on her eggs.')).toBeInTheDocument();
  expect(within(w[4]).getByText('Blocked: gave the answer')).toBeInTheDocument();
  fireEvent.click(within(w[4]).getByRole('button', { name: 'Show what the AI wrote (hidden from June)' }));
  expect(within(w[4]).getByText('A fraction is part of a whole, like 3/4.')).toBeInTheDocument();
  expect(within(w[4]).getByText('Example: Three of four slices is 3/4.')).toBeInTheDocument();

  const q = within(await open(quiz)).getAllByRole('listitem');
  const first = q[0];
  expect(within(first).getByText('Adding fractions')).toBeInTheDocument();
  expect(within(first).getByText('What is 1/6 + 1/6?')).toBeInTheDocument();
  expect(within(first).getByText(/numerator · denominator · whole number/)).toBeInTheDocument();
  // The quiz's answers and the dropped question are hidden from the student, and behind a press here.
  expect(within(first).queryByText('Answer: denominator')).toBeNull();
  // The question Hearth left out is flagged on the quiz turn (it counts in "1 blocked").
  expect(within(first).getByText('Questions left out')).toBeInTheDocument();
  fireEvent.click(within(first).getByRole('button', { name: 'Show the quiz answers (hidden from Eli)' }));
  expect(within(first).getByText('Answer: denominator')).toBeInTheDocument();
  expect(within(first).getByText('The bottom number counts the equal parts.', { exact: false })).toBeInTheDocument();
  fireEvent.click(within(first).getByRole('button', { name: 'Show what the AI wrote (hidden from Eli)' }));
  expect(within(first).getByText('Left out: What is 1/4 + 2/4?')).toBeInTheDocument();
  expect(within(first).getByText('Left out because it gave away an answer from your key.')).toBeInTheDocument();
  const answers = within(quiz).getAllByText(/^Answer to question/);
  expect(answers.map((a) => a.textContent)).toEqual([
    'Answer to question 1: 2/6',
    'Answer to question 2: numerator',
    'Answer to question 3: 3/5',
  ]);
  expect(within(quiz).getAllByText('Right')).toHaveLength(2);
  expect(within(quiz).getByText('Not right')).toBeInTheDocument();
  expect(within(quiz).getByText('Marked “This looks wrong”')).toBeInTheDocument();
  expect(within(quiz).getByText('About: “Adding fractions”')).toBeInTheDocument();
  expect(within(quiz).getByText('Eli said: “I think the numerator one is right”')).toBeInTheDocument();

  const d = within(await open(dictation)).getAllByRole('listitem');
  expect(d).toHaveLength(2);
  expect(within(d[0]).getByText('Spoke instead of typing')).toBeInTheDocument();
  expect(within(d[1]).getByText('We hid under the table with the dog.')).toBeInTheDocument();

  const c = within(await open(coach)).getAllByRole('listitem');
  expect(within(c[3]).getByText('Blocked: rewrote the writing')).toBeInTheDocument();
  expect(within(c[3]).queryByText(/better version/)).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('the guardian turns helpers off for the work from its card, and per course or assignment below', async () => {
  const calls = setup();
  renderRoutes(routes, '/settings/ai/conversations');
  const hint = (await cards())[2];
  const sw = within(hint).getByRole('switch', { name: 'Helpers on for Section 4.3' });
  expect(sw).toBeChecked();
  fireEvent.click(sw);
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'tutor.setOff')?.payload).toEqual({
      targetType: 'assignment',
      targetId: 'a1',
      off: true,
    }),
  );
  // Sessions not tied to an assignment have no switch.
  expect(within(screen.getAllByRole('article')[3]).queryByRole('switch')).toBeNull();

  const where = screen.getByRole('region', { name: 'Where helpers are off' });
  expect(within(where).getByText('Quizzes and tests never get a helper.')).toBeInTheDocument();
  fireEvent.click(within(where).getByRole('switch', { name: 'Helpers off in Math 5' }));
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'tutor.setOff').at(-1)?.payload).toEqual({
      targetType: 'course',
      targetId: 'm5',
      off: true,
    }),
  );
  const pickEli = await within(where).findByLabelText('Assignment for Eli');
  expect(within(where).queryByLabelText('Assignment for June')).toBeNull();
  const add = within(where).getByRole('button', { name: 'Turn helpers off' });
  expect(add).toBeDisabled();
  fireEvent.change(pickEli, { target: { value: 'a2' } });
  fireEvent.click(add);
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'tutor.setOff').at(-1)?.payload).toEqual({
      targetType: 'assignment',
      targetId: 'a2',
      off: true,
    }),
  );
});

test('assignments with helpers off are listed and can be turned back on', async () => {
  const calls = setup({
    'tutor.offList': [
      { targetType: 'course', targetId: 'm5', title: 'Math 5', studentId: null },
      { targetType: 'assignment', targetId: 'a1', title: 'Section 4.3', studentId: 'eli' },
    ],
    'tutor.sessions': all().map((s) => (s.assignmentId ? { ...s, helperOff: true } : s)),
  });
  renderRoutes(routes, '/settings/ai/conversations');
  const hint = (await cards())[2];
  expect(within(hint).getByRole('switch', { name: 'Helpers on for Section 4.3' })).not.toBeChecked();
  const where = screen.getByRole('region', { name: 'Where helpers are off' });
  expect(await within(where).findByRole('switch', { name: 'Helpers off in Math 5' })).toBeChecked();
  fireEvent.click(within(where).getByRole('button', { name: 'Turn helpers back on for Section 4.3' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'tutor.setOff')?.payload).toEqual({
      targetType: 'assignment',
      targetId: 'a1',
      off: false,
    }),
  );
});

test('the assignment chip keeps its title when the other filters leave no conversation', async () => {
  setup();
  renderRoutes(routes, '/settings/ai/conversations?student=june&assignment=a1');
  expect(await screen.findByText('No conversations yet.')).toBeInTheDocument();
  expect(await screen.findByText('On Section 4.3')).toBeInTheDocument();
  expect(screen.queryByText(/A deleted assignment/)).toBeNull();
});

test('a course with helpers off: the card says so and its switch cannot turn the work back on', async () => {
  setup({
    'tutor.offList': [{ targetType: 'course', targetId: 'm5', title: 'Math 5', studentId: null }],
    'tutor.sessions': all().map((s) => (s.assignmentId ? { ...s, helperOff: true } : s)),
  });
  renderRoutes(routes, '/settings/ai/conversations');
  const hint = (await cards())[2];
  const sw = within(hint).getByRole('switch', { name: 'Helpers on for Section 4.3' });
  await waitFor(() => expect(sw).toBeDisabled());
  expect(sw).not.toBeChecked();
  expect(
    within(hint).getByText('Off for all of Math 5: turn it back on under “Where helpers are off”.'),
  ).toBeInTheDocument();
});

test('no conversations yet', async () => {
  setup({ 'tutor.sessions': [] });
  renderRoutes(routes, '/settings/ai/conversations');
  expect(await screen.findByText('No conversations yet.')).toBeInTheDocument();
});

test('Settings routes /settings/ai/conversations to the viewer with the AI section active', async () => {
  setup();
  renderRoutes([{ path: '/settings/*', element: <SettingsPage /> }], '/settings/ai/conversations');
  expect(await screen.findByRole('heading', { name: 'Helper conversations' })).toBeInTheDocument();
  const nav = screen.getByRole('navigation', { name: 'Settings' });
  expect(within(nav).getByRole('link', { name: 'AI' })).toHaveClass('active');
});
