"use client";

import { useEffect, useState } from "react";
import { KeyRound } from "lucide-react";
import { WorkspaceDialog } from "@/shared/ui/WorkspaceDialog/WorkspaceDialog";
import { fetchRustJson } from "@/spa/api";
import { changePasskey, supported } from "@/spa/passkeys";

type Key = { id: string; created: string };

export function PasskeySettings({ vi }: { vi: boolean }) {
  const [open, setOpen] = useState(false);
  const [keys, setKeys] = useState<Key[] | null>(null);
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const title = vi ? "Xác thực hai bước" : "Two-step verification";
  const failure = vi ? "Chưa cập nhật được. Kiểm tra mật khẩu và passkey rồi thử lại." : "Check your password and passkey and try again.";
  const load = () => fetchRustJson<{ keys: Key[] }>("/auth/passkeys").then(data => setKeys(data.keys));
  useEffect(() => {
    if (!open) return;
    setKeys(null);
    setMessage("");
    void load().catch(() => setMessage(failure));
  }, [open, failure]);

  async function change(data: FormData) {
    const id = String(data.get("remove") || "");
    if (id && !window.confirm(keys?.length === 1
      ? (vi ? "Gỡ passkey cuối cùng sẽ tắt xác thực hai bước. Tiếp tục?" : "Remove the last passkey and turn off two-step verification?")
      : (vi ? "Gỡ passkey này?" : "Remove this passkey?"))) return;
    setBusy(true);
    setMessage("");
    try {
      const result = await changePasskey(String(data.get("password")), id || undefined);
      if (!result.ok) {
        setMessage(result.status === 429 ? (vi ? "Hãy thử lại sau vài phút." : "Try again in a few minutes.") : failure);
        return;
      }
      await load();
      setMessage(vi ? "Đã lưu và đăng xuất các phiên khác." : "Saved and signed out other sessions.");
    } catch {
      setMessage(failure);
    } finally {
      setBusy(false);
    }
  }

  return <>
    <button className="secondary-button" type="button" onClick={() => setOpen(true)} aria-haspopup="dialog">
      <KeyRound size={16} aria-hidden="true" />{title}
    </button>
    <WorkspaceDialog open={open} title={title} closeLabel={vi ? "Đóng" : "Close"} onClose={() => { if (!busy) setOpen(false); }}>
      <p>{vi ? "Sau khi thêm passkey, mỗi lần đăng nhập cần cả mật khẩu và passkey. Hãy thêm một passkey dự phòng để tránh mất quyền truy cập." : "Sign in with both your password and a passkey. Add a spare passkey to avoid losing access."}</p>
      {!supported() ? <p>{vi ? "Hãy cập nhật trình duyệt để dùng passkey." : "Update your browser to use passkeys."}</p> : keys && (
        <form className="login-form" action={change}>
          <label>{vi ? "Mật khẩu hiện tại" : "Current password"}
            <input type="password" name="password" autoComplete="current-password" required />
          </label>
          <button type="submit" className="primary-button" disabled={busy || keys.length >= 8}>{vi ? "Thêm passkey" : "Add passkey"}</button>
          {keys.map(key => <div key={key.id}>
            <span>Passkey · {new Date(key.created.replace(" ", "T") + "Z").toLocaleString(vi ? "vi-VN" : "en-US")} · {key.id.slice(-6)} </span>
            <button type="submit" name="remove" value={key.id} disabled={busy} className="secondary-button">{vi ? "Gỡ" : "Remove"}</button>
          </div>)}
        </form>
      )}
      <p role="status">{busy ? (vi ? "Đang xác thực…" : "Verifying…") : message}</p>
    </WorkspaceDialog>
  </>;
}
