import {
  Component,
  type ErrorInfo,
  type ReactNode,
} from "react";

import { i18n } from "@/i18n";
import { cn } from "@/lib/utils";

export interface CapabilityErrorBoundaryProps {
  packId?: string;
  surfaceId?: string;
  children?: ReactNode;
  /** Custom fallback; when omitted a small inline degraded card is rendered. */
  fallback?: ReactNode;
  /** Change this key to reset the boundary after a reload/retry. */
  resetKey?: string | number | null;
  className?: string;
  onError?: (error: Error, info: ErrorInfo) => void;
}

interface CapabilityErrorBoundaryState {
  error: Error | null;
  resetKey: string | number | null;
}

/**
 * Isolates a single capability slot component. A failing plugin renders a
 * compact inline degraded card (or the supplied fallback) and never takes the
 * host UI down with it.
 */
export class CapabilityErrorBoundary extends Component<
  CapabilityErrorBoundaryProps,
  CapabilityErrorBoundaryState
> {
  state: CapabilityErrorBoundaryState = {
    error: null,
    resetKey: this.props.resetKey ?? null,
  };

  static getDerivedStateFromError(error: Error): Partial<CapabilityErrorBoundaryState> {
    return { error };
  }

  static getDerivedStateFromProps(
    props: CapabilityErrorBoundaryProps,
    state: CapabilityErrorBoundaryState,
  ): Partial<CapabilityErrorBoundaryState> | null {
    const nextKey = props.resetKey ?? null;
    if (nextKey !== state.resetKey) return { error: null, resetKey: nextKey };
    return null;
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    console.warn(
      `[capability-ui] slot component crashed (${this.props.packId ?? "?"}/${this.props.surfaceId ?? "?"})`,
      error,
      info.componentStack,
    );
    this.props.onError?.(error, info);
  }

  private handleRetry = (): void => {
    this.setState({ error: null });
  };

  render(): ReactNode {
    const { error } = this.state;
    if (!error) return this.props.children;
    if (this.props.fallback !== undefined) return this.props.fallback;
    return (
      <div
        role="alert"
        data-capability-error-boundary=""
        data-capability-pack-id={this.props.packId}
        data-capability-surface-id={this.props.surfaceId}
        className={cn(
          "flex min-w-0 flex-col gap-1 rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)] px-3 py-2 text-xs text-[var(--color-on-surface)]",
          this.props.className,
        )}
      >
        <span className="font-medium">{i18n.t("capability:slot.componentError")}</span>
        <span className="text-[var(--color-on-surface-variant,var(--color-on-surface))] opacity-70">
          {i18n.t("capability:renderFailedHint")}
        </span>
        <button
          type="button"
          className="self-start text-xs underline underline-offset-2 hover:opacity-80 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          onClick={this.handleRetry}
        >
          {i18n.t("capability:retry")}
        </button>
      </div>
    );
  }
}

export default CapabilityErrorBoundary;
