import { useQueryClient } from '@tanstack/react-query';
import { useCommand } from '../api/hooks';
import type { AuthStatus } from '../api/types';

const CODE_KEY = 'hearth.household';

/** Hosted mode: the household sign-in code from `?household=` (remembered on this device). */
export function householdCode(): string | undefined {
  const fromUrl = new URLSearchParams(window.location.search).get('household');
  try {
    if (fromUrl) localStorage.setItem(CODE_KEY, fromUrl);
    return fromUrl ?? localStorage.getItem(CODE_KEY) ?? undefined;
  } catch {
    return fromUrl ?? undefined;
  }
}

/** Current sign-in state (`auth.status`), shared by every shell. */
export function useSession() {
  const household = householdCode();
  return useCommand<AuthStatus>('auth.status', household ? { household } : {}, { staleTime: 60_000 });
}

export function useRefreshSession() {
  const qc = useQueryClient();
  return () => qc.invalidateQueries();
}
