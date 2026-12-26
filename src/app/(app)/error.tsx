"use client";

import { AlertTriangle, RefreshCw } from "lucide-react";
import { useEffect } from "react";
import { Button } from "@/shared/ui";

export default function ProtectedAppError({
  error,
  reset,
}: {
  error: Error & { digest?: string };
  reset: () => void;
}) {
  useEffect(() => {
    console.error(error);
  }, [error]);

  return (
    <main className="workspace error-workspace">
      <section className="error-panel">
        <div className="error-mark">
          <AlertTriangle size={22} aria-hidden="true" />
        </div>
        <div>
          <p className="eyebrow">Không tải được màn hình</p>
          <h1>Màn hình này chưa mở được.</h1>
          <p>
            Thử tải lại màn hình hoặc quay về trang trước để tiếp tục công việc.
          </p>
        </div>
        <Button variant="primary" onClick={reset}>
          <RefreshCw size={16} />
          Tải lại
        </Button>
      </section>
    </main>
  );
}
