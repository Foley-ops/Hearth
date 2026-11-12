import { fireEvent, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, mockApi, renderAt } from '../../test/render';
import { ageFrom, StudentsSettings } from './StudentsSettings';

test('ageFrom handles birthdays', () => {
  const today = new Date(2026, 10, 12);
  expect(ageFrom('2015-11-12', today)).toBe(11);
  expect(ageFrom('2015-11-13', today)).toBe(10);
  expect(ageFrom('nope', today)).toBeNull();
});

test('adds a student and shows the computed age', async () => {
  const students = [...fixtures.students];
  const calls = mockApi({
    'student.list': () => students,
    'student.create': (p: { displayName: string }) => {
      const s = { ...fixtures.students[0], id: 'ada', displayName: p.displayName, age: 8 };
      students.push(s);
      return s;
    },
  });
  const { container } = renderAt(<StudentsSettings />);
  expect(await screen.findByText('Eli')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(screen.getByRole('button', { name: 'Add a student' }));
  const dialog = screen.getByRole('dialog', { name: 'Add a student' });
  fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: 'Ada' } });
  const year = new Date().getFullYear() - 8;
  fireEvent.change(within(dialog).getByLabelText('Birthdate'), {
    target: { value: `${year}-01-01` },
  });
  expect(within(dialog).getByText('Age 8')).toBeInTheDocument();
  fireEvent.click(within(dialog).getByRole('button', { name: 'plum' }));
  fireEvent.click(within(dialog).getByLabelText('Can see grades'));
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  expect(await screen.findByText('Ada')).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'student.create')?.payload).toMatchObject({
    displayName: 'Ada',
    birthdate: `${year}-01-01`,
    color: 'plum',
    canSeeGrades: false,
  });
});

test('sets a PIN', async () => {
  const calls = mockApi({ 'student.list': fixtures.students, 'student.setPin': { ok: true } });
  renderAt(<StudentsSettings />);
  fireEvent.click((await screen.findAllByRole('button', { name: 'Change PIN' }))[1]);
  fireEvent.change(screen.getByLabelText('PIN'), { target: { value: '24a68' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save PIN' }));
  await screen.findByText("June's PIN is saved.");
  expect(calls.find((c) => c.command === 'student.setPin')?.payload).toEqual({
    id: 'june',
    pin: '2468',
  });
});
