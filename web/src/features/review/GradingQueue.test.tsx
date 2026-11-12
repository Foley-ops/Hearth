import { screen } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { fixtures, mockApi, renderAt } from '../../test/render';
import { GradingQueue } from './GradingQueue';

test('lists submissions to grade with links to review', async () => {
  const calls = mockApi({
    'student.list': fixtures.students,
    'submission.list': [
      {
        id: 's1',
        assignmentId: 'a1',
        assignmentTitle: 'Book report outline',
        courseTitle: 'Language Arts 5',
        studentId: 'eli',
        submittedAt: '2026-11-12T14:42:00Z',
        status: 'submitted',
        needsReview: 2,
      },
    ],
  });
  const { container } = renderAt(<GradingQueue />);
  expect(await screen.findByText('Book report outline')).toBeInTheDocument();
  expect(screen.getByText('2 to check')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Grade Book report outline' })).toHaveAttribute('href', '/review/s1');
  expect(calls.find((c) => c.command === 'submission.list')?.payload).toEqual({ status: 'submitted' });
  expect(await axeViolations(container)).toEqual([]);
});

test('empty queue says all caught up', async () => {
  mockApi({ 'student.list': [], 'submission.list': [] });
  renderAt(<GradingQueue studentId="eli" />);
  expect(await screen.findByText('All caught up.')).toBeInTheDocument();
});
