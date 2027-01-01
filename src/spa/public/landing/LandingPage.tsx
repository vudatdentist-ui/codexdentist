import { ToothArt } from "codexdentist-odontogram";
import Link from "@/shared/navigation/Link";
import { LandingNav } from "./LandingNav";
import { DayPreview } from "./DayPreview";
import styles from "./landing.module.css";

const questions = [
  ["Thời gian dùng thử kéo dài bao lâu?", "30 ngày kể từ lúc tạo tài khoản. Đây là không gian riêng của phòng khám, không dùng chung với ai."],
  ["Tôi có cần thẻ thanh toán để bắt đầu không?", "Không. Bạn tạo tài khoản và dùng thử trước, không phải nhập thông tin thẻ."],
  ["Tôi có thể mời nhân sự cùng dùng thử không?", "Có. Chủ phòng khám tạo tài khoản cho lễ tân, bác sĩ, thu ngân và chọn từng người được xem gì, làm gì."],
  ["Điều gì xảy ra sau 30 ngày?", "Phòng khám tạm dừng truy cập cho đến khi chuyển sang gói sử dụng phù hợp. Dữ liệu bạn đã nhập vẫn được giữ, không bị xóa."],
] as const;

const day = [
  ["08:00", "Trước buổi khám", "Đón đúng người, nắm đúng lịch.", "Lễ tân thấy lịch bác sĩ, ghế trống và ai chưa xác nhận. Khách đến thì bấm một lần, cả phòng khám cùng biết."],
  ["10:30", "Trong buổi điều trị", "Mở hồ sơ là thấy cả hàm răng.", "Sơ đồ răng, việc đang làm dở, dị ứng và lần khám trước nằm trên một trang. Bác sĩ ghi thẳng lên răng."],
  ["17:00", "Sau buổi khám", "Rõ khoản thu, nhớ lần hẹn tới.", "Thu tiền theo dịch vụ, theo dõi hóa đơn và công nợ, đặt luôn lịch tái khám trước khi khách ra về."],
] as const;

const trial = [
  ["Không gian riêng cho phòng khám", "Bắt đầu bằng dữ liệu và cách sắp xếp của chính đội ngũ."],
  ["Đủ thời gian để cả đội cùng thử", "Lễ tân, bác sĩ và quản lý có 30 ngày làm việc thật trên phần mềm."],
  ["Không cần thẻ khi bắt đầu", "Dùng trước, quyết định sau."],
] as const;

/** The teeth of the tooth chart itself, from second molar to second molar. */
function Jaw({ lower = false }: { lower?: boolean }) {
  const half = [7, 6, 5, 4, 3, 2, 1], [right, left] = lower ? [4, 3] : [1, 2];
  return <div className={lower ? `${styles.jaw} ${styles.lower}` : styles.jaw} aria-hidden="true">
    {[...half.map((at) => `${right}${at}`), ...[...half].reverse().map((at) => `${left}${at}`)].map((tooth) => <ToothArt key={tooth} tooth={tooth} />)}
  </div>;
}

export function LandingPage() {
  return (
    <div className={styles.landing} data-landing-page="true">
      <a className={styles.skipLink} href="#noi-dung">Đến nội dung chính</a>
      <LandingNav />
      <main id="noi-dung" tabIndex={-1}>
        <section className={styles.hero} aria-labelledby="landing-title">
          <h1 id="landing-title">Từ một lịch hẹn, <em>đến cả hành trình</em> chăm sóc.</h1>
          <div>
            <p>Phần mềm phòng khám nha khoa nhìn là thấy phòng khám: ai đang ở ghế nào, ai đang chờ, ai còn chưa thanh toán.</p>
            <p className={styles.actions}><Link className={styles.primary} href="/signup">Dùng thử miễn phí 30 ngày</Link><a href="#mot-ngay">Xem cách vận hành</a></p>
          </div>
        </section>

        <DayPreview />

        <section className={styles.story} id="mot-ngay" aria-labelledby="story-title">
          <h2 id="story-title">Một ngày ở phòng khám</h2>
          <div className={styles.hours}>
            {day.map(([time, when, title, text]) => <article key={time}>
              <p className={styles.when}><time>{time}</time> {when}</p>
              <h3>{title}</h3>
              <p>{text}</p>
            </article>)}
          </div>
          <p className={styles.more}>Phía sau còn có kho vật tư, đơn thuốc, biểu mẫu, chấm công, tính lương và báo cáo. <Link href="/features">Xem toàn bộ tính năng</Link></p>
        </section>

        <figure className={styles.mouth}>
          <Jaw />
          <Jaw lower />
          <figcaption>Răng trong sơ đồ của phần mềm, vẽ đúng tỉ lệ từng răng. Bác sĩ bấm vào mặt răng để ghi.</figcaption>
        </figure>

        <section className={styles.trial} id="dung-thu" aria-labelledby="trial-title">
            <div>
              <h2 id="trial-title">30 ngày để thử thật</h2>
              <p>Tạo phòng khám của bạn, mời đội ngũ vào dùng rồi tự đánh giá trên công việc hằng ngày.</p>
              <Link className={styles.primary} href="/signup">Tạo tài khoản miễn phí</Link>
            </div>
            <dl>{trial.map(([title, text]) => <div key={title}><dt>{title}</dt><dd>{text}</dd></div>)}</dl>
        </section>

        <section className={styles.faq} id="cau-hoi" aria-labelledby="faq-title">
          <h2 id="faq-title">Trước khi bắt đầu</h2>
          <div>
            {questions.map(([question, answer]) => <details key={question} name="landing-faq"><summary>{question}</summary><p>{answer}</p></details>)}
            <p className={styles.actions}><Link className={styles.primary} href="/signup">Tạo tài khoản dùng thử</Link></p>
          </div>
        </section>
      </main>

      <footer className={styles.footer}>
        <Link href="/" className={styles.brand}><img src="/icons/codexmed-icon.svg" width="32" height="32" alt="" /><span>Codexdentist</span></Link>
        <nav aria-label="Liên kết cuối trang">
          <Link href="/features">Tính năng</Link>
          <Link href="/signup">Dùng thử 30 ngày</Link>
          <Link href="/login">Đăng nhập</Link>
        </nav>
      </footer>
    </div>
  );
}
