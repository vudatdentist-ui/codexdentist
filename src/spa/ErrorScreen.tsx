import { AlertTriangle, RefreshCw } from "lucide-react";
import { Component, type ReactNode } from "react";
import { Button } from "@/shared/ui";

type Props = { pathname: string; children: ReactNode };

/** Without it, one screen that fails to load or draw leaves the whole page blank. */
export class ErrorScreen extends Component<Props, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  componentDidUpdate(previous: Props) {
    if (this.state.failed && previous.pathname !== this.props.pathname) this.setState({ failed: false });
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <main className="error-shell">
        <section className="error-panel" role="alert">
          <div className="error-mark">
            <AlertTriangle size={22} aria-hidden="true" />
          </div>
          <div>
            <p className="eyebrow">Không tải được màn hình</p>
            <h1>Màn hình này chưa mở được.</h1>
            <p>Thử tải lại màn hình hoặc quay về trang trước để tiếp tục công việc.</p>
          </div>
          {/* A full load also picks up the current release when this tab predates it. */}
          <Button variant="primary" onClick={() => window.location.reload()}>
            <RefreshCw size={16} />
            Tải lại
          </Button>
        </section>
      </main>
    );
  }
}
