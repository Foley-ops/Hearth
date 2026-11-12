import { useMutation, useQuery, useQueryClient, type UseQueryOptions } from '@tanstack/react-query';
import { call, type ApiError } from './call';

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
export function useMutationCommand<TResult = unknown, TPayload = unknown>(
  command: string,
  invalidate: string[] = [],
) {
  const qc = useQueryClient();
  return useMutation<TResult, ApiError, TPayload>({
    mutationFn: (payload: TPayload) => call<TResult>(command, payload),
    onSuccess: () =>
      qc.invalidateQueries({
        predicate: (q) =>
          typeof q.queryKey[0] === 'string' &&
          invalidate.some((p) => (q.queryKey[0] as string).startsWith(p)),
      }),
  });
}
