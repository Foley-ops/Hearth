import {
  MutationCache,
  QueryCache,
  QueryClient,
  QueryClientProvider,
  type InvalidateOptions,
  type InvalidateQueryFilters,
  type Query,
  type QueryFilters,
  type QueryKey,
} from '@tanstack/react-query';
import { Component, useEffect, useState, type ReactNode } from 'react';
import { ApiError } from '../api/call';
import { Button, ToastProvider, useToast } from '../components';
import { t } from '../i18n';

type Listener = (e: { kind: 'error'; error: ApiError } | { kind: 'online' }) => void;
const listeners = new Set<Listener>();

/** Global API error/online events (fed by the query client). */
export const apiEvents = {
  emit: (e: Parameters<Listener>[0]) => listeners.forEach((l) => l(e)),
  on: (l: Listener) => {
    listeners.add(l);
    return () => {
      listeners.delete(l);
    };
  },
};

function asApiError(err: unknown): ApiError {
  return err instanceof ApiError ? err : new ApiError('internal', t('errors.generic'));
}

/**
 * A QueryClient whose invalidations also reach queries still on their first load.
 *
 * TanStack Query restarts an in-flight fetch on invalidation only when the query already has data.
 * A first load is reused instead, and it hands back the server's answer from before the change. So
 * a block added while the week was still loading stayed hidden until the next refresh; CI found
 * this on a slow runner. So after the usual invalidation, this lets those first loads land and
 * invalidates them once more: now that they have data, TanStack refetches them like any other
 * query, with the caller's `refetchType` and filters. Nothing is cancelled, and the returned
 * promise settles only after the fresh answers are in.
 */
export class HearthQueryClient extends QueryClient {
  override async invalidateQueries<TTaggedQueryKey extends QueryKey = QueryKey>(
    filters?: InvalidateQueryFilters<TTaggedQueryKey>,
    options?: InvalidateOptions,
  ): Promise<void> {
    // Only the queries this invalidation refetches (TanStack's own rule), so nothing waits longer
    // than plain TanStack would: no inactive queries by default, and none for refetchType 'none'.
    const refetch = filters?.refetchType ?? filters?.type ?? 'active';
    const firstLoads =
      refetch === 'none'
        ? []
        : this.getQueryCache()
            .findAll({ ...(filters as QueryFilters | undefined), type: refetch })
            .filter((q) => q.state.data === undefined && q.state.fetchStatus === 'fetching');
    await super.invalidateQueries(filters, options);
    if (firstLoads.length === 0) return;
    await Promise.all(firstLoads.map((q) => q.promise?.catch(() => undefined)));
    // A first load that failed is already invalidated and showing its error; fetching it again
    // would only repeat the error toast.
    const landed = firstLoads.filter((q) => q.state.status === 'success');
    if (landed.length === 0) return;
    return super.invalidateQueries(
      { type: filters?.type, refetchType: filters?.refetchType, predicate: (q: Query) => landed.includes(q) },
      options,
    );
  }
}

export function createQueryClient(): QueryClient {
  return new HearthQueryClient({
    defaultOptions: { queries: { retry: 1, refetchOnWindowFocus: false } },
    queryCache: new QueryCache({
      onError: (err) => apiEvents.emit({ kind: 'error', error: asApiError(err) }),
      onSuccess: () => apiEvents.emit({ kind: 'online' }),
    }),
    mutationCache: new MutationCache({
      onError: (err) => apiEvents.emit({ kind: 'error', error: asApiError(err) }),
      onSuccess: () => apiEvents.emit({ kind: 'online' }),
    }),
  });
}

/** Turns API errors into toasts and shows a banner while the server is unreachable. */
export function ErrorBridge() {
  const toast = useToast();
  const [offline, setOffline] = useState(false);
  useEffect(
    () =>
      apiEvents.on((e) => {
        if (e.kind === 'online') return setOffline(false);
        if (e.error.offline) return setOffline(true);
        if (e.error.code === 'forbidden' && e.error.message === 'not signed in') return;
        toast.show(e.error.message, { tone: 'error' });
      }),
    [toast],
  );
  if (!offline) return null;
  return (
    <div className="offline-banner" role="alert">
      {t('errors.offline')}
    </div>
  );
}

type BoundaryState = { error: Error | null };

export class ErrorBoundary extends Component<{ children: ReactNode }, BoundaryState> {
  state: BoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): BoundaryState {
    return { error };
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <main className="auth-page">
        <h1 className="auth-brand">{t('errors.crashTitle')}</h1>
        <p>{t('errors.crashBody')}</p>
        <Button variant="primary" onClick={() => window.location.reload()}>
          {t('errors.reload')}
        </Button>
      </main>
    );
  }
}

export function AppProviders({ client, children }: { client: QueryClient; children: ReactNode }) {
  return (
    <ErrorBoundary>
      <QueryClientProvider client={client}>
        <ToastProvider>
          <ErrorBridge />
          {children}
        </ToastProvider>
      </QueryClientProvider>
    </ErrorBoundary>
  );
}
