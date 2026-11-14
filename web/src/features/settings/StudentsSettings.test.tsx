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

test('each child’s display and Hear it button (S355)', async () => {
  const prefs: Record<string, { display: string; showReadAloud: boolean }> = {
    eli: { display: 'standard', showReadAloud: false },
    june: { display: 'standard', showReadAloud: true },
  };
  const calls = mockApi({
    'student.list': fixtures.students,
    'a11y.getStudent': (p: { studentId: string }) => ({
      prefs: { ...prefs[p.studentId], voiceTyping: false, translateTo: null },
    }),
    'a11y.setStudent': (p: { studentId: string; display?: string; showReadAloud?: boolean }) => {
      const { studentId, ...patch } = p;
      prefs[studentId] = { ...prefs[studentId], ...patch };
      return { prefs: { ...prefs[studentId], voiceTyping: false, translateTo: null } };
    },
  });
  const { container } = renderAt(<StudentsSettings />);
  const card = (await screen.findByRole('heading', { name: 'Reading options' })).closest('section, div.card, article')!;
  const eli = await within(card as HTMLElement).findByRole('group', { name: 'Display for Eli' });
  fireEvent.click(within(eli).getByRole('button', { name: 'Easier to read' }));
  const juneHear = within(card as HTMLElement).getByRole('checkbox', { name: 'Show Hear it for June' });
  expect(juneHear).toBeChecked();
  fireEvent.click(juneHear);
  await screen.findByRole('group', { name: 'Display for Eli' });
  expect(await within(eli).findByRole('button', { name: 'Easier to read' })).toHaveAttribute('aria-pressed', 'true');
  expect(calls.filter((c) => c.command === 'a11y.setStudent').map((c) => c.payload)).toEqual([
    { studentId: 'eli', display: 'easier' },
    { studentId: 'june', showReadAloud: false },
  ]);
  expect(await axeViolations(container)).toEqual([]);
});
