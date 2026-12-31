import { useRef, useState, type KeyboardEvent } from "react";
import { DayBoard } from "@/modules/schedule/DayBoard";
import { DayQueue } from "@/modules/schedule/DayQueue";
import type { Appointment } from "@/lib/data";
import styles from "./landing.module.css";

const chapters = [
  { time: "08:00", label: "Đón tiếp", title: "Sẵn sàng cho ngày mới.", text: "Ai đến lúc mấy giờ, ai chưa gọi xác nhận, ghế nào còn trống." },
  { time: "10:30", label: "Điều trị", title: "Một hồ sơ. Cả hành trình.", text: "Ai đang ở ghế nào, còn bao lâu, ai chờ lâu nhất thì được mời vào trước." },
  { time: "17:00", label: "Tiếp nối", title: "Khép lại một buổi khám.", text: "Khách ra quầy, số tiền còn thu hiện ngay cạnh tên." },
] as const;

const day = "2026-03-02T";
const chairs = [1, 2, 3, 4, 5].map(number => ({ id: `ghe-${number}`, name: `Ghế ${number}`, clinicId: "mau" }));
const providers = ["My", "Đạt", "Nam", "Linh"].map((name, index) => ({ id: `bs-${index}`, name: `BS ${name}`, role: "DENTIST", clinicIds: ["mau"] }));
type Row = readonly [patient: string, time: string, minutes: number, chair: number, provider: number, procedure: string, status: Appointment["status"]];
const visits = (rows: readonly Row[]): Appointment[] => rows.map(([patient, time, duration, chair, provider, procedure, status], index) => {
  const startsAt = new Date(`${day}${time}:00+07:00`);
  return { id: `${patient}-${index}`, patientId: patient, patient, time, duration, clinicId: "mau", chairId: `ghe-${chair}`, room: `Ghế ${chair}`, provider: providers[provider].name, providerId: providers[provider].id, procedure, status,
    startsAt: startsAt.toISOString(), endsAt: new Date(startsAt.getTime() + duration * 60_000).toISOString() };
});
/** One invented day, seen three times. */
const scenes: ReadonlyArray<{ appointments: Appointment[]; due: Record<string, number> }> = [
  { due: {}, appointments: visits([
    ["Lê Hoàng Vy", "08:00", 45, 1, 0, "Cạo vôi", "Arrived"], ["Nguyễn Minh Anh", "08:15", 60, 3, 2, "Thử sườn mão", "Confirmed"], ["Phạm Quốc Bảo", "08:30", 60, 2, 1, "Nội nha 36", "Confirmed"], ["Đào Mỹ Duyên", "08:45", 30, 4, 3, "Khay số 12", "Requested"], ["Ngô Thị Mai", "09:00", 60, 1, 0, "Trám 14, 15", "Confirmed"], ["Đinh Thế Vinh", "09:15", 90, 3, 2, "Implant 46", "Confirmed"]]) },
  { due: { "Lê Hoàng Vy": 850_000, "Nguyễn Minh Anh": 2_700_000 }, appointments: visits([
    ["Lê Hoàng Vy", "08:00", 45, 1, 0, "Cạo vôi", "Completed"], ["Nguyễn Minh Anh", "08:15", 60, 3, 2, "Thử sườn mão", "Completed"], ["Ngô Thị Mai", "09:45", 60, 1, 0, "Trám 14, 15", "In chair"], ["Phạm Quốc Bảo", "09:15", 70, 2, 1, "Nội nha 36", "In chair"], ["Đinh Thế Vinh", "09:30", 120, 3, 2, "Implant 46", "In chair"], ["Đào Mỹ Duyên", "10:15", 30, 4, 3, "Khay số 12", "In chair"],
    ["Trần Bảo Châu", "10:10", 45, 2, 1, "Lấy dấu mão", "Arrived"], ["Đỗ Gia Hân", "10:30", 45, 1, 0, "Trám 26", "Arrived"], ["Vũ Quốc Khánh", "10:30", 45, 5, 3, "Khám lần đầu", "Arrived"], ["Võ Minh Nhật", "11:00", 60, 4, 3, "Mắc cài", "Confirmed"], ["Bạch Thu Hà", "11:30", 30, 5, 0, "Khám lần đầu", "Requested"]]) },
  { due: { "Trương Mỹ Lệ": 1_200_000, "Trịnh Văn Hải": 900_000 }, appointments: visits([
    ["Trương Mỹ Lệ", "15:30", 60, 5, 1, "Nội nha 27", "Completed"], ["Trịnh Văn Hải", "16:00", 45, 1, 0, "Trám 34, 35", "Completed"], ["Nguyễn Hà Phương", "16:15", 60, 2, 1, "Gắn mão 11, 21", "In chair"], ["Lý Kim Ngân", "17:15", 30, 1, 0, "Tái khám", "Confirmed"]]) },
];

export function DayPreview() {
  const [active, setActive] = useState(1);
  const tabs = useRef<Array<HTMLButtonElement | null>>([]);
  const chapter = chapters[active], scene = scenes[active], now = Date.parse(`${day}${chapter.time}:00+07:00`);
  function navigate(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    const target = event.key === "ArrowRight" ? (index + 1) % chapters.length
      : event.key === "ArrowLeft" ? (index + chapters.length - 1) % chapters.length
      : event.key === "Home" ? 0 : event.key === "End" ? chapters.length - 1 : null;
    if (target === null) return;
    event.preventDefault();
    setActive(target);
    tabs.current[target]?.focus();
  }
  return (
    <div className={styles.preview}>
      <div className={styles.dayTabs} role="tablist" aria-label="Phòng khám ở ba thời điểm trong ngày">
        {chapters.map(({ time, label }, index) => <button key={time} type="button" role="tab"
          id={`day-tab-${index}`} aria-controls="day-panel" aria-selected={active === index} tabIndex={active === index ? 0 : -1}
          ref={element => { tabs.current[index] = element; }} onClick={() => setActive(index)} onKeyDown={event => navigate(event, index)}>
          <strong>{time}</strong> <span>{label}</span>
        </button>)}
      </div>
      <section role="tabpanel" id="day-panel" aria-labelledby={`day-tab-${active}`} tabIndex={0}>
        <div className={styles.moment}><h2>{chapter.title}</h2><p>{chapter.text}</p></div>
        <div className={styles.desk}>
          <DayQueue picture isToday amountDue={scene.due} appointments={scene.appointments} canMutate={false} chairs={chairs} language="vi" onOpen={() => undefined} now={now} />
          <DayBoard picture isToday appointments={scene.appointments} chairs={chairs} columns={chairs} date="2026-03-02" language="vi" onOpen={() => undefined} providers={providers} now={now} view="chair" />
        </div>
        <p className={styles.sample}>Đây là màn hình đầu tiên của phần mềm. Tên và số liệu là mẫu.</p>
      </section>
    </div>
  );
}
