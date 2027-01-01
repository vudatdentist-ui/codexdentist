import { ArrowLeft, ArrowRight, Building2, Check, KeyRound, LockKeyhole, ShieldCheck } from "lucide-react";
import Link from "@/shared/navigation/Link";
import { useSearchParams } from "@/shared/navigation/router";
import loginStyles from "@/spa/pages/login.module.css";
import marketingStyles from "@/spa/public/marketing.module.css";
import signupStyles from "@/spa/pages/signup.module.css";
import { DemoLanding } from "@/spa/public/DemoLanding";
import { forgotPasswordAction, loginAction } from "../actions/login";
import { resetPasswordAction } from "../actions/reset-password";
import { completeFirstRunSetupAction } from "../actions/setup";
import { createTrialAccountAction } from "../actions/signup";
import { Button } from "@/shared/ui";

export function SpaLoginPage() {
  const params = useSearchParams();
  const error = params.get("error");
  const reset = params.get("reset");
  const signup = params.get("signup");
  const forgot = params.get("forgot");

  return (
    <main className={`login-shell ${loginStyles.page}`}>
      <section className="login-panel">
        <div className="workspace-brand">
          <img src="/icons/codexmed-icon.svg" width="38" height="38" alt="" aria-hidden="true" />
          <strong>Codexdentist</strong>
        </div>
        <h1>Đăng nhập</h1>

        {error && (
          <p className="login-error" role="alert">
            {loginErrorText(error)}
          </p>
        )}
        {reset === "success" && (
          <p className="login-success" role="status">
            Đã lưu mật khẩu. Hãy đăng nhập bằng mật khẩu mới.
          </p>
        )}
        {signup === "created" && (
          <p className="login-success" role="status">
            Tài khoản dùng thử 30 ngày đã được tạo. Hãy đăng nhập để bắt đầu.
          </p>
        )}
        {forgot === "sent" && (
          <p className="login-success" role="status">
            Nếu email thuộc tài khoản đang hoạt động, hệ thống đã gửi liên kết đặt lại mật khẩu.
          </p>
        )}

        <form action={loginAction} className="login-form">
          <label>
            Email
            <input name="email" type="email" autoComplete="email" required />
          </label>
          <label>
            Mật khẩu
            <input name="password" type="password" autoComplete="current-password" required />
          </label>
          <Button variant="primary" type="submit">
            <LockKeyhole size={16} />
            Đăng nhập
          </Button>
        </form>

        <details className="forgot-password-panel">
          <summary>Quên mật khẩu?</summary>
          <form action={forgotPasswordAction} className="login-form">
            <label>
              Email tài khoản
              <input name="email" type="email" autoComplete="email" required />
            </label>
            <Button type="submit">
              Gửi liên kết đặt lại mật khẩu
            </Button>
          </form>
        </details>
      </section>
    </main>
  );
}

export function SpaResetPasswordPage() {
  const params = useSearchParams();
  const token = params.get("token") ?? "";
  const error = params.get("error");

  return (
    <main className="login-shell">
      <section className="login-panel">
        <div className="brand login-brand">
          <div className="brand-mark">
            <img src="/icons/codexmed-icon.svg" alt="" aria-hidden="true" />
          </div>
          <div>
            <strong>Codexdentist</strong>
            <span>SMART DENTAL SOLUTIONS</span>
          </div>
        </div>

        <div>
          <p className="eyebrow">Thiết lập tài khoản</p>
          <h1>Đặt mật khẩu nhân viên</h1>
          <span className="login-subtitle">Set your staff account password</span>
        </div>

        {error && <p className="login-error">{resetErrorText(error)}</p>}

        {!token ? (
          <p className="login-error">Link thiết lập mật khẩu bị thiếu hoặc không hợp lệ.</p>
        ) : (
          <form action={resetPasswordAction} className="login-form">
            <input name="token" type="hidden" value={token} />
            <label>
              Mật khẩu mới
              <input
                name="password"
                type="password"
                autoComplete="new-password"
                aria-describedby="password-requirements"
                autoFocus
                minLength={10}
                required
              />
            </label>
            <label>
              Xác nhận mật khẩu
              <input
                name="confirmPassword"
                type="password"
                autoComplete="new-password"
                aria-describedby="password-requirements"
                minLength={10}
                required
              />
            </label>
            <small className="login-help" id="password-requirements">
              Mật khẩu tối thiểu 10 ký tự. Password must be at least 10 characters.
            </small>
            <Button variant="primary" type="submit">
              <KeyRound size={16} />
              Lưu mật khẩu
            </Button>
          </form>
        )}
      </section>
    </main>
  );
}

export function SpaSetupPage() {
  const params = useSearchParams();
  const error = params.get("error");

  return (
    <main className={marketingStyles.publicShell}>
      <header className={marketingStyles.publicHeader}>
        <Link className={marketingStyles.wordmark} href="/">
          <img src="/icons/codexmed-icon.svg" alt="" />
          <span>Codexdentist Setup</span>
        </Link>
      </header>

      <section className={marketingStyles.setupStage}>
        <div className={marketingStyles.setupIntro}>
          <p className={marketingStyles.kicker}>Thiết lập lần đầu</p>
          <h1>Tạo hệ thống cho phòng khám</h1>
          <p>
            Tài khoản được tạo ở bước này có toàn quyền quản trị. Trang thiết lập sẽ tự khóa ngay
            sau khi hoàn tất.
          </p>
          <span>
            <ShieldCheck size={18} /> Mật khẩu tối thiểu 12 ký tự
          </span>
          <span>
            <Building2 size={18} /> Có thể thêm chi nhánh sau trong Cài đặt
          </span>
        </div>

        <form action={completeFirstRunSetupAction} className={marketingStyles.setupForm}>
          <h2>Thông tin ban đầu</h2>
          {error && <p className={marketingStyles.publicError}>{setupErrorText(error)}</p>}
          <label>
            Tên hệ thống hoặc công ty
            <input name="organizationName" required />
          </label>
          <label>
            Tên phòng khám đầu tiên
            <input name="clinicName" required />
          </label>
          <div className={marketingStyles.setupFormRow}>
            <label>
              Tỉnh, thành phố
              <input name="city" required />
            </label>
            <label>
              Địa chỉ
              <input name="address" required />
            </label>
          </div>
          <label>
            Họ tên Chủ hệ thống
            <input name="ownerFullName" autoComplete="name" required />
          </label>
          <label>
            Email đăng nhập
            <input name="ownerEmail" type="email" autoComplete="email" required />
          </label>
          <div className={marketingStyles.setupFormRow}>
            <label>
              Mật khẩu
              <input
                name="password"
                type="password"
                minLength={12}
                autoComplete="new-password"
                required
              />
            </label>
            <label>
              Nhập lại mật khẩu
              <input
                name="passwordConfirmation"
                type="password"
                minLength={12}
                autoComplete="new-password"
                required
              />
            </label>
          </div>
          <button className={marketingStyles.primaryCta} type="submit">
            Tạo hệ thống
          </button>
        </form>
      </section>
    </main>
  );
}

export function SpaSignupPage() {
  const params = useSearchParams();
  const error = params.get("error");

  return (
    <main className={signupStyles.page}>
      <header className={signupStyles.header}>
        <Link className={signupStyles.brand} href="/" aria-label="Codexdentist - Trang chủ">
          <img src="/icons/codexmed-icon.svg" width="34" height="34" alt="" />
          <span>
            codexdentist<span>.</span>
          </span>
        </Link>
        <Link className={signupStyles.loginLink} href="/login">
          Đã có tài khoản? <strong>Đăng nhập</strong>
        </Link>
      </header>

      <section className={signupStyles.layout}>
        <Link className={signupStyles.backLink} href="/">
          <ArrowLeft size={16} aria-hidden="true" /> Trang chủ
        </Link>
        <div className={signupStyles.formCard}>
          <div className={signupStyles.formHeading}>
            <h1>Tạo tài khoản phòng khám</h1>
          </div>

          {error && (
            <p className={signupStyles.error} role="alert">
              {signupErrorText(error)}
            </p>
          )}

          <form action={createTrialAccountAction} className={signupStyles.form}>
            <label>
              <span>Tên phòng khám</span>
              <input
                name="clinicName"
                autoComplete="organization"
                placeholder="Ví dụ: Nha khoa An Nhiên"
                required
              />
            </label>
            <label>
              <span>Tỉnh / thành phố</span>
              <input name="city" autoComplete="address-level1" placeholder="Hà Nội" required />
            </label>
            <label>
              <span>Họ tên của bạn</span>
              <input name="ownerFullName" autoComplete="name" placeholder="Nguyễn Minh Anh" required />
            </label>
            <label>
              <span>Email đăng nhập</span>
              <input name="ownerEmail" type="email" autoComplete="email" placeholder="you@clinic.vn" required />
            </label>
            <div className={signupStyles.passwordGrid}>
              <label>
                <span>Mật khẩu</span>
                <input name="password" type="password" minLength={12} autoComplete="new-password" required />
              </label>
              <label>
                <span>Nhập lại mật khẩu</span>
                <input
                  name="passwordConfirmation"
                  type="password"
                  minLength={12}
                  autoComplete="new-password"
                  required
                />
              </label>
            </div>

            <p className={signupStyles.passwordHint}>
              <Check size={15} aria-hidden="true" /> Tối thiểu 12 ký tự.
            </p>

            <button className={signupStyles.submit} type="submit">
              Tạo tài khoản dùng thử
              <ArrowRight size={18} aria-hidden="true" />
            </button>
          </form>

          <p className={signupStyles.finePrint}>
            Dùng thử miễn phí, không cần thẻ. Thời gian dùng thử kéo dài 30 ngày kể từ lúc tạo tài
            khoản. Khi hết hạn, workspace dừng truy cập cho đến khi được chuyển sang gói sử dụng.
          </p>
        </div>
      </section>
    </main>
  );
}

export function SpaDemoPage() {
  const params = useSearchParams();
  return <DemoLanding enabled error={params.get("error") ?? undefined} homeUrl="/" />;
}

function loginErrorText(error: string) {
  if (error === "passkey") return "Chưa xác thực được passkey. Hãy dùng trình duyệt đã cập nhật và thử lại.";
  if (error === "database") return "Tạm thời chưa thể đăng nhập. Vui lòng thử lại sau.";
  if (error === "rate-limited")
    return "Bạn đã thử đăng nhập quá nhiều lần. Vui lòng chờ vài phút rồi thử lại.";
  if (error === "password-change-required")
    return "Tài khoản này cần liên kết thiết lập mật khẩu từ quản trị viên.";
  if (error === "tenant-not-found") return "Tên miền phòng khám này chưa được đăng ký.";
  if (error === "expired") return "Không gian demo đã hết hạn.";
  if (error === "trial-expired")
    return "Thời gian dùng thử 30 ngày đã kết thúc. Vui lòng liên hệ để tiếp tục sử dụng không gian làm việc.";
  return "Email hoặc mật khẩu không đúng.";
}

function resetErrorText(error: string) {
  if (error === "expired") return "Link thiết lập đã hết hạn hoặc đã được sử dụng.";
  if (error === "rate-limited") return "Thử quá nhiều lần. Vui lòng chờ trước khi thử lại.";
  return "Nhập hai mật khẩu trùng nhau và có tối thiểu 10 ký tự.";
}

function setupErrorText(error: string) {
  if (error === "password") return "Mật khẩu cần có ít nhất 12 ký tự.";
  if (error === "password-confirmation") return "Hai lần nhập mật khẩu chưa giống nhau.";
  if (error === "invalid") return "Hãy kiểm tra lại các trường bắt buộc.";
  return "Chưa thể hoàn tất thiết lập. Vui lòng thử lại.";
}

function signupErrorText(error: string) {
  if (error === "password") return "Mật khẩu cần có ít nhất 12 ký tự.";
  if (error === "password-confirmation") return "Hai lần nhập mật khẩu chưa giống nhau.";
  if (error === "account-exists")
    return "Email này đã thuộc một tài khoản. Hãy đăng nhập hoặc dùng email khác.";
  if (error === "rate-limited")
    return "Thiết bị này đã tạo quá nhiều tài khoản dùng thử hôm nay. Vui lòng thử lại sau.";
  if (error === "invalid") return "Hãy kiểm tra lại các trường bắt buộc.";
  return "Chưa thể tạo tài khoản dùng thử lúc này. Vui lòng thử lại sau.";
}
