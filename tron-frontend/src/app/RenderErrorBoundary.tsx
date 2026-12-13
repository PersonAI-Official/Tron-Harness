import { Component, type ErrorInfo, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";

function RenderErrorFallback({ fullScreen }: { fullScreen?: boolean }) {
  const { t } = useTranslation("common");
  return (
    <section role="alert" className={`flex flex-col items-center justify-center gap-3 bg-background p-6 text-foreground ${fullScreen ? "min-h-screen" : "min-h-64"}`}>
      <h2 className="text-base font-semibold">{t("renderError.title")}</h2>
      <p className="max-w-md text-center text-sm text-muted-foreground">{t("renderError.description")}</p>
      <Button variant="outline" onClick={() => window.location.reload()}>{t("actions.refresh")}</Button>
    </section>
  );
}

/** Keep a failed lazy page from unmounting the shell and other open tabs. */
export class RenderErrorBoundary extends Component<{
  children: ReactNode;
  resetKey?: string;
  fullScreen?: boolean;
  recoverChat?: boolean;
}, { failed: boolean }> {
  state = { failed: false };
  private recoveredKey?: string;

  static getDerivedStateFromError() {
    return { failed: true };
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    console.error("[Tron] Render failed", error, info.componentStack);
    if (!this.props.recoverChat) return;

    // Keep only stack frames across reloads. Error messages can contain chat content.
    try {
      const frames = (stack?: string | null) => stack?.split("\n")
        .filter((line) => /^\s+at /.test(line))
        .slice(0, 20)
        .map((line) => line.replace(/[?#][^\s)]*/g, "").slice(0, 300));
      sessionStorage.setItem("tron.chat.lastRenderFailure", JSON.stringify({
        timestamp: new Date().toISOString(),
        stack: error instanceof Error ? frames(error.stack) : undefined,
        components: frames(info.componentStack),
      }));
    } catch { /* Recovery also works without browser storage. */ }

    // Remount from saved history once. A repeat failure must leave the fallback usable.
    if (this.recoveredKey !== this.props.resetKey) {
      this.recoveredKey = this.props.resetKey;
      this.setState({ failed: false });
    }
  }

  componentDidUpdate(previous: Readonly<typeof this.props>) {
    if (previous.resetKey !== this.props.resetKey) {
      this.recoveredKey = undefined;
      if (this.state.failed) this.setState({ failed: false });
    }
  }

  render() {
    return this.state.failed
      ? <RenderErrorFallback fullScreen={this.props.fullScreen} />
      : this.props.children;
  }
}
