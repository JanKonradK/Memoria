import { Component, type ErrorInfo, type ReactNode } from 'react';
import { splashDone } from '../splash';
import { Btn } from './ui';

interface Props {
  children: ReactNode;
}

interface State {
  error: Error | null;
}

export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error('Memoria render failed', error, info);
    splashDone();
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <main className="flex min-h-dvh items-center justify-center px-5 py-12">
        <section className="glass gold-hairline w-full max-w-lg rounded-ui-card p-6" role="alert">
          <p className="text-meta font-bold uppercase tracking-widest text-danger-fg">Something went wrong</p>
          <h1 className="mt-2 text-heading font-semibold tracking-tight text-fg-soft">Memoria crashed</h1>
          <p className="mt-2 text-body text-muted">Your data is safe. Reload to continue.</p>
          <details className="mt-4 rounded-ui-lg bg-scrim-well p-3 text-meta text-muted">
            <summary className="cursor-pointer font-semibold text-fg-soft">Technical details</summary>
            <pre className="mt-2 whitespace-pre-wrap break-words">{this.state.error.message}</pre>
          </details>
          <div className="mt-5">
            <Btn kind="primary" onClick={() => window.location.reload()}>
              Reload app
            </Btn>
          </div>
        </section>
      </main>
    );
  }
}
