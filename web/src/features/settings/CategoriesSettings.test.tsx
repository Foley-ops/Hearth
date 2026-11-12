import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt } from '../../test/render';
import { CategoriesSettings, type Category } from './CategoriesSettings';

const life: Category = {
  id: 'c-life',
  key: 'life',
  label: 'Life skills & outdoor',
  kind: 'life',
  studentId: null,
  colorBg: '#DDF0E4',
  colorFg: '#1C5432',
  complianceSubjectsJson: '[]',
};

test('maps a category to compliance subjects', async () => {
  const calls = mockApi({ 'category.list': [life], 'category.update': life });
  const { container } = renderAt(<CategoriesSettings />);
  expect(await screen.findByText('Life skills & outdoor')).toBeInTheDocument();
  expect(screen.getByText('Not counted toward any compliance subject')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(screen.getByRole('button', { name: 'Edit Life skills & outdoor' }));
  fireEvent.change(screen.getByLabelText('Counts toward subjects'), {
    target: { value: 'physical_education, health' },
  });
  fireEvent.click(screen.getByRole('button', { name: 'Save' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'category.update')?.payload).toMatchObject({
      id: 'c-life',
      complianceSubjects: ['physical_education', 'health'],
    }),
  );
});
