import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { TaskEvidence } from './TaskEvidence';
import type { Task } from './types';

afterEach(() => vi.unstubAllGlobals());

const task: Task = {
  id: 't1',
  requirementId: 'US-TX:tx-withdrawal-letter',
  studentId: 'eli',
  dueOn: null,
  status: 'open',
  evidenceJson: '[]',
  completedAt: null,
};

test('attach proof of delivery, then mark the task done with it as evidence', async () => {
  let files: { id: string; mime: string; originalName: string }[] = [];
  const calls = signedInGuardian({
    'attachment.list': () => files,
    'compliance.completeTask': { ...task, status: 'done' },
  });
  const fetchMock = vi.fn().mockImplementation(async () => {
    files = [{ id: 'f1', mime: 'application/pdf', originalName: 'receipt.pdf' }];
    return new Response(JSON.stringify(files[0]), { status: 200 });
  });
  vi.stubGlobal('fetch', fetchMock);
  const { container } = renderAt(<TaskEvidence task={task} label="Eli" />);
  const input = await screen.findByLabelText(/Attach proof/);
  fireEvent.change(input, { target: { files: [new File(['%PDF'], 'receipt.pdf', { type: 'application/pdf' })] } });
  expect(await screen.findByRole('link', { name: 'receipt.pdf' })).toHaveAttribute('href', '/api/attachment/f1');
  const form = fetchMock.mock.calls[0][1].body as FormData;
  expect([form.get('ownerType'), form.get('ownerId')]).toEqual(['compliance_task', 't1']);
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(screen.getByRole('button', { name: 'Mark done for Eli' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'compliance.completeTask')?.payload).toEqual({
      id: 't1',
      evidence: [{ attachmentId: 'f1', name: 'receipt.pdf' }],
    }),
  );
});

test('a done task shows its evidence and no actions', async () => {
  signedInGuardian({ 'attachment.list': [{ id: 'f1', mime: 'image/jpeg', originalName: 'receipt.jpg' }] });
  renderAt(<TaskEvidence task={{ ...task, status: 'done' }} label="June" />);
  expect(await screen.findByRole('link', { name: 'receipt.jpg' })).toBeInTheDocument();
  expect(screen.getByText('done')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /Mark/ })).not.toBeInTheDocument();
});
