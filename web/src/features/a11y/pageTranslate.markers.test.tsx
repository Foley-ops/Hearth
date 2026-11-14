/**
 * Short student answers ("3/4", "Yes") are too short for the server's backstop to recognise, so the
 * page markers are the defence for them (S355, ADR-155): on every guardian page that shows a
 * child's work, nothing of it is collected for translation.
 */
import { fireEvent, screen, within } from '@testing-library/react';
import { afterEach, beforeAll, expect, test, vi } from 'vitest';
import { fixtures, renderAt, renderRoutes, signedInGuardian } from '../../test/render';
import { AssessmentReportPage } from '../assessments/Checks';
import { PortfolioPage } from '../portfolio/PortfolioPage';
import { ReviewPage } from '../review/ReviewPage';
import { DraftsInbox, type DraftView } from '../settings/DraftsInbox';
import { HelperConversations, type SessionDetail } from '../settings/HelperConversations';
import { collectSegments } from './pageTranslate';

afterEach(() => vi.restoreAllMocks());

function hasAny(segments: string[], texts: string[]) {
  return texts.filter((x) => segments.some((s) => s.includes(x)));
}

test('the review page: typed work, answers and quoted work are never collected', async () => {
  const work = 'The ratio is three to four.';
  signedInGuardian({
    'submission.get': {
      id: 'sub1',
      assignmentId: 'a1',
      studentId: 'eli',
      textBody: `<p>${work}</p>`,
      status: 'submitted',
      selfCheck: null,
      stepsDone: [],
      answers: [
        { id: 'x1', assignmentItemId: 'i1', value: 'Yes, it is bigger', autoResult: 'correct', fixed: false },
        { id: 'x2', assignmentItemId: 'i2', value: 'Half', autoResult: 'incorrect', fixed: false },
      ],
      assignment: {
        id: 'a1',
        courseId: 'm5',
        studentId: 'eli',
        lessonId: null,
        templateKey: null,
        title: 'Section 4.3',
        steps: [],
        answerMode: 'answer',
        gradingMode: 'parent',
        category: 'Practice',
        pointsPossible: 2,
        dueDate: '2026-11-12',
        status: 'submitted',
        items: [
          { id: 'i1', position: 0, label: '4.3.1', answerMode: 'answer', points: 1 },
          { id: 'i2', position: 1, label: '4.3.2', answerMode: 'answer', points: 1 },
        ],
        courseTitle: 'Math 5',
      },
    },
    'attachment.list': [],
    'comment.list': [
      {
        id: 'c1',
        targetType: 'submission',
        targetId: 'sub1',
        anchor: { quote: 'three to four' },
        authorId: 'u1',
        body: 'Nice reasoning',
        createdAt: '2026-11-12T15:00:00Z',
      },
    ],
    'student.list': fixtures.students,
    'course.list': [],
  });
  renderRoutes([{ path: '/review/:submissionId', element: <ReviewPage /> }], '/review/sub1');
  expect(await screen.findByRole('heading', { name: 'Section 4.3' })).toBeInTheDocument();
  await screen.findByText('Nice reasoning', { exact: false });
  const segments = collectSegments(document.body);
  expect(segments).toContain('Section 4.3');
  expect(hasAny(segments, [work, 'Yes, it is bigger', 'Half', 'three to four'])).toEqual([]);
});

test('a helper conversation is never collected', async () => {
  const fs = await import(/* @vite-ignore */ 'node:' + 'fs');
  const cwd = (globalThis as unknown as { process: { cwd(): string } }).process.cwd();
  const hint: SessionDetail = JSON.parse(
    fs.readFileSync(`${cwd}/../fixtures/ai/sessions/hint_tutor.guardian.json`, 'utf8'),
  );
  const { turns: _t, ...summary } = hint;
  void _t;
  signedInGuardian({
    'student.list': fixtures.students,
    'tutor.sessions': [summary],
    'tutor.session': hint,
    'tutor.offList': [],
    'course.list': [],
    'assignment.list': [],
  });
  renderRoutes(
    [{ path: '/settings/ai/conversations', element: <HelperConversations /> }],
    '/settings/ai/conversations',
  );
  const card = (await screen.findAllByRole('article'))[0];
  fireEvent.click(within(card).getByRole('button', { name: 'Read the conversation' }));
  await within(card).findByRole('list', { name: /^Conversation of/ });
  expect(await within(card).findByText("I don't know how to start")).toBeInTheDocument();
  const segments = collectSegments(document.body);
  const said = hint.turns.map((t) => t.text).filter((x) => x.trim().length >= 2);
  expect(said.length).toBeGreaterThan(2);
  expect(hasAny(segments, said)).toEqual([]);
});

beforeAll(() => {
  vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x');
});

test('a narration read by AI in the drafts inbox is never collected', async () => {
  const narration = 'The river was fast after the rain and we saw a heron';
  const d: DraftView = {
    id: 'n1',
    source: 'ai',
    featureKey: 'narration_transcription',
    pluginId: null,
    targetType: 'narration',
    targetId: 'sub1',
    status: 'pending',
    providerId: 'p1',
    model: 'llama3.1:8b',
    promptVersion: null,
    createdAt: '2026-11-13T15:00:00Z',
    mcpAppId: null,
    mcpAppName: null,
    payload: { op: 'record', data: { title: 'Narration: The river', body: narration } },
  };
  signedInGuardian({ 'draft.list': [d] });
  renderAt(<DraftsInbox />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  fireEvent.click(within(list).getByText('Show text'));
  expect(within(list).getByText(narration)).toBeInTheDocument();
  expect(hasAny(collectSegments(document.body), [narration])).toEqual([]);
});

test('a caption in the portfolio (a note, or a photo captured with one) is never collected', async () => {
  signedInGuardian({
    'student.list': fixtures.students,
    'term.list': [],
    'portfolio.list': [
      {
        id: 'p1',
        onDate: '2026-11-09',
        sourceType: 'note',
        sourceId: 'n1',
        caption: 'Built a bird feeder with Grandpa',
        subjectName: 'Science',
        mime: null,
        termId: null,
      },
      {
        id: 'p2',
        onDate: '2026-11-10',
        sourceType: 'attachment',
        sourceId: 'a1',
        caption: 'Counted the eggs in the nest',
        subjectName: 'Science',
        mime: 'application/pdf',
        termId: null,
      },
    ],
    'portfolio.nudges': [],
  });
  renderRoutes([{ path: '/portfolio/:studentId', element: <PortfolioPage /> }], '/portfolio/eli');
  expect(await screen.findByText('Built a bird feeder with Grandpa')).toBeInTheDocument();
  const segments = collectSegments(document.body);
  expect(segments).toContain('Science · Nov 9');
  expect(hasAny(segments, ['bird feeder', 'eggs in the nest'])).toEqual([]);
});

test('a child’s written answer on a check waiting for scoring is never collected', async () => {
  signedInGuardian({
    'assessment.report': {
      attempt: {
        id: 'at1',
        assessmentId: 'a1',
        title: 'Sample Math Check',
        studentId: 'eli',
        status: 'awaiting_scoring',
        currentSection: 's2',
        path: [],
        demo: true,
        notice: null,
        startedAt: '2026-11-12T15:00:00Z',
        finishedAt: null,
      },
      subject: 'math',
      authors: ['Hearth'],
      placement: null,
      placementSection: null,
      skills: [],
      sectionTitles: [['s2', 'Adding']],
      pending: [
        {
          itemId: 's2-q3',
          sectionId: 's2',
          kind: 'short_text',
          prompt: 'How did you work out 9 + 6?',
          points: 2,
          rubric: [],
          passage: null,
          targetWcpm: null,
          response: { text: 'I made ten' },
        },
      ],
    },
  });
  renderRoutes(
    [{ path: '/assessments/attempts/:attemptId', element: <AssessmentReportPage /> }],
    '/assessments/attempts/at1',
  );
  expect(await screen.findByText('I made ten')).toBeInTheDocument();
  const segments = collectSegments(document.body);
  expect(segments).toContain('How did you work out 9 + 6?');
  expect(hasAny(segments, ['I made ten'])).toEqual([]);
});
