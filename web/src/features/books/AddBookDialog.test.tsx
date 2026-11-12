import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, mockApi, renderAt } from '../../test/render';
import { AddBookDialog } from './AddBookDialog';

test('ISBN lookup fills the form and adds a textbook; the scan button hides without BarcodeDetector', async () => {
  const onClose = vi.fn();
  const calls = mockApi({
    'student.list': fixtures.students,
    'course.list': [{ id: 'm5', title: 'Math 5', studentIds: ['eli'] }],
    'book.lookupIsbn': {
      found: true,
      book: { title: 'Prealgebra', authors: 'Richard Rusczyk', publisher: 'AoPS Inc.', pages: 704 },
    },
    'textbook.add': {},
  });
  renderAt(<AddBookDialog kind="textbook" courseId="m5" onClose={onClose} />);
  const dialog = screen.getByRole('dialog', { name: 'Add a book' });
  expect(within(dialog).queryByRole('button', { name: 'Scan barcode' })).not.toBeInTheDocument();
  fireEvent.change(within(dialog).getByLabelText('ISBN'), { target: { value: '978-1-934124-21-5' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Look up' }));
  await waitFor(() => expect(within(dialog).getByLabelText('Title')).toHaveValue('Prealgebra'));
  expect(within(dialog).getByLabelText('Pages')).toHaveValue(704);
  fireEvent.change(within(dialog).getByLabelText('Companions'), {
    target: { value: 'Prealgebra Solutions Manual (owned)' },
  });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Add textbook' }));
  await waitFor(() => expect(onClose).toHaveBeenCalled());
  expect(calls.find((c) => c.command === 'textbook.add')?.payload).toMatchObject({
    book: { title: 'Prealgebra', isbn: '978-1-934124-21-5', pages: 704, kind: 'textbook' },
    studentId: 'eli',
    courseId: 'm5',
    status: 'in_use',
    companions: ['Prealgebra Solutions Manual (owned)'],
  });
  expect(await axeViolations(document.body)).toEqual([]);
});

test('lookup miss falls back to manual entry; a reading book starts the log', async () => {
  const onClose = vi.fn();
  const calls = mockApi({
    'student.list': fixtures.students,
    'course.list': [],
    'book.lookupIsbn': { found: false, book: null },
    'book.create': { id: 'b9' },
    'reading.start': {},
  });
  renderAt(<AddBookDialog kind="reading" onClose={onClose} />);
  const dialog = screen.getByRole('dialog', { name: 'Add a book' });
  fireEvent.change(within(dialog).getByLabelText('ISBN'), { target: { value: '9780306406157' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Look up' }));
  expect(await within(dialog).findByText(/Not found/)).toBeInTheDocument();
  fireEvent.change(within(dialog).getByLabelText('Title'), { target: { value: 'Heidi' } });
  await within(dialog).findByRole('option', { name: 'June' });
  fireEvent.change(within(dialog).getByLabelText('Student'), { target: { value: 'june' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Add to reading log' }));
  await waitFor(() => expect(onClose).toHaveBeenCalled());
  expect(calls.find((c) => c.command === 'reading.start')?.payload).toMatchObject({ studentId: 'june', bookId: 'b9' });
});
