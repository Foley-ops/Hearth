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

const SUBJECTS = [
  { id: 'math', householdId: 'h', name: 'Mathematics', complianceSubjectsJson: '["mathematics"]', area: null },
  {
    id: 'hist',
    householdId: 'h',
    name: 'History & civics',
    complianceSubjectsJson: '["good_citizenship"]',
    area: 'social_studies',
  },
];

test("sets a subject's area", async () => {
  const calls = mockApi({
    'course.list': [],
    'subject.list': SUBJECTS,
    'subject.update': { ...SUBJECTS[0], area: 'mathematics' },
  });
  const { container } = renderAt(<CoursesSettings />);
  const card = (await screen.findByRole('heading', { name: 'Subjects' })).closest('section')!;
  expect(card).toHaveTextContent('Areas group your courses on Progress → Subject balance and on the transcript.');
  const math = await within(card).findByRole('combobox', { name: 'Area for Mathematics' });
  const hist = within(card).getByRole('combobox', { name: 'Area for History & civics' });
  expect(math).toHaveValue('');
  expect(hist).toHaveValue('social_studies');
  expect(within(card).getByText('good citizenship')).toBeInTheDocument();
  // The ten areas in order, after "No area".
  expect(
    within(math)
      .getAllByRole('option')
      .map((o) => o.textContent),
  ).toEqual([
    'No area',
    'English',
    'Math',
    'Science',
    'Social studies & history',
    'World language',
    'Computer science',
    'Arts',
    'PE & health',
    'Electives',
    'Other',
  ]);
  fireEvent.change(math, { target: { value: 'mathematics' } });
  await waitFor(() => expect(calls.some((c) => c.command === 'subject.update')).toBe(true));
  expect(calls.find((c) => c.command === 'subject.update')?.payload).toEqual({
    id: 'math',
    name: 'Mathematics',
    complianceSubjects: ['mathematics'],
    area: 'mathematics',
  });
  expect(math).toHaveValue('mathematics');
  // Back to "No area" clears it.
  fireEvent.change(hist, { target: { value: '' } });
  await waitFor(() => expect(calls.filter((c) => c.command === 'subject.update')).toHaveLength(2));
  expect(calls.filter((c) => c.command === 'subject.update')[1]?.payload).toEqual({
    id: 'hist',
    name: 'History & civics',
    complianceSubjects: ['good_citizenship'],
    area: null,
  });
  expect(await axeViolations(container)).toEqual([]);
});

test('a new subject starts with no area', async () => {
  const calls = mockApi({
    'course.list': [],
    'subject.list': SUBJECTS,
    'student.list': fixtures.students,
    'textbook.list': [],
    'subject.create': { id: 'latin', householdId: 'h', name: 'Latin', complianceSubjectsJson: '[]', area: null },
    'course.create': { id: 'c1' },
  });
  renderAt(<CoursesSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'New course' }));
  const dialog = screen.getByRole('dialog', { name: 'New course' });
  fireEvent.change(within(dialog).getByLabelText('Course title'), { target: { value: 'Latin 1' } });
  await within(dialog).findByRole('option', { name: 'Mathematics' });
  expect(within(dialog).queryByLabelText('Area')).toBeNull();
  fireEvent.change(within(dialog).getByLabelText('Subject'), { target: { value: '__new' } });
  fireEvent.change(within(dialog).getByLabelText('New subject name'), { target: { value: 'Latin' } });
  const area = within(dialog).getByLabelText('Area');
  expect(area).toHaveValue('');
  const selected = within(area)
    .getAllByRole('option')
    .filter((o) => (o as HTMLOptionElement).selected);
  expect(selected.map((o) => o.textContent)).toEqual(['No area']);
  fireEvent.change(within(dialog).getByLabelText('Weight 3 (%)'), { target: { value: '30' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'course.create')).toBe(true));
  expect(calls.find((c) => c.command === 'subject.create')?.payload).toEqual({ name: 'Latin', area: null });
  expect(calls.find((c) => c.command === 'course.create')?.payload).toMatchObject({ subjectId: 'latin' });
});

test('a new subject takes the area the guardian picks', async () => {
  const calls = mockApi({
    'course.list': [],
    'subject.list': [],
    'student.list': fixtures.students,
    'textbook.list': [],
    'subject.create': { id: 'latin', householdId: 'h', name: 'Latin', complianceSubjectsJson: '[]', area: null },
    'course.create': { id: 'c1' },
  });
  renderAt(<CoursesSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'New course' }));
  const dialog = screen.getByRole('dialog', { name: 'New course' });
  fireEvent.change(within(dialog).getByLabelText('Course title'), { target: { value: 'Latin 1' } });
  fireEvent.change(within(dialog).getByLabelText('Subject'), { target: { value: '__new' } });
  fireEvent.change(within(dialog).getByLabelText('New subject name'), { target: { value: 'Latin' } });
  fireEvent.change(within(dialog).getByLabelText('Area'), { target: { value: 'world_language' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'course.create')).toBe(true));
  expect(calls.find((c) => c.command === 'subject.create')?.payload).toEqual({ name: 'Latin', area: 'world_language' });
});
