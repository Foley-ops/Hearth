import { useMutation, useQuery, useQueryClient, type UseQueryOptions } from '@tanstack/react-query';
import { call, type ApiError } from './call';
import { todayIn } from '../lib/time';

/** Read a command's result, cached by command + payload. */
export function useCommand<T>(
  command: string,
  payload: unknown = {},
  options: Omit<UseQueryOptions<T, ApiError>, 'queryKey' | 'queryFn'> = {},
) {
  return useQuery<T, ApiError>({
    queryKey: [command, payload],
    queryFn: () => call<T>(command, payload),
    ...options,
  });
}

/**
 * Run a mutating command. On success, cached queries whose command starts with any of
 * `invalidate` (e.g. ['schedule.', 'today.']) are refetched.
 */
export function useMutationCommand<TResult = unknown, TPayload = unknown>(command: string, invalidate: string[] = []) {
  const qc = useQueryClient();
  return useMutation<TResult, ApiError, TPayload>({
    mutationFn: (payload: TPayload) => call<TResult>(command, payload),
    onSuccess: () =>
      qc.invalidateQueries({
        predicate: (q) =>
          typeof q.queryKey[0] === 'string' && invalidate.some((p) => (q.queryKey[0] as string).startsWith(p)),
      }),
  });
}

/**
 * Today's date in the household's time zone (YYYY-MM-DD), for date fields that default to today.
 * Until the household loads, the browser's own zone (never UTC, which is tomorrow by evening in the
 * Americas).
 */
export function useHouseholdToday(): string {
  const household = useCommand<{ timezone: string }>('household.get', {}, { staleTime: 300_000 });
  return todayIn(household.data?.timezone ?? Intl.DateTimeFormat().resolvedOptions().timeZone);
}
