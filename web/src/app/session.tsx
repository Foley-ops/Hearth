import { useQueryClient } from '@tanstack/react-query';
import { useCommand } from '../api/hooks';
import type { AuthStatus } from '../api/types';

/** Current sign-in state (`auth.status`), shared by every shell. */
export function useSession() {
  return useCommand<AuthStatus>('auth.status', {}, { staleTime: 60_000 });
}

export function useRefreshSession() {
  const qc = useQueryClient();
  return () => qc.invalidateQueries();
}
