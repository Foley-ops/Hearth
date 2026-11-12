import { render, screen } from '@testing-library/react';
import { expect, test } from 'vitest';
import App from './App';
import { axeViolations } from './test/axe';

test('renders Hearth', async () => {
  const { container } = render(<App />);
  expect(screen.getByRole('heading', { name: 'Hearth' })).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
