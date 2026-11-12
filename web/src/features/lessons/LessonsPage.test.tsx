import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import type { LessonView } from '../gradebook/types';
import { LessonsPage } from './LessonsPage';

const lesson = (id: string, title: string, status: string, courseId = 'm5'): LessonView => ({
  id,
  title,
  status,
  unitId: 'u1',
  unitTitle: 'Fractions',
  courseId,
  courseTitle: courseId === 'm5' ? 'Math 5' : 'Science 5',
  studentId: 'eli',
  position: 1,
  estMinutes: 30,
});

test('board columns, course filter and moving a lesson', async () => {
  const lessons = [
    lesson('l1', '4.1 Equivalent fractions', 'done'),
    lesson('l2', '4.2 Comparing', 'planned'),
    lesson('s1', 'Levers', 'planned', 'sci'),
  ];
  const calls = signedInGuardian({
    'course.list': [
      { id: 'm5', title: 'Math 5' },
      { id: 'sci', title: 'Science 5' },
    ],
    'lesson.board': (p: { courseId: string | null }) => {
      const ls = lessons.filter((l) => !p.courseId || l.courseId === p.courseId);
      return {
        todo: ls.filter((l) => l.status === 'planned'),
        inProgress: ls.filter((l) => l.status === 'in_progress'),
        done: ls.filter((l) => l.status === 'done'),
      };
    },
    'lesson.setStatus': (p: { id: string; status: string }) => {
      lessons.find((l) => l.id === p.id)!.status = p.status;
      return {};
    },
  });
  const { container } = renderAt(<LessonsPage />);
  const todo = await screen.findByRole('region', { name: 'To do' });
  expect(await within(todo).findByText('Levers')).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText('Course'), { target: { value: 'm5' } });
  await waitFor(() => expect(within(todo).queryByText('Levers')).not.toBeInTheDocument());
  await within(todo).findByText('4.2 Comparing');
  fireEvent.click(screen.getByRole('button', { name: 'Move 4.2 Comparing to In progress' }));
  const doing = screen.getByRole('region', { name: 'In progress' });
  expect(await within(doing).findByText('4.2 Comparing')).toBeInTheDocument();
  expect(calls.find((c) => c.command === 'lesson.setStatus')?.payload).toEqual({ id: 'l2', status: 'in_progress' });
  expect(await axeViolations(container)).toEqual([]);
});
