import React from "react";

interface ErrorBoundaryState {
  hasError: boolean;
  message: string;
}

export class ErrorBoundary extends React.Component<
  { children: React.ReactNode },
  ErrorBoundaryState
> {
  state: ErrorBoundaryState = { hasError: false, message: "" };

  static getDerivedStateFromError(error: unknown): ErrorBoundaryState {
    return {
      hasError: true,
      message: error instanceof Error ? error.message : String(error),
    };
  }

  componentDidCatch(error: unknown, info: React.ErrorInfo) {
    console.error("MimoScan UI error:", error, info);
  }

  render() {
    if (this.state.hasError) {
      const tr = (navigator.language || "").toLowerCase().startsWith("tr");
      return (
        <div className="error-boundary-screen">
          <div className="error-boundary-card">
            <h2>
              {tr
                ? "Beklenmeyen bir arayüz hatası oluştu"
                : "An unexpected UI error occurred"}
            </h2>
            <p>
              {tr
                ? "Arayüzü yeniden yükleyebilirsiniz. İndeksiniz ve ayarlarınız etkilenmedi."
                : "You can reload the interface. Your index and settings are not affected."}
            </p>
            {this.state.message && <pre>{this.state.message}</pre>}
            <button
              className="btn btn-primary"
              onClick={() => window.location.reload()}
            >
              {tr ? "Yeniden Yükle" : "Reload"}
            </button>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}
