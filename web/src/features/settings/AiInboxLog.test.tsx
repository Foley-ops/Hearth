import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { saveFile } from '../../lib/download';
import { AiLog, type LogRow } from './AiLog';
import { datesPassed, DraftsInbox, type DraftView } from './DraftsInbox';

vi.mock('../../lib/download', async (orig) => ({
  ...(await orig<typeof import('../../lib/download')>()),
  saveFile: vi.fn(),
}));

const names = {
  features: { syllabus: 'Syllabus' },
  plugins: { 'org.example.reading': 'Reading minutes' },
  providers: { p1: { label: 'Ollama', local: true } },
};

function draft(over: Partial<DraftView>): DraftView {
  return {
    id: 'd1',
    source: 'ai',
    featureKey: 'syllabus',
    pluginId: null,
    targetType: 'lesson',
    targetId: null,
    status: 'pending',
    providerId: 'p1',
    model: 'llama3.1:8b',
    promptVersion: 'syllabus@3',
    createdAt: '2026-11-13T15:00:00Z',
    mcpAppId: null,
    mcpAppName: null,
    payload: { op: 'create', data: { title: 'Week 1: Fractions', minutes: 30 } },
    ...over,
  };
}

test('inbox: a connected app’s drafts say which app, and schedule changes show before and after', async () => {
  const app = {
    source: 'ai' as const,
    featureKey: 'mcp:hearth_draft_schedule_change',
    providerId: null,
    model: null,
    promptVersion: null,
  };
  const calls = signedInGuardian({
    'draft.list': [
      draft({
        ...app,
        id: 'm1',
        mcpAppId: 'c1',
        mcpAppName: 'Planner app',
        targetType: 'schedule',
        targetId: 'b1',
        payload: {
          op: 'update',
          data: { id: 'b1', title: 'Math: ratios' },
          meta: { before: { title: 'Math', start: '2026-11-10T15:00:00Z' } },
        },
      }),
      draft({
        ...app,
        id: 'm2',
        mcpAppId: 'c2',
        mcpAppName: null,
        featureKey: 'mcp:hearth_draft_message',
        targetType: 'messages',
        payload: { op: 'create', data: { kind: 'note', body: 'Field trip Friday' } },
      }),
    ],
    'draft.accept': { ok: true },
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const fromApp = await within(list).findByRole('article', { name: 'From Planner app' });
  expect(within(fromApp).getByText(/^Before: Math, .* → After: Math: ratios, /)).toBeInTheDocument();
  const removed = within(list).getByRole('article', { name: 'From A removed app' });
  expect(within(removed).getByText('Field trip Friday')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(within(fromApp).getByRole('button', { name: 'Accept: From Planner app' }));
  await waitFor(() => expect(calls.find((c) => c.command === 'draft.accept')?.payload).toEqual({ id: 'm1' }));
});

test('inbox: a plugin action an app ran names both the app and the plugin', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'p1',
        source: 'plugin',
        featureKey: 'org.example.reading',
        pluginId: 'org.example.reading',
        providerId: null,
        model: null,
        promptVersion: null,
        mcpAppId: 'c1',
        mcpAppName: 'Planner app',
        payload: { op: 'create', data: { caption: 'Read 20 minutes' } },
      }),
    ],
  });
  renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const card = await within(list).findByRole('article', { name: 'From Planner app via Reading minutes' });
  expect(within(card).getByText('Plugin draft')).toBeInTheDocument();
  expect(
    within(card).getByRole('button', { name: 'Accept: From Planner app via Reading minutes' }),
  ).toBeInTheDocument();
});

test('inbox: each draft shows what made it, and Accept, Edit and Discard act on it', async () => {
  const calls = signedInGuardian({
    'draft.list': [
      draft({}),
      draft({
        id: 'd2',
        source: 'plugin',
        featureKey: 'plugin:org.example.reading',
        pluginId: 'org.example.reading',
        providerId: null,
        model: null,
        promptVersion: null,
        payload: { op: 'create', data: { caption: 'Read 20 minutes' } },
      }),
    ],
    'draft.accept': { ok: true },
    'draft.discard': { ok: true },
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const ai = await within(list).findByRole('article', { name: 'Syllabus' });
  expect(within(ai).getByText('AI draft')).toBeInTheDocument();
  expect(within(ai).getByText('Week 1: Fractions')).toBeInTheDocument();
  expect(within(ai).getByText(/On this computer · Ollama · llama3\.1:8b · prompt v3/)).toBeInTheDocument();
  const plugin = within(list).getByRole('article', { name: 'Reading minutes' });
  expect(within(plugin).getByText('Plugin draft')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(within(ai).getByRole('button', { name: 'Accept: Syllabus' }));
  await waitFor(() => expect(calls.find((c) => c.command === 'draft.accept')?.payload).toEqual({ id: 'd1' }));
  fireEvent.click(within(plugin).getByRole('button', { name: 'Discard: Reading minutes' }));
  await waitFor(() => expect(calls.find((c) => c.command === 'draft.discard')?.payload).toEqual({ id: 'd2' }));

  // Edit, then accept the edited fields.
  fireEvent.click(within(ai).getByRole('button', { name: 'Edit: Syllabus' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit before accepting' });
  const box = within(dialog).getByLabelText('Fields (JSON)');
  fireEvent.change(box, { target: { value: '{ "title": "Week 1: Halves" ' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Accept edited' }));
  expect(within(dialog).getByText('That is not valid JSON.')).toBeInTheDocument();
  fireEvent.change(box, { target: { value: '{ "title": "Week 1: Halves", "minutes": 30 }' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Accept edited' }));
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'draft.accept').at(-1)?.payload).toEqual({
      id: 'd1',
      data: { title: 'Week 1: Halves', minutes: 30 },
    }),
  );
});

test('inbox: one AI answer’s drafts stay together, with its summary once and each part', async () => {
  const meta = (part: number) => ({ groupId: 'g1', part, of: 2, summary: 'Fractions plan' });
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'a2',
        targetType: 'lessons',
        payload: { op: 'create', data: { title: 'Comparing' }, meta: meta(2) },
      }),
      draft({ id: 'x', featureKey: 'other', payload: { op: 'create', data: { title: 'Elsewhere' } } }),
      draft({
        id: 'a1',
        targetType: 'documents',
        payload: { op: 'create', data: { kind: 'syllabus', title: 'Fractions plan', body: 'Week 1' }, meta: meta(1) },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const cards = within(list).getAllByRole('article');
  expect(cards.map((c) => within(c).getByRole('heading').id)).toEqual(['draft-a1', 'draft-a2', 'draft-x']);
  expect(within(list).getAllByText('Fractions plan', { selector: '.draft-group' })).toHaveLength(1);
  expect(within(cards[0]).getByText(/Part 1 of 2/)).toBeInTheDocument();
  expect(within(cards[1]).getByText(/Part 2 of 2/)).toBeInTheDocument();
  expect(within(cards[2]).queryByText(/Part \d of/)).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: any draft with text shows it, and warning codes become pills', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'f1',
        targetType: 'feedback',
        payload: {
          op: 'create',
          data: { submissionId: 's1', body: 'Nice work on 4.3.\nCheck problem 5.' },
          meta: { warnings: ['possible_real_name', 'number_not_in_evidence', 'some_future_code'] },
        },
      }),
      draft({
        id: 'd1',
        targetType: 'documents',
        payload: {
          op: 'create',
          data: { kind: 'weekly_digest', title: 'Week of Nov 9', body: 'A plain answer' },
          meta: { unstructured: true, warnings: ['placeholder_name', 'sensitive_d2', 'sensitive_d3'] },
        },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const [feedback, doc] = within(list).getAllByRole('article');
  expect(within(feedback).getByText('Show text')).toBeInTheDocument();
  expect(within(feedback).getByText(/Nice work on 4\.3\./)).toBeInTheDocument();
  expect(within(feedback).getByText('Check names')).toBeInTheDocument();
  expect(within(feedback).getByText('Check numbers')).toBeInTheDocument();
  expect(within(feedback).queryByText(/some_future_code/)).toBeNull();
  expect(within(doc).getByText('Week of Nov 9')).toBeInTheDocument();
  expect(within(doc).getByText('A plain answer')).toBeInTheDocument();
  expect(within(doc).getByText('Plain text answer')).toBeInTheDocument();
  expect(within(doc).getByText('Check names')).toBeInTheDocument();
  // The request looked sensitive (ADR-179): the class, never the words.
  expect(within(doc).getByText('Asked with grades or behavior (D2)')).toBeInTheDocument();
  expect(within(doc).getByText('Asked with health or learning details (D3)')).toBeInTheDocument();
  expect(within(feedback).queryByText(/Asked with/)).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: an answer lists the records it cites, and a source opens in a new tab (S340)', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'q1',
        featureKey: 'ask_hearth',
        targetType: 'documents',
        payload: {
          op: 'create',
          data: {
            kind: 'ask_hearth',
            title: 'Ask Hearth: What is left in Math 5?',
            body: 'One assignment is still to do.',
            citations: [{ type: 'assignment', id: 'a-real', title: 'Section 4.3' }],
            sources: [
              { title: 'Texas Education Agency', url: 'https://tea.texas.gov/' },
              { title: 'Not a link', url: 'javascript:alert(1)' },
            ],
          },
        },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const card = within(list).getByRole('article');
  expect(within(card).getByText('One assignment is still to do.')).toBeInTheDocument();
  expect(within(card).getByText('Records used')).toBeInTheDocument();
  expect(within(card).getByText('assignment · Section 4.3')).toBeInTheDocument();
  const link = within(card).getByRole('link', { name: 'Texas Education Agency' });
  expect(link).toHaveAttribute('target', '_blank');
  expect(link).toHaveAttribute('rel', 'noreferrer');
  expect(within(card).queryByRole('link', { name: 'Not a link' })).toBeNull();
  expect(within(card).getByText('Not a link')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: a weekly digest shows its sections and links to its charts', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'w1',
        featureKey: 'weekly_digest',
        targetType: 'documents',
        payload: {
          op: 'create',
          data: {
            kind: 'weekly_digest',
            title: 'Weekly digest · Nov 9–13',
            body: 'A steady week.',
            sections: [{ heading: 'Eli', body: 'Eli finished 2 sections.' }],
            charts: [
              { studentId: 'eli', metric: 'B2', subjectId: 'tb1', title: '7 sections behind plan in Sample Math 6' },
              { studentId: 'eli', metric: 'B2' },
            ],
          },
        },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const card = within(list).getByRole('article');
  fireEvent.click(within(card).getByText('Show text'));
  expect(within(card).getByRole('heading', { name: 'Eli' })).toBeInTheDocument();
  expect(within(card).getByRole('heading', { name: 'Charts' })).toBeInTheDocument();
  const links = within(card).getAllByRole('link');
  expect(links).toHaveLength(1);
  expect(links[0]).toHaveTextContent('7 sections behind plan in Sample Math 6');
  expect(links[0]).toHaveAttribute('href', '/progress?student=eli&range=weeks4');
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: empty when nothing waits', async () => {
  signedInGuardian({ 'draft.list': [] });
  renderAt(<DraftsInbox names={names} />);
  expect(await screen.findByText('Inbox clear.')).toBeInTheDocument();
});

const rows: LogRow[] = [
  {
    id: 'l1',
    at: '2026-11-13T15:00:00Z',
    actor: 'user:g1',
    who: 'Dana',
    featureKey: 'syllabus',
    mcpAppId: null,
    dataClass: 'D1',
    providerId: 'p2',
    provider: 'Anthropic API',
    local: false,
    model: 'claude-haiku-5-5',
    tokensIn: 1200,
    tokensOut: 300,
    costCents: 2,
    outcome: 'ok',
  },
  {
    id: 'l2',
    at: '2026-11-13T14:00:00Z',
    actor: 'plugin:org.example.reading',
    who: 'Reading minutes',
    featureKey: 'plugin:org.example.reading',
    mcpAppId: null,
    dataClass: 'D2',
    providerId: null,
    provider: null,
    local: null,
    model: null,
    tokensIn: null,
    tokensOut: null,
    costCents: null,
    outcome: 'denied_cloud_not_allowed',
  },
];

test('log: who, what, where and outcome; filters go to the command; CSV download', async () => {
  const calls = signedInGuardian({ 'ai.log': rows });
  const features = [
    { key: 'syllabus', label: 'Syllabus' },
    { key: 'plugin:org.example.reading', label: 'Reading minutes' },
  ];
  const { container } = renderAt(<AiLog features={features} />);
  const table = await screen.findByRole('table', { name: 'AI log' });
  const first = within(table).getAllByRole('row')[1];
  expect(first).toHaveTextContent('Dana');
  expect(first).toHaveTextContent('Cloud · Anthropic API · claude-haiku-5-5');
  expect(first).toHaveTextContent('1200 / 300');
  expect(first).toHaveTextContent('$0.02');
  expect(first).toHaveTextContent('Answered');
  const second = within(table).getAllByRole('row')[2];
  expect(second).toHaveTextContent('Reading minutes');
  expect(second).toHaveTextContent('Refused: cloud not allowed');
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.change(screen.getByLabelText('Outcome'), { target: { value: 'refused' } });
  fireEvent.change(screen.getByLabelText('Feature or app'), { target: { value: 'plugin:org.example.reading' } });
  fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-11-01' } });
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'ai.log').at(-1)?.payload).toEqual({
      kind: 'refused',
      feature: 'plugin:org.example.reading',
      from: '2026-11-01',
    }),
  );

  const download = screen.getByRole('button', { name: 'Download CSV' });
  await waitFor(() => expect(download).toBeEnabled());
  fireEvent.click(download);
  const file = vi.mocked(saveFile).mock.calls.at(-1)?.[0];
  expect(file?.fileName).toBe('ai-log.csv');
  const csv = atob(file!.dataBase64);
  expect(csv.split('\n')[0]).toContain('Who');
  expect(csv).toContain('Dana');
  expect(csv).toContain('Refused: cloud not allowed');
});

test('log: mcp rows show the tool and the app', async () => {
  const app = (over: Partial<LogRow>): LogRow => ({
    ...rows[0],
    actor: 'app:c1',
    who: 'Claude Desktop',
    mcpAppId: 'c1',
    providerId: null,
    provider: null,
    local: null,
    model: null,
    tokensIn: null,
    tokensOut: null,
    costCents: null,
    ...over,
  });
  const calls = signedInGuardian({
    'ai.log': [
      app({ id: 'm1', featureKey: 'mcp:hearth_get_gradebook', dataClass: 'D2', outcome: 'ok' }),
      app({ id: 'm2', featureKey: 'mcp:hearth_apply_draft', dataClass: 'D0', outcome: 'denied_scope' }),
      app({ id: 'm3', featureKey: 'mcp:auth', dataClass: 'D0', outcome: 'denied_revoked' }),
    ],
  });
  const features = [
    { key: 'syllabus', label: 'Syllabus' },
    { key: 'app:c1', label: 'Claude Desktop' },
  ];
  const { container } = renderAt(<AiLog features={features} />);
  const table = await screen.findByRole('table', { name: 'AI log' });
  const [, gradebook, apply, auth] = within(table).getAllByRole('row');
  expect(gradebook).toHaveTextContent('Claude Desktop');
  expect(gradebook).toHaveTextContent('AI app: hearth_get_gradebook');
  expect(gradebook).toHaveTextContent('D2');
  expect(gradebook).toHaveTextContent('Answered');
  expect(apply).toHaveTextContent('AI app: hearth_apply_draft');
  expect(apply).toHaveTextContent("Refused: outside the app's access");
  expect(auth).toHaveTextContent('AI app: connection check');
  expect(auth).toHaveTextContent('Refused: connection revoked');
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.change(screen.getByLabelText('Feature or app'), { target: { value: 'app:c1' } });
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'ai.log').at(-1)?.payload).toEqual({ feature: 'app:c1' }),
  );
});

test('inbox: a plan of schedule changes is one card with its summary and a line per change', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'b1',
        targetType: 'schedule',
        payload: {
          op: 'batch',
          data: {
            changes: [
              { op: 'create', data: { title: 'Math 5' } },
              { op: 'create', data: { title: 'Math 5' } },
            ],
          },
          meta: {
            summary: 'Weekly Math 5 blocks, Mon–Thu 9:00, 45 min, through Jan 8',
            changes: [
              {
                op: 'create',
                after: { title: 'Math 5', start: '2026-11-16T15:00:00Z', repeats: 'Mon–Thu at 9:00, Nov 16 – Dec 6' },
              },
              {
                op: 'create',
                after: { title: 'Math 5', start: '2026-12-14T15:00:00Z', repeats: 'Mon–Thu at 9:00, Dec 12 – Jan 8' },
              },
            ],
          },
        },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const [card] = within(list).getAllByRole('article');
  expect(within(card).getByText('Weekly Math 5 blocks, Mon–Thu 9:00, 45 min, through Jan 8')).toBeInTheDocument();
  expect(within(card).getByText('Schedule changes: 2')).toBeInTheDocument();
  expect(within(card).getByText('Add: Math 5, Mon–Thu at 9:00, Nov 16 – Dec 6')).toBeInTheDocument();
  expect(within(card).getByText('Add: Math 5, Mon–Thu at 9:00, Dec 12 – Jan 8')).toBeInTheDocument();
  expect(within(card).queryByText(/changes, /)).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: a batch left alone in its group shows its summary once', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'b1',
        targetType: 'schedule',
        payload: {
          op: 'batch',
          data: { changes: [{ op: 'create', data: { title: 'Math 5' } }] },
          meta: {
            groupId: 'g1',
            part: 2,
            of: 2,
            summary: 'Weekly Math 5 blocks',
            changes: [{ op: 'create', after: { title: 'Math 5', repeats: 'Mon–Thu at 9:00, Nov 16 – Dec 6' } }],
          },
        },
      }),
    ],
  });
  renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const [card] = within(list).getAllByRole('article');
  expect(within(card).getAllByText('Weekly Math 5 blocks')).toHaveLength(1);
  expect(within(card).getByText('Schedule changes: 1')).toBeInTheDocument();
});

test('inbox: an outing’s portfolio page says it is for after the outing', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'p1',
        featureKey: 'outing_plan',
        targetType: 'portfolio',
        promptVersion: 'outing_plan@1',
        payload: {
          op: 'create',
          data: {
            studentId: 'eli',
            sourceType: 'note',
            onDate: '2026-11-20',
            caption: 'Our visit to the museum: what we saw and learned.',
          },
          meta: { summary: 'Portfolio page: Museum, Fri Nov 20', afterDate: '2026-11-20' },
        },
      }),
      draft({
        id: 'p2',
        featureKey: 'outing_plan',
        targetType: 'portfolio',
        promptVersion: 'outing_plan@1',
        payload: {
          op: 'create',
          data: { studentId: 'june', sourceType: 'note', onDate: '2026-11-10', caption: 'Our visit to the farm.' },
          meta: { summary: 'Portfolio page: Farm, Tue Nov 10' },
        },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const [ahead, past] = within(list).getAllByRole('article');
  expect(within(ahead).getByText('Our visit to the museum: what we saw and learned.')).toBeInTheDocument();
  expect(within(ahead).getByText('For after the outing on Nov 20')).toBeInTheDocument();
  expect(within(past).getByText('Our visit to the farm.')).toBeInTheDocument();
  expect(within(past).queryByText(/For after the outing/)).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: a reading check shows its summary, its questions and the general-questions pill', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'c1',
        featureKey: 'comprehension_questions',
        targetType: 'reading_checks',
        targetId: 'r1',
        payload: {
          op: 'create',
          data: { entryId: 'r1', kind: 'questions', prompt: 'Remember\n1. Who comes to stay at the inn?' },
          meta: { chapter: 3, summary: 'Chapter 3 questions: Treasure Island (Eli)', warnings: ['general_questions'] },
        },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const card = within(list).getByRole('article');
  expect(within(card).getByText('Chapter 3 questions: Treasure Island (Eli)')).toBeInTheDocument();
  expect(within(card).getByText('General questions')).toBeInTheDocument();
  fireEvent.click(within(card).getByText('Show text'));
  expect(within(card).getByText(/Who comes to stay at the inn\?/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: a rubric shows its criteria with the points Hearth set, and the rubric it replaces', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'r1',
        featureKey: 'rubric',
        targetType: 'rubrics',
        targetId: 'a1',
        payload: {
          op: 'create',
          data: {
            title: 'Section 4.3 rubric',
            assignmentId: 'a1',
            criteria: [
              {
                label: 'Ideas',
                levels: [
                  { label: 'Strong', points: 2, descriptor: 'A clear method every time.' },
                  { label: 'Beginning', points: 1, descriptor: 'No method yet.' },
                ],
              },
            ],
          },
          meta: { summary: 'Rubric for Section 4.3', before: { rubric: 'Old rubric' } },
        },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const card = within(list).getByRole('article');
  expect(within(card).getByText('Section 4.3 rubric')).toBeInTheDocument();
  expect(within(card).getByText('Replaces the attached rubric: Old rubric')).toBeInTheDocument();
  fireEvent.click(within(card).getByText('Show text'));
  expect(within(card).getByRole('heading', { name: 'Ideas' })).toBeInTheDocument();
  expect(within(card).getByText(/Strong \(worth 2\): A clear method every time\./)).toBeInTheDocument();
  expect(within(card).getByText(/Beginning \(worth 1\): No method yet\./)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: a decodable story shows its taught patterns and asks to check it decodes', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 's1',
        featureKey: 'decodable_text',
        targetType: 'documents',
        targetId: 'tb1',
        payload: {
          op: 'create',
          data: {
            kind: 'decodable_text',
            title: 'Sam and the Cap',
            body: 'Sam has a cap.',
            sections: [{ heading: 'Questions', body: '1. What does Sam have?' }],
          },
          meta: { patterns: ['Short a', 'Digraph sh'], warnings: ['check_decodable'], summary: 'Decodable story' },
        },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const card = within(list).getByRole('article');
  expect(within(card).getByText('Sam and the Cap')).toBeInTheDocument();
  expect(within(card).getByText('Check it decodes')).toBeInTheDocument();
  expect(within(card).getByText('Taught patterns: Short a, Digraph sh')).toBeInTheDocument();
  fireEvent.click(within(card).getByText('Show text'));
  expect(within(card).getByText('Sam has a cap.')).toBeInTheDocument();
  expect(within(card).getByRole('heading', { name: 'Questions' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: a vocabulary list shows each card with its meaning and example', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'v1',
        featureKey: 'vocabulary',
        targetType: 'documents',
        targetId: 'n1',
        payload: {
          op: 'create',
          data: {
            kind: 'vocabulary',
            title: 'Words for cells',
            body: 'cell — The smallest living part.\nnucleus — The center of a cell.',
            cards: [
              { term: 'cell', meaning: 'The smallest living part.', example: 'You have many cells.' },
              { term: 'nucleus', meaning: 'The center of a cell.', example: '' },
            ],
          },
          meta: { summary: 'Words for cells' },
        },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const card = within(list).getByRole('article');
  fireEvent.click(within(card).getByText('Show text'));
  expect(within(card).getByRole('heading', { name: 'cell' })).toBeInTheDocument();
  expect(within(card).getByRole('heading', { name: 'nucleus' })).toBeInTheDocument();
  expect(within(card).getByText(/Example: You have many cells\./)).toBeInTheDocument();
  expect(within(card).queryByText(/cell — The smallest living part/)).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

const worksheetData = {
  kind: 'worksheet',
  title: 'Fractions practice sheet',
  body: 'Show your work.',
  instructions: 'Show your work.',
  example: { problem: '1/5 + 2/5', solution: 'Same bottoms: add the tops. 3/5' },
  sections: [
    { heading: 'Warm up', items: ['Find 1/2 + 1/4.', 'Find 2/3 - 1/3.'] },
    { heading: 'Word problems', items: ['Eli shares 3/4 of a pizza.'] },
  ],
  assignmentId: 'a1',
};

test('inbox: a worksheet shows its worked example and every problem, numbered as it prints', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'w1',
        featureKey: 'worksheet',
        targetType: 'documents',
        targetId: 'a1',
        payload: { op: 'create', data: worksheetData },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const card = within(await screen.findByRole('list', { name: 'Drafts inbox' })).getByRole('article');
  expect(within(card).getByText('Fractions practice sheet')).toBeInTheDocument();
  fireEvent.click(within(card).getByText('Show text'));
  expect(within(card).getByRole('heading', { name: 'Worked example' })).toBeInTheDocument();
  expect(within(card).getByText(/Solution: Same bottoms/)).toBeInTheDocument();
  expect(within(card).getByRole('heading', { name: 'Warm up' })).toBeInTheDocument();
  expect(within(card).getByText(/1\. Find 1\/2 \+ 1\/4\.\s+2\. Find 2\/3 - 1\/3\./)).toBeInTheDocument();
  expect(within(card).getByText('3. Eli shares 3/4 of a pizza.')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: word problems off the student’s interests say so', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'p1',
        featureKey: 'word_problems',
        targetType: 'assignments',
        payload: { op: 'create', data: { title: 'Fun fractions' }, meta: { warnings: ['off_interest'] } },
      }),
    ],
  });
  renderAt(<DraftsInbox names={names} />);
  const card = within(await screen.findByRole('list', { name: 'Drafts inbox' })).getByRole('article');
  expect(within(card).getByText('Check interests')).toBeInTheDocument();
});

test('inbox: kept documents print as PDF; pending drafts and other kinds are not listed', async () => {
  const pdf = { fileName: 'fractions-practice-sheet.pdf', mime: 'application/pdf', dataBase64: 'JVBERg==' };
  const calls = signedInGuardian({
    'draft.list': (p: { status?: string }) =>
      p.status === 'accepted'
        ? [
            draft({
              id: 'w1',
              featureKey: 'worksheet',
              status: 'accepted',
              targetType: 'documents',
              payload: { op: 'create', data: worksheetData },
            }),
            draft({
              id: 'x1',
              status: 'accepted',
              targetType: 'assignments',
              payload: { op: 'create', data: { title: 'Practice' } },
            }),
          ]
        : p.status === 'edited'
          ? [
              draft({
                id: 'v1',
                featureKey: 'vocabulary',
                status: 'edited',
                targetType: 'documents',
                payload: { op: 'create', data: { kind: 'vocabulary', title: 'Words for π', body: 'pi — a number' } },
              }),
            ]
          : [],
    'draft.pdf': (p: { id: string }) =>
      p.id === 'v1' ? { ...pdf, fileName: 'words-for.pdf', unprintable: ['π'] } : { ...pdf, unprintable: [] },
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  expect(await screen.findByText('Inbox clear.')).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'draft.list' && (c.payload as { status: string }).status === 'accepted')).toBe(
    false,
  );
  fireEvent.click(screen.getByRole('button', { name: 'Show kept documents' }));
  const kept = await screen.findByRole('list', { name: 'Kept documents' });
  expect(within(kept).getAllByRole('article')).toHaveLength(2);
  expect(within(kept).queryByText('Practice')).toBeNull();

  fireEvent.click(within(kept).getByRole('button', { name: 'Print (PDF): Fractions practice sheet' }));
  await waitFor(() => expect(calls).toContainEqual({ command: 'draft.pdf', payload: { id: 'w1' } }));
  await waitFor(() => expect(vi.mocked(saveFile).mock.calls.at(-1)?.[0].fileName).toBe('fractions-practice-sheet.pdf'));

  fireEvent.click(within(kept).getByRole('button', { name: 'Print (PDF): Words for π' }));
  await waitFor(() => expect(vi.mocked(saveFile).mock.calls.at(-1)?.[0].fileName).toBe('words-for.pdf'));
  expect(await screen.findByText("Some symbols can't print and show as ?: π")).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: writing feedback shows its comment, the suggested score for the guardian, and each rubric line', async () => {
  signedInGuardian({
    'draft.list': [
      draft({
        id: 'f1',
        featureKey: 'writing_feedback',
        promptVersion: 'writing_feedback@1',
        targetType: 'feedback',
        targetId: 'sub1',
        payload: {
          op: 'create',
          data: {
            targetType: 'submission',
            targetId: 'sub1',
            body: 'Your story is easy to follow.\n\nIdeas: Your main idea is clear.',
          },
          meta: {
            summary: 'Feedback on Storm story',
            suggestedScore: 9,
            maxScore: 12,
            pointsPossible: 20,
            criteria: [
              {
                label: 'Ideas',
                level: 1,
                levelLabel: 'Strong',
                score: 4,
                points: 4,
                comment: 'Your main idea is clear.',
                evidence: ['The storm came at night'],
              },
            ],
            warnings: ['quote_not_in_work', 'score_in_comment'],
          },
        },
      }),
    ],
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const card = within(list).getByRole('article');
  expect(within(card).getByText('Feedback on Storm story')).toBeInTheDocument();
  expect(within(card).getByText('Suggested score: 9 of 12. You set the grade.')).toBeInTheDocument();
  expect(within(card).getByText('Check quotes')).toBeInTheDocument();
  expect(within(card).getByText('Check for scores')).toBeInTheDocument();
  fireEvent.click(within(card).getByText('Show text'));
  expect(within(card).getByText(/Your story is easy to follow\./)).toBeInTheDocument();
  fireEvent.click(within(card).getByText('Rubric lines (1)'));
  expect(within(card).getByText(/Ideas · Strong · 4\/4/)).toBeInTheDocument();
  expect(within(card).getByText('The storm came at night').tagName).toBe('Q');
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: answers read from photos show what is recorded and what to check by hand (S335)', async () => {
  const calls = signedInGuardian({
    'draft.list': [
      draft({
        id: 'p1',
        featureKey: 'photo_answers',
        promptVersion: 'photo_answers@1',
        targetType: 'answers',
        targetId: 'sub1',
        payload: {
          op: 'record',
          data: { submissionId: 'sub1', answers: [{ itemId: 'i1', value: '1/2' }] },
          meta: {
            summary: 'Read 1 of 3 answers on Practice 4.3; check 2 by hand',
            read: [{ label: '4.3.1', value: '1/2', confidence: 0.95, photo: 1 }],
            unsure: [
              { label: '4.3.2', readAs: '7/12', confidence: 0.55, photo: 2 },
              { label: '4.3.3', readAs: null, confidence: null, photo: null },
            ],
            warnings: ['photo_skipped'],
          },
        },
      }),
    ],
    'draft.accept': { ok: true },
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const card = within(list).getByRole('article');
  expect(within(card).getByText('Read 1 of 3 answers on Practice 4.3; check 2 by hand')).toBeInTheDocument();
  expect(within(card).queryByText(/submissionId/)).toBeNull();
  expect(within(card).getByText('A photo was skipped')).toBeInTheDocument();
  const rows = within(within(card).getByRole('table', { name: 'Answers read from photos' })).getAllByRole('row');
  expect(rows.map((r) => r.textContent)).toEqual([
    'ProblemRead asSure?',
    '4.3.11/2Yes',
    '4.3.27/12Check by hand',
    '4.3.3—Check by hand',
  ]);
  // The model's confidence is never shown.
  expect(within(card).queryByText(/0\.55|55/)).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(within(card).getByRole('button', { name: /^Accept/ }));
  await waitFor(() => expect(calls).toContainEqual({ command: 'draft.accept', payload: { id: 'p1' } }));
});

test('inbox: a transcription shows its text and how many words were unclear (S336)', async () => {
  const body = 'The river was fast after the rain.\nWe saw a [?] heron on the bank.';
  const doc = (id: string, unclear: number) =>
    draft({
      id,
      featureKey: 'handwriting',
      promptVersion: 'handwriting@1',
      targetType: 'documents',
      payload: {
        op: 'create',
        data: {
          kind: 'transcription',
          title: `Transcription: Narration (photo ${id === 't1' ? 1 : 2})`,
          body,
          studentIds: ['eli'],
          courseId: 'm5',
          submissionId: 'sub1',
          attachmentId: 'f1',
        },
        meta: { unclear },
      },
    });
  signedInGuardian({ 'draft.list': [doc('t1', 1), doc('t2', 0)] });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const [one, clear] = within(list).getAllByRole('article');
  expect(within(one).getByText('Transcription: Narration (photo 1)')).toBeInTheDocument();
  expect(within(one).getByText('Unclear words: 1')).toBeInTheDocument();
  expect(within(one).getByText(/We saw a \[\?\] heron/)).toBeInTheDocument();
  expect(within(one).queryByText(/submissionId|attachmentId/)).toBeNull();
  expect(within(clear).queryByText(/Unclear words/)).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: a structure from a contents photo shows its outline with Hearth’s page ranges (S343)', async () => {
  const pack = {
    format: 'hearth-structure/1',
    review_status: 'unreviewed',
    book: { title: 'Sample Math 5', publisher: 'Example Press', isbn: null },
    nodes: [
      {
        kind: 'chapter',
        number: '1',
        title: 'Whole numbers',
        page_from: 1,
        page_to: 23,
        children: [
          { kind: 'section', number: '1.1', title: 'Place value', page_from: 2, page_to: 7 },
          { kind: 'problem_set', title: 'Review Problems', page_from: 20, page_to: 23 },
        ],
      },
      { kind: 'chapter', number: '2', title: 'Fractions', page_from: 24 },
    ],
  };
  const calls = signedInGuardian({
    'draft.list': [
      draft({
        id: 's1',
        featureKey: 'toc_to_structure',
        promptVersion: 'toc_to_structure@1',
        targetType: 'structure',
        targetId: 'tb1',
        payload: {
          op: 'import',
          data: { textbookId: 'tb1', pack, onlyIfEmpty: true },
          meta: {
            summary: 'Contents of Sample Math 5: 2 chapters, 1 section, 1 problem set',
            counts: { part: 0, chapter: 2, section: 1, problem_set: 1 },
            warnings: ['pages_out_of_order'],
          },
        },
      }),
    ],
    'draft.accept': { ok: true },
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const card = within(list).getByRole('article');
  expect(within(card).getByText('Contents of Sample Math 5: 2 chapters, 1 section, 1 problem set')).toBeInTheDocument();
  expect(within(card).queryByText(/textbookId|onlyIfEmpty/)).toBeNull();
  expect(within(card).getByText('Check pages')).toBeInTheDocument();
  expect(within(card).getByText('Contents: 4 entries')).toBeInTheDocument();
  const outline = within(card).getByText('Contents: 4 entries').closest('details') as HTMLElement;
  const top = outline.querySelector(':scope > ul') as HTMLElement;
  const chapters = Array.from(top.children);
  expect(chapters).toHaveLength(2);
  expect(chapters[0].firstChild?.textContent).toBe('1 Whole numbers · pp. 1–23');
  expect(Array.from(chapters[0].querySelectorAll('li')).map((li) => li.textContent)).toEqual([
    '1.1 Place value · pp. 2–7',
    'Review Problems · pp. 20–23',
  ]);
  expect(chapters[1].textContent).toBe('2 Fractions · p. 24');
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(within(card).getByRole('button', { name: /^Accept/ }));
  await waitFor(() => expect(calls).toContainEqual({ command: 'draft.accept', payload: { id: 's1' } }));
});

test('inbox: a rhythm draft shows its name and blocks, and accepting saves it (S345)', async () => {
  const calls = signedInGuardian({
    'draft.list': [
      draft({
        id: 'r1',
        featureKey: 'rhythm_helper',
        promptVersion: 'rhythm_helper@1',
        targetType: 'rhythms',
        payload: {
          op: 'create',
          data: {
            name: 'Co-op day Wednesday',
            blocks: [
              { title: 'Co-op', categoryId: 'g', startTime: '09:00', durationMin: 180, lanes: ['together'] },
              { title: 'Math practice', categoryId: 'e', startTime: '09:30', durationMin: 30, lanes: ['eli'] },
            ],
          },
          meta: {
            summary: 'Co-op in the morning, quiet work after lunch.',
            weekday: 'Wednesday',
            blocks: [
              { start: '09:00', end: '12:00', title: 'Co-op', who: 'Together', fixed: true },
              { start: '09:30', end: '10:00', title: 'Math practice', who: 'Eli' },
            ],
            warnings: ['rhythm_overlap'],
          },
        },
      }),
    ],
    'draft.accept': { ok: true },
  });
  const { container } = renderAt(<DraftsInbox names={names} />);
  const list = await screen.findByRole('list', { name: 'Drafts inbox' });
  const card = within(list).getByRole('article');
  expect(within(card).getByText('Co-op day Wednesday')).toBeInTheDocument();
  expect(within(card).getByText('Co-op in the morning, quiet work after lunch.')).toBeInTheDocument();
  expect(within(card).getByText('Check overlaps')).toBeInTheDocument();
  expect(within(card).queryByText(/categoryId|durationMin/)).toBeNull();
  const blocks = within(card).getByText('Blocks in this rhythm: 2').closest('details') as HTMLElement;
  expect(Array.from(blocks.querySelectorAll('li')).map((li) => li.textContent)).toEqual([
    '9:00–12:00 · Co-op · Together',
    '9:30–10:00 · Math practice · Eli',
  ]);
  expect(within(card).getByText(/Accepting saves it under Day rhythms/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(within(card).getByRole('button', { name: /^Accept/ }));
  await waitFor(() => expect(calls).toContainEqual({ command: 'draft.accept', payload: { id: 'r1' } }));
});

test('log: a speech engine call shows its audio, not tokens, and the CSV has the seconds (S346)', async () => {
  signedInGuardian({
    'ai.log': [
      {
        ...rows[0],
        id: 's1',
        featureKey: 'narration_transcription',
        dataClass: 'D2',
        providerId: 'speech:whisper.cpp',
        provider: 'whisper.cpp on this Hearth',
        local: true,
        model: 'ggml-base.en.bin',
        tokensIn: null,
        tokensOut: null,
        costCents: null,
        audioMs: 4435,
        outcome: 'ok',
      },
      { ...rows[1], id: 's2', featureKey: 'dictation', outcome: 'denied_no_speech' },
      { ...rows[1], id: 's3', featureKey: 'dictation', outcome: 'speech_failed' },
    ],
  });
  renderAt(<AiLog features={[{ key: 'narration_transcription', label: 'Narration transcription' }]} />);
  const table = await screen.findByRole('table', { name: 'AI log' });
  const [, heard, none, failed] = within(table).getAllByRole('row');
  expect(heard).toHaveTextContent('Local · whisper.cpp on this Hearth · ggml-base.en.bin');
  expect(heard).toHaveTextContent('4.4 s of audio');
  expect(none).toHaveTextContent("Refused: speech isn't set up");
  expect(failed).toHaveTextContent('Failed: speech engine');
  const download = screen.getByRole('button', { name: 'Download CSV' });
  await waitFor(() => expect(download).toBeEnabled());
  fireEvent.click(download);
  const csv = atob(vi.mocked(saveFile).mock.calls.at(-1)![0].dataBase64).split('\n');
  expect(csv[0]).toMatch(/Audio \(s\)$/);
  expect(csv[1]).toMatch(/,4\.4$/);
});

test('inbox: a draft heard by a speech engine says it was made on this Hearth (S346)', async () => {
  signedInGuardian({
    'draft.list': [draft({ providerId: 'speech:whisper.cpp', model: 'ggml-base.en.bin', promptVersion: null })],
  });
  renderAt(<DraftsInbox names={names} />);
  expect(
    await screen.findByText(/On this computer · whisper\.cpp on this Hearth · ggml-base\.en\.bin/),
  ).toBeInTheDocument();
});

test('inbox: a voice log says what each draft does, what was heard and what counts (S348)', async () => {
  const group = { groupId: 'g1', of: 3, summary: 'Voice log · Saturday, November 14' };
  const calls = signedInGuardian({
    'draft.list': [
      draft({
        id: 'v1',
        featureKey: 'voice_logging',
        targetType: 'schedule',
        targetId: 'b1',
        promptVersion: 'voice_logging@1',
        payload: {
          op: 'status',
          data: { blockId: 'b1', occurrenceStart: '2026-11-14T14:00:00Z', status: 'done' },
          meta: {
            ...group,
            part: 1,
            title: 'Math',
            planned: 45,
            said: 30,
            note: 'lengthDiffers',
            counts: true,
            heard: 'We did thirty minutes of fractions and an hour nature walk.',
            unclear: ['Baking'],
          },
        },
      }),
      draft({
        id: 'v2',
        featureKey: 'voice_logging',
        targetType: 'schedule',
        targetId: 'b1',
        promptVersion: 'voice_logging@1',
        payload: {
          op: 'move',
          data: {
            blockId: 'b1',
            occurrenceStart: '2026-11-14T14:00:00Z',
            newStart: '2026-11-14T14:00:00Z',
            newDuration: 30,
          },
          meta: {
            ...group,
            part: 2,
            title: 'Math',
            said: 30,
            planned: 45,
            lengthOnly: true,
            before: { title: 'Math', start: '2026-11-14T14:00:00Z' },
          },
        },
      }),
      draft({
        id: 'v3',
        featureKey: 'voice_logging',
        targetType: 'schedule',
        promptVersion: 'voice_logging@1',
        payload: {
          op: 'log',
          data: {
            title: 'Nature walk',
            categoryId: 'c1',
            startAt: '2026-11-14T18:00:00Z',
            durationMin: 60,
            together: true,
          },
          meta: {
            ...group,
            part: 3,
            title: 'Nature walk',
            minutes: 60,
            counts: false,
            startIsPlaceholder: true,
            warnings: ['minutes_not_heard'],
          },
        },
      }),
    ],
    'draft.accept': { ok: true },
  });
  const { container } = renderAt(<DraftsInbox names={{ ...names, features: { voice_logging: 'Voice logging' } }} />);
  expect(await screen.findByText('Voice log · Saturday, November 14')).toBeInTheDocument();
  expect(screen.getByText('Mark done: Math')).toBeInTheDocument();
  expect(screen.getByText('You said 30 min; the plan had 45.')).toBeInTheDocument();
  expect(screen.getByText('Change Math to 30 min, as you said')).toBeInTheDocument();
  expect(screen.getByText('Log as done: Nature walk · 60 min')).toBeInTheDocument();
  expect(
    screen.getByText('You said: “We did thirty minutes of fractions and an hour nature walk.”'),
  ).toBeInTheDocument();
  expect(screen.getByText("Hearth couldn't tell how long these took: Baking. Add them by hand.")).toBeInTheDocument();
  expect(screen.getAllByText('Counts toward attendance')).toHaveLength(1);
  expect(screen.getByText('Time is a placeholder')).toBeInTheDocument();
  expect(screen.getByText('Check minutes')).toBeInTheDocument();
  // The heard words show once, on the group's first draft.
  expect(screen.getAllByText(/You said: “/)).toHaveLength(1);
  fireEvent.click(screen.getAllByRole('button', { name: 'Accept: Voice logging' })[0]);
  await waitFor(() => expect(calls.some((c) => c.command === 'draft.accept')).toBe(true));
  expect(await axeViolations(container)).toEqual([]);
});

test('inbox: accepting a logged voice draft offers Undo, which deletes the done block it added', async () => {
  const log = draft({
    id: 'v3',
    featureKey: 'voice_logging',
    targetType: 'schedule',
    promptVersion: 'voice_logging@1',
    payload: {
      op: 'log',
      data: {
        title: 'Nature walk',
        categoryId: 'c1',
        startAt: '2026-11-14T18:00:00Z',
        durationMin: 60,
        together: true,
      },
      meta: { title: 'Nature walk', minutes: 60 },
    },
  });
  const calls = signedInGuardian({
    'draft.list': (p: { status: string }) => (p.status === 'pending' ? [log] : []),
    'draft.accept': { draft: { ...log, status: 'accepted' }, result: { id: 'blk9', title: 'Nature walk' } },
    'schedule.deleteBlock': { ok: true },
  });
  renderAt(<DraftsInbox names={{ ...names, features: { voice_logging: 'Voice logging' } }} />);
  fireEvent.click(await screen.findByRole('button', { name: 'Accept: Voice logging' }));
  expect(await screen.findByText('Accepted.')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'schedule.deleteBlock')?.payload).toEqual({ id: 'blk9', undo: true }),
  );
});

test('inbox: accepting a draft that adds no block offers no Undo', async () => {
  signedInGuardian({
    'draft.list': (p: { status: string }) => (p.status === 'pending' ? [draft({})] : []),
    'draft.accept': { draft: { ...draft({}), status: 'accepted' }, result: { id: 'l1' } },
  });
  renderAt(<DraftsInbox names={names} />);
  fireEvent.click(await screen.findByRole('button', { name: /^Accept:/ }));
  expect(await screen.findByText('Accepted.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Undo' })).not.toBeInTheDocument();
});

test('inbox: accepting a schedule create draft offers Undo, which deletes the block it added', async () => {
  const add = draft({
    id: 'p4',
    source: 'plugin',
    pluginId: 'co-op',
    targetType: 'schedule',
    payload: { op: 'create', data: { title: 'Co-op art' } },
  });
  const calls = signedInGuardian({
    'draft.list': (p: { status: string }) => (p.status === 'pending' ? [add] : []),
    'draft.accept': { draft: { ...add, status: 'accepted' }, result: { id: 'blk4', title: 'Co-op art' } },
    'schedule.deleteBlock': { ok: true },
  });
  renderAt(<DraftsInbox names={names} />);
  fireEvent.click(await screen.findByRole('button', { name: /^Accept:/ }));
  expect(await screen.findByText('Accepted.')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'schedule.deleteBlock')?.payload).toEqual({ id: 'blk4', undo: true }),
  );
});

test('inbox: accepting a plan offers Undo, which runs its undo steps; unknown commands are ignored', async () => {
  const plan = draft({ id: 'p5', targetType: 'schedule', payload: { op: 'batch', data: { changes: [] } } });
  const calls = signedInGuardian({
    'draft.list': (p: { status: string }) => (p.status === 'pending' ? [plan] : []),
    'draft.accept': {
      draft: { ...plan, status: 'accepted' },
      result: {
        results: [{}],
        undo: [
          { command: 'household.delete', data: {} },
          { command: 'schedule.deleteBlock', data: { id: 'blk5' } },
        ],
      },
    },
    'schedule.deleteBlock': { ok: true },
  });
  renderAt(<DraftsInbox names={names} />);
  fireEvent.click(await screen.findByRole('button', { name: /^Accept:/ }));
  expect(await screen.findByText('Accepted.')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
  await waitFor(() => expect(calls.find((c) => c.command === 'schedule.deleteBlock')?.payload).toEqual({ id: 'blk5' }));
  expect(calls.some((c) => c.command === 'household.delete')).toBe(false);
});

test('inbox: dates have passed only when meta.staleAfter is before today', () => {
  expect(datesPassed({ staleAfter: '2026-11-16' }, '2026-11-17')).toBe(true);
  expect(datesPassed({ staleAfter: '2026-11-17' }, '2026-11-17')).toBe(false);
  expect(datesPassed({ staleAfter: '2026-11-18' }, '2026-11-17')).toBe(false);
  expect(datesPassed({}, '2026-11-17')).toBe(false);
  expect(datesPassed({ staleAfter: 'soon' }, '2026-11-17')).toBe(false);
  expect(datesPassed({ staleAfter: 20261116 }, '2026-11-17')).toBe(false);
});

test('inbox: a catch-up draft whose start Monday is past says the dates have passed (household date)', async () => {
  // 03:00 UTC on Nov 18 is still Nov 17 in the household's Chicago time zone.
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(new Date('2026-11-18T03:00:00Z'));
  try {
    const work = (id: string, staleAfter?: string) =>
      draft({
        id,
        featureKey: 'catch_up_plan',
        targetType: 'assignments',
        promptVersion: 'catch_up_plan@1',
        payload: {
          op: 'generate',
          data: { textbookId: 'tb1', nodeIds: ['n1'] },
          meta: { summary: `Catch-up work ${id}`, ...(staleAfter ? { staleAfter } : {}) },
        },
      });
    const calls = signedInGuardian({
      'household.get': { timezone: 'America/Chicago' },
      'draft.list': [work('a', '2026-11-16'), work('b', '2026-11-17'), work('c', '2026-11-18'), work('d')],
    });
    const { container } = renderAt(<DraftsInbox names={names} />);
    const list = await screen.findByRole('list', { name: 'Drafts inbox' });
    const [before, equal, after, missing] = within(list).getAllByRole('article');
    // Together, so the household's zone has loaded (in UTC it is already Nov 18, and "b" would be stale).
    await waitFor(() => {
      expect(within(before).getByText('Dates have passed')).toBeInTheDocument();
      expect(within(equal).queryByText('Dates have passed')).toBeNull();
      expect(within(after).queryByText('Dates have passed')).toBeNull();
      expect(within(missing).queryByText('Dates have passed')).toBeNull();
    });
    expect(calls.some((c) => c.command === 'household.get')).toBe(true);
    expect(await axeViolations(container)).toEqual([]);
  } finally {
    vi.useRealTimers();
  }
});
