import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, mockApi, renderAt } from '../../test/render';
import { CoursesSettings } from './CoursesSettings';

test('creates a weighted course; weights must add to 100', async () => {
  const calls = mockApi({
    'course.list': [],
    'subject.list': [{ id: 'math', name: 'Mathematics' }],
    'student.list': fixtures.students,
    'textbook.list': [],
    'course.create': { id: 'c1' },
  });
  const { container } = renderAt(<CoursesSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'New course' }));
  const dialog = screen.getByRole('dialog', { name: 'New course' });
  fireEvent.change(within(dialog).getByLabelText('Course title'), { target: { value: 'Math 5' } });
  await within(dialog).findByRole('option', { name: 'Mathematics' });
  fireEvent.change(within(dialog).getByLabelText('Subject'), { target: { value: 'math' } });
  fireEvent.change(within(dialog).getByLabelText('Weight 3 (%)'), { target: { value: '20' } });
  expect(within(dialog).getByRole('alert')).toHaveTextContent('Weights must add up to 100 (now 90)');
  expect(within(dialog).getByRole('button', { name: 'Save' })).toBeDisabled();
  fireEvent.change(within(dialog).getByLabelText('Weight 3 (%)'), { target: { value: '30' } });
  fireEvent.click(await within(dialog).findByLabelText('Eli'));
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'course.create')).toBe(true));
  expect(calls.find((c) => c.command === 'course.create')?.payload).toEqual({
    title: 'Math 5',
    subjectId: 'math',
    gradeBand: null,
    gradingScheme: 'weighted',
    weights: { Test: 40, Practice: 30, Project: 30 },
    textbookId: null,
    studentIds: ['eli'],
  });
  expect(await axeViolations(container)).toEqual([]);
});
