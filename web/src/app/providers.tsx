import { MutationCache, QueryCache, QueryClient, QueryClientProvider } from '@tanstack/react-query';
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

export function createQueryClient(): QueryClient {
  return new QueryClient({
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
