import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, renderAt, signedInGuardian } from '../../test/render';
import { QuickCapture } from './QuickCapture';

afterEach(() => vi.unstubAllGlobals());

const png = Uint8Array.from(
  atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='),
  (c) => c.charCodeAt(0),
);

function setup() {
  return signedInGuardian({
    'student.list': fixtures.students,
    'subject.list': [{ id: 'sci', name: 'Science' }],
    'note.create': { id: 'n1' },
    'portfolio.star': { id: 'p1' },
  });
}

test('a note with a photo for June, starred to the portfolio', async () => {
  const calls = setup();
  const fetchMock = vi.fn().mockResolvedValue(new Response(JSON.stringify({ id: 'f1' }), { status: 200 }));
  vi.stubGlobal('fetch', fetchMock);
  const onClose = vi.fn();
  const { baseElement } = renderAt(<QuickCapture open onClose={onClose} />);
  fireEvent.click(await screen.findByLabelText('June'));
  fireEvent.change(screen.getByLabelText('Subject'), { target: { value: 'sci' } });
  fireEvent.change(screen.getByLabelText('Note'), { target: { value: 'Built a bird feeder' } });
  fireEvent.change(screen.getByLabelText('Add a photo'), {
    target: { files: [new File([png], 'feeder.png', { type: 'image/png' })] },
  });
  expect(screen.getByText('Photo: feeder.png')).toBeInTheDocument();
  expect(screen.getByLabelText('Save to the portfolio')).toBeChecked();
  expect(await axeViolations(baseElement)).toEqual([]);
  fireEvent.click(screen.getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(onClose).toHaveBeenCalled());
  expect(calls.find((c) => c.command === 'note.create')?.payload).toEqual({
    studentId: 'june',
    body: 'Built a bird feeder',
    subjectId: 'sci',
  });
  const form = fetchMock.mock.calls[0][1].body as FormData;
  expect([form.get('ownerType'), form.get('ownerId')]).toEqual(['note', 'n1']);
  expect(calls.find((c) => c.command === 'portfolio.star')?.payload).toEqual({
    studentId: 'june',
    sourceType: 'attachment',
    sourceId: 'f1',
    subjectId: 'sci',
    caption: 'Built a bird feeder',
  });
});

test('a plain note, not starred', async () => {
  const calls = setup();
  renderAt(<QuickCapture open onClose={() => {}} />);
  fireEvent.change(await screen.findByLabelText('Note'), { target: { value: 'Long walk; named six trees' } });
  fireEvent.click(screen.getByLabelText('Save to the portfolio'));
  fireEvent.click(screen.getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'note.create')).toBe(true));
  expect(calls.find((c) => c.command === 'note.create')?.payload).toEqual({
    studentId: 'eli',
    body: 'Long walk; named six trees',
  });
  expect(calls.some((c) => c.command === 'portfolio.star')).toBe(false);
});
