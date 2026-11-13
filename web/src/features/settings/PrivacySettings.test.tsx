import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { PrivacySettings } from './PrivacySettings';

test('consent records, and deleting needs the household name typed', async () => {
  const calls = signedInGuardian({
    'privacy.consents': [
      {
        id: 'c1',
        kind: 'student_account',
        version: '2026-11',
        subjectId: 'eli',
        grantedBy: 'u1',
        grantedAt: '2026-11-12T10:00:00Z',
        detailJson: '{}',
      },
      {
        id: 'c2',
        kind: 'account',
        version: '2026-11',
        subjectId: null,
        grantedBy: 'u1',
        grantedAt: '2026-11-01T10:00:00Z',
        detailJson: '{}',
      },
    ],
    'privacy.deleteHousehold': { rows: {}, files: 0 },
  });
  const { container } = renderRoutes(
    [
      { path: '/settings/privacy', element: <PrivacySettings /> },
      { path: '/login', element: <h1>Login</h1> },
    ],
    '/settings/privacy',
  );
  expect(await screen.findByText('Created a student account for your child')).toBeInTheDocument();
  expect(screen.getByText('Created the household account (privacy notice)')).toBeInTheDocument();
  const del = screen.getByRole('button', { name: 'Delete everything' });
  expect(del).toBeDisabled();
  const field = await screen.findByLabelText('Type “Demo Homeschool” to confirm');
  fireEvent.change(field, { target: { value: 'Demo' } });
  expect(del).toBeDisabled();
  fireEvent.change(field, { target: { value: 'Demo Homeschool' } });
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.click(del);
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'privacy.deleteHousehold', payload: { confirm: 'Demo Homeschool' } }),
  );
  expect(await screen.findByRole('heading', { name: 'Login' })).toBeInTheDocument();
});
