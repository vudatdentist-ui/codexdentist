use crate::{Failure, Form, IntoResponse, Markup, Redirect, Request, Response, Result, html};
use axum::http::{Method, uri::PathAndQuery};

tokio::task_local! {
    static UI: Preference;
}

pub struct Preference {
    english: bool,
    back: Option<PathAndQuery>,
}
pub async fn render(req: Request, next: axum::middleware::Next) -> Response {
    let english = req
        .headers()
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .any(|s| {
            s.trim()
                == if crate::proxied() {
                    "__Host-cd_lang=en"
                } else {
                    "cd_lang=en"
                }
        });
    let back = if req.method() == Method::GET {
        req.uri().path_and_query().cloned()
    } else {
        None
    };
    UI.scope(Preference { english, back }, next.run(req)).await
}
pub fn code() -> &'static str {
    if UI.try_with(|p| p.english).unwrap_or(false) {
        "en"
    } else {
        "vi"
    }
}
pub fn current_section(url: &str) -> bool {
    UI.try_with(|p| {
        p.back.as_ref().is_some_and(|uri| {
            uri.path()
                .strip_prefix(url)
                .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('/'))
        })
    })
    .unwrap_or(false)
}
pub fn switcher() -> Markup {
    UI.try_with(|p| {
        let Some(back) = &p.back else { return html! {} };
        let (lang, label) = if p.english {
            ("vi", "Tiếng Việt")
        } else {
            ("en", "English")
        };
        html! {
            form.language method="post" action="/language"{
                input type="hidden" name="back" value=(back.as_str());
                button lang=(lang) name="lang" value=(lang){(label)}
            }
        }
    })
    .unwrap_or_else(|_| html! {})
}
#[derive(serde::Deserialize)]
pub struct Change {
    lang: String,
    back: String,
}
pub async fn switch(Form(f): Form<Change>) -> Result<Response> {
    let target = f
        .back
        .parse::<PathAndQuery>()
        .map_err(|_| Failure::Invalid)?;
    if !matches!(f.lang.as_str(), "vi" | "en")
        || !target.path().starts_with('/')
        || target.path().contains("//")
        || !target
            .path()
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-_.".contains(&b))
        || f.back != target.as_str()
        || !f.back.is_ascii()
    {
        return Err(Failure::Invalid);
    }
    let cookie = format!(
        "{}cd_lang={}; Path=/; HttpOnly; SameSite=Lax; Max-Age=31536000{}",
        if crate::proxied() { "__Host-" } else { "" },
        f.lang,
        crate::cookie_suffix()
    );
    Ok(([("set-cookie", cookie)], Redirect::to(target.as_str())).into_response())
}

// Only callers presenting UI labels use this function. Never translate record contents.
pub fn text(label: &str) -> &str {
    if code() == "vi" {
        return label;
    }
    match label {
        "Điều hướng phòng khám" => "Clinic navigation",
        "Hiện hoặc ẩn danh mục" => "Show or hide menu",
        "Tìm công việc…" => "Find a task…",
        "Tìm trong menu" => "Search navigation",
        "Không tìm thấy mục phù hợp." => "No matching pages.",
        "Danh mục" => "Menu",
        "Ngày làm việc" => "Workday",
        "Cần bổ sung" => "Low stock",
        "Hết hàng" => "Out of stock",
        "Nhà cung cấp" => "Suppliers",
        "Mặt hàng" => "Items",
        "Đang áp dụng" => "Active",
        "Chính sách" => "Policies",
        "Bước điều trị" => "Treatment steps",
        "Đã giao" => "Assigned",
        "Đang học" => "In progress",
        "Mẫu đang dùng" => "Active templates",
        "Phiếu trên trang" => "Forms on page",
        "Đã giao trên trang" => "Sent on page",
        "Đã hoàn tất trên trang" => "Completed on page",
        "Thuốc" => "Medications",
        "Mẫu đơn" => "Prescription templates",
        "Đơn trên trang" => "Prescriptions on page",
        "Đã ký trên trang" => "Signed on page",
        "Tạm ngừng" => "Inactive",
        "Hôm nay" => "Today",
        "Đóng" => "Close",
        "Lịch hẹn hôm nay" => "Appointments today",
        "Đang trên ghế" => "In chair",
        "Lượt hẹn hoàn tất" => "Completed visits",
        "Chưa có công việc." => "No open tasks.",
        "Thông báo" => "Notifications",
        "Công việc" => "Tasks",
        "Lịch hẹn" => "Appointments",
        "Ca làm của tôi" => "My shifts",
        "Hành trình chăm sóc" => "Patient care",
        "Hồ sơ bệnh nhân" => "Patient records",
        "Khám & kế hoạch" => "Exam & plan",
        "Khám và kế hoạch điều trị" => "Exam and treatment plan",
        "Thông tin hành chính" => "Administrative information",
        "Hành chính" => "Profile",
        "Mục bệnh án" => "Chart sections",
        "Buổi hẹn" => "Appointments",
        "Tiến độ" => "Progress",
        "Dịch vụ điều trị" => "Treatment services",
        "Timeline bệnh án" => "Treatment timeline",
        "Thông tin mở rộng" => "Additional information",
        "Chưa có dịch vụ đang điều trị" => "No active treatment services",
        "Mã dịch vụ" => "Code",
        "Tên dịch vụ" => "Service name",
        "Thành tiền" => "Total",
        "Đã thu" => "Collected",
        "Hành trình điều trị" => "Treatment journey",
        "Ca labo" => "Lab cases",
        "Thanh toán" => "Billing",
        "Chăm sóc khách hàng" => "Patient follow-up",
        "Đơn thuốc" => "Prescriptions",
        "Biểu mẫu và đồng thuận" => "Forms and consent",
        "Vận hành phòng khám" => "Clinic operations",
        "Danh mục dịch vụ" => "Service catalog",
        "Vật tư và thiết bị" => "Supplies and equipment",
        "Vô trùng dụng cụ" => "Sterilization",
        "Nhân sự" => "Staff",
        "Sổ thu chi" => "Cashbook",
        "Báo cáo" => "Reports",
        "Cài đặt" => "Settings",
        "Cộng đồng" => "Community",
        "Đào tạo" => "Training",
        "Đổi chi nhánh" => "Switch clinic",
        "Đăng xuất" => "Sign out",
        "Đăng nhập" => "Sign in",
        "Mật khẩu" => "Password",
        "Tên chi nhánh (nếu có nhiều chi nhánh)" => {
            "Clinic name (if you work at multiple clinics)"
        }
        "Đặt mật khẩu bằng mã" => "Set password with a code",
        "Đăng ký dùng thử" => "Start a trial",
        "Đang làm việc tại " => "Current clinic · ",
        "Còn phải thu " => "Remaining due ",
        "Tìm bệnh nhân" => "Find a patient",
        "Tên hoặc số điện thoại" => "Name or phone number",
        "Tìm kiếm" => "Search",
        "Xóa lọc" => "Clear filter",
        "Danh sách bệnh nhân" => "Patient list",
        "Chưa có lịch hẹn" => "No appointment scheduled",
        "Trước" => "Previous",
        "Tiếp" => "Next",
        "Tối thiểu phải thu" => "Minimum due",
        "Đã thanh toán" => "Paid",
        "Điện thoại" => "Phone",
        "Ngày sinh" => "Date of birth",
        "Chưa ghi nhận" => "Not recorded",
        "Tuổi" => "Age",
        "Giới tính" => "Gender",
        "Nữ" => "Female",
        "Nam" => "Male",
        "Khác" => "Other",
        "Nguồn khách" => "Referral source",
        "Lý do khám" => "Reason for visit",
        "Lần khám gần nhất" => "Last visit",
        "Chưa ghi nhận lần khám" => "No visit recorded",
        "Tiến độ điều trị" => "Treatment progress",
        "Lịch hẹn tiếp theo" => "Next appointment",
        "Đổi nguồn khách" => "Change referral source",
        "Lý do" => "Reason",
        "Lưu nguồn khách" => "Save referral source",
        "Xem hồ sơ" => "View record",
        "Xem khoản thu" => "View billing",
        "Biểu mẫu" => "Forms",
        "Xem lịch hẹn" => "View appointments",
        "Không tìm thấy bệnh nhân." => "No matching patients.",
        "Số tiền (₫)" => "Amount (₫)",
        "Hạn thanh toán" => "Due date",
        "Phương thức" => "Payment method",
        "Trừ số dư trả trước" => "Use prepaid balance",
        "Tiền mặt" => "Cash",
        "Thẻ" => "Card",
        "Chuyển khoản" => "Bank transfer",
        "Trang " => "Page ",
        "Số dư trả trước" => "Prepaid balance",
        "Thu vào số dư" => "Record a deposit",
        "Tiền trả trước chưa được phân bổ cho dịch vụ." => {
            "The deposit has yet to be allocated to a service."
        }
        "Xác nhận đã thu" => "Confirm receipt",
        "Lập hóa đơn thủ công" => "Create a manual invoice",
        "Hóa đơn độc lập với khoản phải thu theo dịch vụ." => {
            "This invoice is separate from service charges."
        }
        "Lập hóa đơn" => "Create invoice",
        "Thu theo dịch vụ" => "Service payments",
        "Giá dịch vụ " => "Service price ",
        " · Chưa phân bổ " => " · Unallocated ",
        "Tiền thu vượt giá dịch vụ được chuyển vào số dư trả trước." => {
            "Any excess payment goes to the prepaid balance."
        }
        "Xuất hóa đơn cho phần vừa phân bổ" => "Invoice this allocation",
        "Ghi nhận phân bổ" => "Record allocation",
        "Hóa đơn" => "Invoices",
        "Chưa có hóa đơn." => "No invoices yet.",
        "Trang này không còn hóa đơn." => "No invoices left on this page.",
        "Đã hủy" => "Voided",
        "Bản nháp" => "Draft",
        "Đã thanh toán đủ" => "Paid in full",
        "Còn " => "Balance ",
        "Bản in hóa đơn" => "Print invoice",
        "Hạn " => "Due ",
        " · Tổng " => " · Total ",
        " · Đã trả " => " · Paid ",
        "Hủy hóa đơn dịch vụ" => "Void service invoice",
        "Tiền vẫn được phân bổ cho dịch vụ. Có thể xuất lại hóa đơn sau khi hủy." => {
            "Funds stay allocated to the service. You can issue a new invoice after voiding this one."
        }
        "Lý do hủy" => "Reason for voiding",
        "Xác nhận hủy hóa đơn dịch vụ" => "Confirm voiding service invoice",
        "Ghi nhận hoàn tiền" => "Record a refund",
        "Số tiền đã hoàn (₫)" => "Amount refunded (₫)",
        "Mã tham chiếu" => "Reference",
        "Chỉ ghi sổ sau khi đã trả tiền cho bệnh nhân. Thao tác này không chuyển tiền." => {
            "Only record a refund after paying the patient. This action does not transfer funds."
        }
        "Xác nhận đã hoàn tiền" => "Confirm refund recorded",
        "Hủy hóa đơn và chuyển vào số dư" => "Void invoice and credit the balance",
        "Sau khi hủy, " => "Voiding credits ",
        " sẽ chuyển vào số dư trả trước của bệnh nhân. Phiếu thu được giữ lại. Bệnh nhân chưa nhận lại tiền." => {
            " to the patient's prepaid balance. The receipt is retained. No refund has been paid."
        }
        "Xác nhận hủy và chuyển số dư" => "Confirm void and credit",
        "Phần vượt số cần thanh toán sẽ chuyển vào số dư trả trước." => {
            "Overpayments go to the prepaid balance."
        }
        "Điều chỉnh hoặc hủy hóa đơn chưa thu" => "Adjust or void unpaid invoice",
        "Tổng mới nếu điều chỉnh (₫)" => "Revised total (₫)",
        "Điều chỉnh tổng" => "Adjust total",
        "Xác nhận hủy hóa đơn" => "Confirm void",
        "Lịch sử phiếu thu" => "Receipt history",
        "Từ số dư" => "Prepaid credit",
        "Vào số dư " => "Credited to balance ",
        "Vãng lai" => "Walk-in",
        "Bệnh nhân giới thiệu" => "Patient referral",
        "Nhân sự giới thiệu" => "Staff referral",
        "Đối tác" => "Partner",
        "Lưu ý y khoa" => "Medical alerts",
        "Sửa hồ sơ" => "Edit record",
        "Thêm hồ sơ bệnh nhân" => "Add patient",
        "Họ và tên" => "Full name",
        "Địa chỉ" => "Address",
        "Người giám hộ" => "Guardian",
        "Số giấy tờ" => "ID number",
        "Lưu ý y khoa (mỗi dòng một mục)" => "Medical alerts (one per line)",
        "Lưu hồ sơ" => "Save record",
        "Đã đồng ý" => "Consent given",
        "Đã thu hồi" => "Withdrawn",
        "Hết hạn" => "Expired",
        "Đồng ý xử lý dữ liệu · " => "Data processing consent · ",
        "Quyết định của bệnh nhân" => "Patient decision",
        "Tôi đã kiểm tra căn cứ ghi nhận cho hồ sơ này." => {
            "I verified the basis for recording this decision."
        }
        "Ghi nhận" => "Record",
        "Kế hoạch và nhắc thanh toán" => "Payment plans and reminders",
        "Lịch nhắc trong ứng dụng không làm thay đổi số phải thu." => {
            "In-app reminders do not change the amount due."
        }
        "Lập kế hoạch trả góp" => "Create installment plan",
        "Tạo nhắc thanh toán một lần" => "Schedule one reminder",
        "Tổng tiền (₫)" => "Total amount (₫)",
        "Số kỳ" => "Installments",
        "Số ngày giữa hai kỳ" => "Days between installments",
        "Hạn kỳ đầu" => "First due date",
        "Ngày nhắc" => "Reminder date",
        "Lời nhắn cho bệnh nhân" => "Message for patient",
        " kỳ" => " installments",
        "Kỳ " => "Installment ",
        " · Đã thu" => " · Paid",
        "Đã thu, chưa xuất hóa đơn" => "Collected, awaiting invoice",
        " · Dùng các phiếu thu đã có." => " · Uses existing receipts.",
        "Xuất hóa đơn" => "Issue invoice",
        "Chọn trạng thái" => "Select status",
        "Đồng ý" => "Give consent",
        "Thu hồi" => "Withdraw consent",
        "Chọn nguồn" => "Select source",
        "Đặt mật khẩu" => "Set password",
        "Mã dùng một lần" => "One-time code",
        "Mật khẩu mới (12–128 ký tự)" => "New password (12–128 characters)",
        "Nhập lại mật khẩu" => "Confirm password",
        "Lưu mật khẩu" => "Save password",
        "Tính năng" => "Features",
        "Dùng thử 30 ngày" => "30-day trial",
        "Quản lý phòng khám nha khoa" => "Dental practice management",
        "Từ lịch hẹn đến lần tái khám" => "From booking to follow-up",
        "Tra cứu hồ sơ, theo dõi điều trị và đối chiếu các khoản đã thu trong cùng một ứng dụng." => {
            "Look up patient records, track treatment and reconcile payments in one place."
        }
        "Đăng nhập phòng khám" => "Clinic sign-in",
        "Khám phá tính năng" => "Explore features",
        "Công việc tại phòng khám" => "Clinic workflows",
        "Lịch hẹn và tiếp đón" => "Appointments and check-in",
        "Sắp xếp lịch cho bác sĩ và ghế, xác nhận khách đến và theo dõi từng lần khám." => {
            "Schedule dentists and chairs, check patients in and track visits."
        }
        "Hồ sơ và điều trị" => "Records and treatment",
        "Xem sơ đồ răng, ghi nhận diễn biến, theo dõi dịch vụ và lập đơn thuốc." => {
            "View dental charts, record progress, track services and prescribe medication."
        }
        "Đối chiếu số còn phải thu, số dư trả trước, phiếu thu và các kỳ thanh toán." => {
            "Reconcile balances due, deposits, receipts and installments."
        }
        "Vận hành" => "Operations",
        "Kiểm tra tồn kho theo lô, chu trình vô trùng, ca trực và sổ thu chi." => {
            "Review stock by lot, sterilization cycles, shifts and the cashbook."
        }
        "Tạo phòng khám riêng cho nhóm của bạn. Bản thử chỉ dùng dữ liệu giả lập." => {
            "Create a clinic for your team. Use synthetic data only during the trial."
        }
        "Tên phòng khám" => "Clinic name",
        "Tỉnh hoặc thành phố" => "Province or city",
        "Họ tên chủ phòng khám" => "Clinic owner's full name",
        "Mật khẩu từ 12 ký tự" => "Password (at least 12 characters)",
        "Tạo phòng khám" => "Create clinic",
        "Đăng ký dùng thử đang đóng." => "Trial registration is closed.",
        "Đăng nhập tài khoản có sẵn" => "Sign in to an existing account",
        "Cổng bệnh nhân" => "Patient portal",
        "Chưa có lịch hẹn." => "No appointments scheduled.",
        "Xác nhận lịch hẹn" => "Confirm appointment",
        "Đã xác nhận" => "Confirmed",
        "Nhắc thanh toán" => "Payment reminders",
        "Lịch thanh toán" => "Payment schedule",
        "Hóa đơn cần thanh toán" => "Outstanding invoices",
        "Không có hóa đơn cần thanh toán." => "No outstanding invoices.",
        "Kế hoạch điều trị" => "Treatment plans",
        "Chưa có kế hoạch được gửi." => "No plans have been shared yet.",
        "Phần bạn cần trả " => "Your share ",
        "Chấp nhận kế hoạch" => "Accept plan",
        "Đã chấp nhận" => "Accepted",
        "Đang điều trị" => "In treatment",
        "Hoàn tất" => "Completed",
        "Đồng ý xử lý dữ liệu" => "Data processing consent",
        " đến " => " until ",
        "Chưa có đồng ý còn hiệu lực." => "No active consent on file.",
        "Tôi đồng ý để phòng khám xử lý dữ liệu sức khỏe phục vụ chăm sóc nha khoa trong 365 ngày tới." => {
            "I consent to the clinic processing my health data for dental care for the next 365 days."
        }
        "Ghi nhận đồng ý" => "Record consent",
        "Không có quyền truy cập hoặc thông tin đăng nhập không đúng." => {
            "Access denied or incorrect credentials."
        }
        "Dữ liệu đã thay đổi. Hãy tải lại và kiểm tra trước khi lưu." => {
            "The record changed. Reload and review it before saving."
        }
        "Không thể đăng ký bằng email này." => "This email cannot be used to register.",
        "Số giấy tờ đã được sử dụng." => "This ID number is already in use.",
        "Số điện thoại đã có hồ sơ. Hãy tìm theo số này." => {
            "A record already uses this phone number. Search for it first."
        }
        "Nhân viên còn lịch hẹn tại chi nhánh này. Hãy xử lý các lịch hẹn trước khi thu hồi quyền khám." => {
            "This staff member still has appointments at this clinic. Resolve them before removing provider access."
        }
        "Bác sĩ hoặc ghế đã có lịch trong khoảng thời gian này." => {
            "The dentist or chair is already booked during this time."
        }
        "Kiểm tra lại thông tin đã nhập." => "Check the information you entered.",
        "Vui lòng thử lại sau." => "Please try again later.",
        "Không thể kết nối dữ liệu. Vui lòng thử lại." => {
            "Cannot connect to the database. Please try again."
        }
        "Chọn hồ sơ bệnh nhân" => "Select a patient",
        "Đặt lịch · " => "Book appointment · ",
        "Bác sĩ" => "Dentist",
        "Ghế" => "Chair",
        "Chưa phân ghế" => "No chair assigned",
        "Bắt đầu (giờ Việt Nam)" => "Start (Vietnam time)",
        "Thời lượng (phút)" => "Duration (minutes)",
        "Đặt lịch" => "Book appointment",
        "Từ ngày" => "From",
        "Đến ngày" => "To",
        "Cùng đội ngũ" => "The team",
        "Tài khoản của tôi" => "My account",
        "Lần hẹn và điều trị" => "Visits and treatment",
        "Tiếp tục chăm sóc" => "Continue care",
        "Tất cả" => "All",
        "Lâm sàng" => "Clinical",
        "Điều trị" => "Treatment",
        "Tệp" => "Files",
        "Trạng thái" => "Status",
        "Lọc lịch" => "Filter appointments",
        "Trạng thái ghế và bác sĩ" => "Chair and dentist availability",
        "Trạng thái bác sĩ áp dụng ở mọi chi nhánh. Hoàn tất lượt đang điều trị trước khi trả ghế." => {
            "Dentist availability applies across clinics. Complete the current visit before releasing the chair."
        }
        "Ghế điều trị" => "Treatment chair",
        "Sẵn sàng" => "Available",
        "Đánh dấu bận" => "Mark busy",
        "Đang bận" => "Busy",
        "Đánh dấu sẵn sàng" => "Mark available",
        "Lịch đang theo dõi" => "Upcoming and active appointments",
        "Lịch theo ngày" => "Appointments by date",
        "Xác nhận lịch" => "Confirm booking",
        "Tiếp nhận" => "Check in",
        "Đánh dấu vắng mặt" => "Mark no-show",
        "Chọn ghế" => "Select a chair",
        "Vào ghế" => "Seat patient",
        "Hoàn tất và trả ghế" => "Complete and release chair",
        "Hủy lịch hẹn" => "Cancel appointment",
        "Xác nhận hủy lịch" => "Confirm cancellation",
        "Đổi bệnh nhân" => "Switch patient",
        "Nhập thêm ký tự để thu hẹp kết quả." => {
            "Type more characters to narrow the results."
        }
        "Chọn bác sĩ" => "Choose a dentist",
        "Xem 3D" => "View in 3D",
        "Xem ảnh" => "View image",
        "Tải bản gốc" => "Download original",
        "Mô hình 3D" => "3D models",
        "Trang trước" => "Previous page",
        "Trang sau" => "Next page",
        "Tệp bệnh nhân" => "Patient files",
        "Chưa có tệp." => "No files yet.",
        "Đã hết hạn lưu trữ" => "Retention period expired",
        "Chưa được phép tải" => "Download locked",
        "Tệp không có sẵn trên máy chủ" => "File unavailable on this server",
        "Tên tệp trong hồ sơ" => "File title",
        "Phân loại" => "Category",
        "Tệp riêng tư" => "Private file",
        "Ảnh tối đa 15 MB, tài liệu 25 MB, PDF 50 MB, mẫu 3D và video 100 MB. Tệp bị khóa cho đến khi được kiểm tra." => {
            "Limits are 15 MiB for images, 25 MiB for documents, 50 MiB for PDFs and 100 MiB for 3D models and video. Files are locked until reviewed."
        }
        "Tải lên" => "Upload",
        "Kiểm tra và lưu trữ" => "Review and retention",
        "Kết quả quét" => "Scan result",
        "Lưu đến hết ngày" => "Retain through",
        "Tôi đã đối chiếu kết quả quét an toàn với đúng mã SHA-256 của tệp này." => {
            "I verified that the clean scan result matches this file's SHA-256 digest."
        }
        "Lưu kết quả" => "Save result",
        "Chưa quét" => "Not scanned",
        "Chờ kết quả" => "Pending",
        "Đã kiểm tra an toàn" => "Verified clean",
        "Cách ly" => "Quarantined",
        "Nhiễm mã độc" => "Infected",
        "Ảnh lâm sàng" => "Clinical image",
        "Phim chụp" => "Scan",
        "Tài liệu" => "Document",
        "Mẫu 3D" => "3D model",
        "Quay lại hồ sơ" => "Back to record",
        "Đang tải mô hình…" => "Loading model…",
        "Xoay trái" => "Rotate left",
        "Xoay phải" => "Rotate right",
        "Xoay lên" => "Rotate up",
        "Xoay xuống" => "Rotate down",
        "Phóng to" => "Zoom in",
        "Thu nhỏ" => "Zoom out",
        "Đặt lại" => "Reset",
        "Chỉ xem hình dạng, không dùng để đo kích thước." => {
            "For viewing only. Do not use for measurements."
        }
        "Trình duyệt chưa hỗ trợ WebGL 2. Hãy bật tăng tốc đồ họa." => {
            "WebGL 2 is unavailable. Enable graphics acceleration."
        }
        "Kéo để xoay, cuộn để phóng to hoặc thu nhỏ." => {
            "Drag to rotate and scroll to zoom."
        }
        "Không thể xem mô hình. Kiểm tra quyền truy cập và định dạng tệp." => {
            "Cannot display this model. Check access and file format."
        }
        "Công việc của hồ sơ" => "Patient tasks",
        "Các mốc điều trị" => "Treatment timeline",
        "Tạo dịch vụ" => "Service added",
        "Cập nhật tiến độ" => "Progress update",
        "Hiện tại · " => "Current · ",
        "Tiến độ " => "Progress ",
        "Chưa có mốc điều trị trên trang này." => "No treatment events on this page.",
        "Mới hơn" => "Newer",
        "Cũ hơn" => "Older",
        "Trao đổi nội bộ" => "Internal discussion",
        "Nội dung" => "Message",
        "Đính kèm từ hồ sơ (tối đa 10 tệp)" => "Attach from record (up to 10 files)",
        "Ghi trao đổi" => "Post message",
        "Tệp · " => "File · ",
        " Tải bản gốc" => " Download original",
        "Chờ xác nhận" => "Requested",
        "Đã đến" => "Arrived",
        "Đang khám" => "In chair",
        "Không đến" => "No-show",
        "Đã lên kế hoạch" => "Planned",
        "Chưa rõ trạng thái" => "Unknown status",
        "Sâu răng" => "Tooth decay",
        "Viêm tủy" => "Pulpitis",
        "Viêm nha chu" => "Periodontitis",
        "Tiêu xương" => "Bone loss",
        "Tổn thương quanh chóp" => "Periapical lesion",
        "Điều trị tủy" => "Root canal treatment",
        "Mão răng" => "Crown",
        "Mất răng" => "Missing tooth",
        "Dự kiến nhổ" => "Planned extraction",
        "Nứt vỡ" => "Fracture",
        "Ban đầu" => "Initial",
        "Hiện tại" => "Current",
        "Dự kiến" => "Expected",
        "Sơ đồ răng" => "Dental chart",
        "Phiên bản " => "Revision ",
        "Dấu hiệu hoặc can thiệp" => "Finding or procedure",
        "Chọn ghi nhận" => "Select a finding",
        "Răng vĩnh viễn · Hàm trên" => "Permanent teeth · Upper arch",
        "Răng vĩnh viễn · Hàm dưới" => "Permanent teeth · Lower arch",
        "Răng sữa · Hàm trên" => "Primary teeth · Upper arch",
        "Răng sữa · Hàm dưới" => "Primary teeth · Lower arch",
        "Ô xanh đã có ghi nhận. Chọn răng rồi lưu để thêm dấu hiệu." => {
            "Green cells have findings. Select a tooth and save to add a finding."
        }
        "Thêm ghi nhận" => "Add finding",
        "Gỡ dấu hiệu đã chọn" => "Remove selected finding",
        "Phiên bản trước vẫn được lưu. Chỉ dấu hiệu đã chọn trên răng này sẽ được gỡ." => {
            "Earlier revisions are preserved. Only the selected finding on this tooth will be removed."
        }
        "Xác nhận gỡ" => "Confirm removal",
        "Sao chép từ mốc " => "Copy from ",
        "Thay nội dung mốc " => "Replace ",
        " bằng phiên bản " => " with revision ",
        " của mốc " => " of ",
        "Xác nhận sao chép" => "Confirm copy",
        "Định dạng sơ đồ cũ. Cần chuyển đổi trước khi cập nhật." => {
            "This chart needs conversion before editing."
        }
        "Đặt lại cả ba mốc" => "Reset all three stages",
        "Tạo phiên bản trống cho cả ba mốc. Các phiên bản trước vẫn được lưu." => {
            "Create a blank revision for all three stages. Earlier revisions are preserved."
        }
        "Xác nhận đặt lại sơ đồ" => "Confirm chart reset",
        "Mặt gần" => "Mesial",
        "Mặt xa" => "Distal",
        "Mặt ngoài" => "Facial",
        "Mặt trong" => "Lingual",
        "Mặt nhai" => "Occlusal",
        "Rìa cắn" => "Incisal edge",
        "Thân răng" => "Crown",
        "Chân răng" => "Root",
        "Đã phục hồi" => "Restored",
        "Dự kiến điều trị" => "Planned treatment",
        "Theo dõi" => "Monitor",
        "Chọn răng" => "Select tooth",
        "Vĩnh viễn trên" => "Upper permanent teeth",
        "Vĩnh viễn dưới" => "Lower permanent teeth",
        "Răng sữa trên" => "Upper primary teeth",
        "Răng sữa dưới" => "Lower primary teeth",
        "Mặt răng, thân và chân răng" => "Tooth surfaces, crown and root",
        "Cầu răng" => "Dental bridge",
        "Răng" => "Tooth",
        "Vị trí" => "Location",
        "Chọn vị trí" => "Select location",
        "Chọn rìa cắn cho răng trước, mặt nhai cho răng sau." => {
            "Select the incisal edge for anterior teeth and the occlusal surface for posterior teeth."
        }
        "Tình trạng" => "Condition",
        "Chọn tình trạng" => "Select condition",
        "Lưu sẽ thay tình trạng trước đó tại vị trí đã chọn." => {
            "Saving replaces the condition at this location."
        }
        "Răng đầu" => "First tooth",
        "Răng cuối" => "Last tooth",
        "Cầu răng gồm tất cả răng liên tiếp giữa hai đầu trên cùng một cung hàm." => {
            "The bridge includes all consecutive teeth between the two endpoints on the same arch."
        }
        "Lưu ghi nhận" => "Save finding",
        "Gỡ ghi nhận" => "Remove finding",
        "Chọn chính xác nội dung hiện có rồi xác nhận gỡ." => {
            "Select the exact existing finding and confirm removal."
        }
        "Xác nhận gỡ ghi nhận" => "Confirm finding removal",
        "Nhẹ" => "Mild",
        "Vừa" => "Moderate",
        "Nặng" => "Severe",
        "Có" => "Yes",
        "Chen chúc" => "Crowding",
        "Thưa răng" => "Spacing",
        "Hẹp cung hàm" => "Narrow arch",
        "Bất đối xứng" => "Asymmetry",
        "Nướu" => "Gingiva",
        "Khỏe mạnh" => "Healthy",
        "Viêm khu trú" => "Localized inflammation",
        "Viêm toàn thể" => "Generalized inflammation",
        "Cao răng" => "Calculus",
        "Không có" => "None",
        "Ít" => "Light",
        "Nhiều" => "Heavy",
        "Mảng bám" => "Plaque",
        "Vệ sinh răng miệng" => "Oral hygiene",
        "Tốt" => "Good",
        "Trung bình" => "Fair",
        "Kém" => "Poor",
        "Khớp cắn Angle" => "Angle classification",
        "Hạng I" => "Class I",
        "Hạng II phân loại 1" => "Class II division 1",
        "Hạng II phân loại 2" => "Class II division 2",
        "Hạng III" => "Class III",
        "Độ cắn chìa" => "Overjet",
        "Bình thường" => "Normal",
        "Tăng" => "Increased",
        "Cắn ngược" => "Reverse",
        "Độ cắn phủ" => "Overbite",
        "Cắn sâu" => "Deep bite",
        "Cắn hở" => "Open bite",
        "Cắn chéo" => "Crossbite",
        "Hiện trạng ban đầu" => "Initial condition",
        "Tình trạng hiện tại" => "Current condition",
        "Kết quả kỳ vọng" => "Expected result",
        "Răng vĩnh viễn" => "Permanent teeth",
        "Răng sữa" => "Primary teeth",
        "Phải bệnh nhân" => "Patient right",
        "Trái bệnh nhân" => "Patient left",
        "Mặt phẳng cắn" => "Occlusal plane",
        "Đường giữa" => "Midline",
        "Lệch" => "Deviated",
        "Đánh giá chung" => "General assessment",
        "Hàm trên" => "Upper arch",
        "Hàm dưới" => "Lower arch",
        " ghi nhận" => " findings",
        "Ghi chú" => "Notes",
        "Lưu đánh giá" => "Save assessment",
        "Răng thay đổi" => "Changed teeth",
        "Đã thay đổi đánh giá tổng quát" => "General assessment changed",
        "Không thay đổi so với mốc trước" => "No changes from the previous stage",
        "So với mốc " => "Compared with ",
        "Mục tiêu và vị trí điều trị" => "Treatment goals and sites",
        "Mục tiêu điều trị" => "Treatment goal",
        "Vị trí đã chọn" => "Selected sites",
        "Mỗi dòng là một vị trí hoặc nhóm răng, ví dụ R11 R12. Lưu tại đây không phát sinh chi phí." => {
            "Enter one site or group of teeth per line, for example R11 R12. Saving here does not create a charge."
        }
        "Tôi đã kiểm tra nội dung thay thế kế hoạch hiện tại" => {
            "I have reviewed the replacement for the current plan"
        }
        "Lưu kế hoạch điều trị" => "Save treatment plan",
        "Ghi nhận lần khám" => "Record visit",
        "Bệnh sử" => "Medical history",
        "Mạch (lần/phút)" => "Pulse (bpm)",
        "Nhiệt độ (°C)" => "Temperature (°C)",
        "Huyết áp (mmHg)" => "Blood pressure (mmHg)",
        "Cập nhật mục tiêu và kế hoạch trong hồ sơ bệnh nhân" => {
            "Update the goal and plan in the patient record"
        }
        "Đánh dấu cập nhật khi thay đổi kế hoạch. Bỏ trống cả hai ô sẽ xóa kế hoạch hiện tại nếu đánh dấu." => {
            "Select the update option to change the plan. With this option selected, leaving both fields blank clears the current plan."
        }
        "Tôi đã kiểm tra nội dung và hiểu bản ghi sẽ được khóa." => {
            "I have reviewed this note and understand that it will be locked."
        }
        "Lưu và khóa bản ghi" => "Save and lock note",
        "Ghi chú lâm sàng" => "Clinical notes",
        " · Đã khóa" => " · Locked",
        "Đã kiểm tra bản ghi này" => "I have reviewed this note",
        "Khóa bản ghi" => "Lock note",
        "Thăm khám" => "Examination",
        "Chẩn đoán" => "Diagnosis",
        "Tiên lượng" => "Prognosis",
        "Hướng xử trí" => "Management plan",
        "Điều chỉnh kế hoạch" => "Adjust plan",
        "Giá niêm yết" => "List price",
        "Giảm giá" => "Discount",
        "Thao tác" => "Actions",
        "Giá niêm yết " => "List price ",
        "Giảm giá (₫)" => "Discount (₫)",
        "Lưu mức giảm" => "Save discount",
        "Không thể điều chỉnh giá của dịch vụ này." => {
            "The price of this service cannot be adjusted."
        }
        "Xác nhận bỏ dịch vụ khỏi kế hoạch" => {
            "Confirm removal from the treatment plan"
        }
        "Hủy dịch vụ" => "Cancel service",
        "Lập kế hoạch điều trị" => "Create treatment plan",
        "Dịch vụ" => "Service",
        "Hai hàm" => "Both arches",
        "Nhóm răng" => "Tooth group",
        "Chọn răng, nhóm răng hoặc toàn hàm" => "Select teeth, a group or an arch",
        "Chưa chọn răng hoặc đối tượng điều trị" => {
            "No teeth or treatment targets selected"
        }
        "Thêm dịch vụ" => "Add service",
        "Dịch vụ từ thư viện" => "Service catalog",
        "Ghi nhận tiến độ" => "Record progress",
        "Hủy" => "Cancel",
        "Giá cuối" => "Final price",
        "Đối tượng" => "Target",
        "Chọn răng để thêm dịch vụ. Để ghi nhận dấu hiệu, chọn dấu hiệu trước rồi chọn một răng." => {
            "Select teeth to add services. To chart a finding, choose the finding first, then a tooth."
        }
        "Chọn dịch vụ" => "Select service",
        "Vị trí điều trị" => "Treatment sites",
        "Mỗi dòng tạo một dịch vụ riêng. Ghi các răng cùng nhóm trên một dòng, ví dụ R11 R12." => {
            "Each line creates a separate service. Enter grouped teeth on the same line, e.g. R11 R12."
        }
        "Thêm vào kế hoạch" => "Add to plan",
        "Tư vấn" => "Consultant",
        "Người thực hiện" => "Performed by",
        "Hỗ trợ lâm sàng" => "Clinical support",
        "Phụ tá chính" => "Primary assistant",
        "Phụ tá phụ" => "Secondary assistant",
        "Tiến độ mới (%)" => "New progress (%)",
        "Chọn nhân viên" => "Select staff member",
        "Lưu tiến độ" => "Save progress",
        "Chi tiết tiến độ" => "Progress details",
        "Xuất hóa đơn chi nhánh (CSV)" => "Export clinic invoices (CSV)",
        "Danh sách hóa đơn chi nhánh" => "Clinic invoices",
        "Tất cả hóa đơn của bệnh nhân" => "All patient invoices",
        "Tất cả hóa đơn" => "All invoices",
        "Gắn với dịch vụ" => "Service-linked",
        "Hóa đơn độc lập" => "Standalone invoice",
        "Còn phải thu" => "Remaining due",
        "Quá hạn" => "Overdue",
        "Đã thu một phần" => "Partially paid",
        "Mọi thời điểm" => "All dates",
        "Đã đến hôm nay" => "Checked in today",
        "Lead trên trang" => "Leads on page",
        "Hẹn lại" => "Recall",
        "Hoạt động trên trang" => "Activities on page",
        "Cần chăm sóc" => "Follow-up",
        "Lịch sử hoạt động" => "Activity history",
        "Chuỗi và chi nhánh" => "Clinic groups and branches",
        "Hoa hồng nguồn khách" => "Referral commissions",
        "Ca & chấm công" => "Shifts & attendance",
        "Tổng quan" => "Overview",
        "P&L tháng" => "Monthly P&L",
        "Ngân sách" => "Budgets",
        "Chính sách thù lao" => "Compensation policies",
        "Thu tiền" => "Collection",
        "Chưa có phiếu thu." => "No receipts yet.",
        "Khóa học" => "Courses",
        "Bài đã giao" => "Assignments",
        "Thư viện thuốc" => "Medication library",
        "Mẫu đơn thuốc" => "Prescription templates",
        "Phiếu bệnh nhân" => "Patient forms",
        "Thư viện mẫu" => "Template library",
        "Lưu trữ & chữ ký" => "Storage & signatures",
        "Tồn kho" => "Stock",
        "Nhập hàng" => "Purchasing",
        "Lô & hạn dùng" => "Lots & expiry",
        "Thiết bị" => "Equipment",
        "Tùy chọn" => "Custom",
        "Đang chờ" => "Waiting",
        "Bệnh nhân" => "Patient",
        "Khoảng nhanh" => "Quick range",
        "Tuần này" => "This week",
        "Tuần trước" => "Last week",
        "Tháng này" => "This month",
        "Tháng trước" => "Last month",
        "Tìm hóa đơn" => "Find invoices",
        "Số hóa đơn, tên, điện thoại, dịch vụ" => {
            "Invoice number, name, phone, service"
        }
        "Thời gian" => "Period",
        "Loại hóa đơn" => "Invoice type",
        "Theo ngày lập, hạn thanh toán hoặc lịch hẹn hợp lệ trong kỳ." => {
            "Includes invoices issued or due in this period and patients with eligible appointments in the period."
        }
        "Chưa thanh toán" => "Unpaid",
        "Đã thu " => "Collected ",
        "Mở hóa đơn" => "Open invoice",
        "Sao kê bệnh nhân" => "Patient statement",
        "Số dư sao kê" => "Statement balance",
        "Số dương là khoản chưa thu, số âm là khoản thu dư. Sao kê tính cả hóa đơn độc lập và phần dịch vụ chưa lập hóa đơn." => {
            "A positive balance is outstanding. A negative balance indicates overpayment. Includes standalone invoices and unbilled service charges."
        }
        "Dịch vụ chưa lập hóa đơn" => "Unbilled service",
        "Phiếu thu" => "Receipt",
        "Thanh toán trực tiếp" => "Direct payment",
        "Hoàn tiền" => "Refund",
        "Số dư sau giao dịch" => "Balance after transaction",
        "Không có giao dịch trên trang này." => "No transactions on this page.",
        "Bảng lương" => "Payroll",
        "Lập bảng lương tháng" => "Monthly payroll",
        "Kỳ lương" => "Payroll period",
        "Tính lương cơ bản theo ngày công" => "Calculate base pay from attendance",
        " ngày công chuẩn · Thuế " => " standard workdays · Tax ",
        "% · Bảo hiểm " => "% · Insurance ",
        "Khấu trừ khác " => "Other deductions ",
        ". Ưu tiên chính sách riêng của nhân viên, sau đó theo vai trò." => {
            ". Employee policies take precedence over role policies."
        }
        "Tạo bản nháp" => "Create draft",
        "Chính sách chi nhánh" => "Clinic policy",
        "Mặc định tính lương cơ bản" => "Include base pay by default",
        "Ngày công chuẩn" => "Standard workdays",
        "Thuế (%)" => "Tax (%)",
        "Bảo hiểm (%)" => "Insurance (%)",
        "Khấu trừ khác (₫)" => "Other deductions (₫)",
        "Lưu chính sách" => "Save policy",
        "Nhập chính sách từ CSV" => "Import policies from CSV",
        "Tải CSV hiện tại" => "Download current CSV",
        "Dán bảng CSV kèm tiêu đề" => "Paste CSV including headers",
        "Mỗi dòng thay thế chính sách của một phạm vi. Xóa dòng để giữ nguyên chính sách đó. Mã chi nhánh hiện tại là " => {
            "Each row replaces the policy for one scope. Omit a row to preserve that policy. Current clinic ID is "
        }
        "Tôi đã kiểm tra các mức khấu trừ và phạm vi áp dụng" => {
            "I have checked the deductions and scope"
        }
        "Nhập chính sách" => "Import policies",
        "Lương cơ bản theo tháng" => "Monthly base pay",
        "Lưu lương" => "Save salary",
        "Các kỳ lương" => "Payroll periods",
        "Xem tất cả kỳ lương" => "All payroll periods",
        "Số liệu cần đối chiếu · " => "Review discrepancies · ",
        "Chưa có bảng lương." => "No payroll runs.",
        "Đã duyệt" => "Approved",
        "Đã chi" => "Paid",
        "Tổng " => "Gross ",
        " · Khấu trừ " => " · Deductions ",
        "Số liệu cần đối chiếu. Tổng lương hoặc chi tiết nhân viên chưa khớp." => {
            "Review required. Payroll totals or employee amounts do not reconcile."
        }
        "Thực lĩnh " => "Net pay ",
        "Chi tiết nhân viên" => "Employee details",
        " ngày công · " => " days worked · ",
        "Lương " => "Base pay ",
        " · Thù lao " => " · Commission ",
        "Thưởng " => "Bonus ",
        "Cần kiểm tra thực lĩnh của nhân viên này." => "Check this employee’s net pay.",
        "Khấu trừ " => "Deductions ",
        " · Thực lĩnh " => " · Net pay ",
        "Duyệt bảng lương" => "Approve payroll",
        "Ghi nhận đã chi" => "Record payment",
        "Hủy bảng lương" => "Void payroll",
        "Đã chi trả đủ cho nhân viên" => "Employees have been paid in full",
        " kỳ lương" => " payroll periods",
        "Thu nhập của tôi" => "My income",
        "Xem thu nhập" => "View income",
        "Phiếu lương đã chi" => "Paid payslip",
        "Phiếu lương đã duyệt" => "Approved payslip",
        "Thu nhập tạm tính" => "Estimated income",
        "Ước tính theo ngày công, thù lao và chính sách hiện hành. Số tiền có thể thay đổi khi duyệt lương." => {
            "Based on attendance, commission and current policies. Amounts may change at approval."
        }
        "Ngày công" => "Days worked",
        "Lương cơ bản" => "Base pay",
        "Thù lao" => "Commission",
        "Tiền thưởng" => "Bonus",
        "Khấu trừ" => "Deductions",
        "Thực lĩnh" => "Net pay",
        "Thù lao đã duyệt hoặc đã chi" => "Approved or paid commission",
        "Thù lao chờ duyệt" => "Pending commission",
        "Thù lao theo dịch vụ" => "Commission by service",
        "Chờ duyệt" => "Pending approval",
        "Nghỉ phép" => "Annual leave",
        "Nghỉ ốm" => "Sick leave",
        "Không lương" => "Unpaid leave",
        "Đúng giờ" => "On time",
        "Về sớm" => "Early departure",
        "Tăng ca" => "Overtime",
        "Khẩn cấp" => "Emergency",
        "Ca trước" => "Previous shifts",
        "Ca tiếp theo" => "Next shifts",
        "Chấm công mới hơn" => "Newer attendance",
        "Chấm công cũ hơn" => "Older attendance",
        "Đơn trước" => "Previous requests",
        "Đơn tiếp theo" => "Next requests",
        "Chưa có hồ sơ nhân viên tại chi nhánh này." => {
            "No employee profile at this clinic."
        }
        "Nhân viên" => "Employee",
        "Xem lịch" => "View schedule",
        "Về chấm công hiện tại" => "Back to current attendance",
        "Trạng thái ra ca" => "Clock-out status",
        "Vào ca" => "Clock in",
        "Lịch sử chấm công" => "Attendance history",
        "Chưa có lần chấm công." => "No attendance records yet.",
        "Đang làm việc" => "On duty",
        "Đã điều chỉnh · " => "Adjusted · ",
        "Sửa chấm công" => "Edit attendance",
        "Lý do sửa" => "Reason for change",
        "Giờ Việt Nam. Để trống giờ ra nếu đang làm việc. Không sửa được kỳ đã lập lương." => {
            "Vietnam time. Leave the end time blank for an open shift. Periods already included in payroll are locked."
        }
        "Lưu điều chỉnh" => "Save adjustment",
        "Ca sắp tới" => "Upcoming shifts",
        "Phân ca" => "Assign shift",
        "Bắt đầu" => "Start",
        "Kết thúc" => "End",
        "Vai trò trong ca" => "Shift role",
        "Lưu ca" => "Save shift",
        "Chưa có ca sắp tới." => "No upcoming shifts.",
        "Tạo đơn nghỉ" => "Request leave",
        "Loại nghỉ" => "Leave type",
        "Gửi đơn" => "Submit request",
        "Từ chối" => "Reject",
        "Ý kiến quản lý" => "Manager comments",
        "Duyệt đơn" => "Approve request",
        "Ca đã qua" => "Past shifts",
        "Chưa có ca đã qua." => "No past shifts.",
        "Bị từ chối" => "Rejected",
        "Ra ca" => "Clock out",
        "Số giờ nghỉ" => "Leave hours",
        "Tổng trước khấu trừ" => "Gross pay",
        "Thù lao tích lũy tại chi nhánh" => "All-time commission at this clinic",
        "Quản lý chi nhánh" => "Clinic manager",
        "Vệ sinh viên nha khoa" => "Dental hygienist",
        "Lễ tân" => "Receptionist",
        "Thu ngân" => "Cashier",
        "Toàn thời gian" => "Full-time",
        "Bán thời gian" => "Part-time",
        "Cộng tác viên" => "Contractor",
        "Thực tập" => "Internship",
        "Tài khoản nhân viên" => "Staff accounts",
        "Thêm nhân viên" => "Add employee",
        "Vai trò tại chi nhánh" => "Roles at this clinic",
        "Tạo tài khoản" => "Create account",
        "Nhân viên tại " => "Employees at ",
        "Chưa có tài khoản thuộc phạm vi quản lý." => "No accounts within your scope.",
        "Ảnh đại diện" => "Profile photo",
        "Đã khóa" => "Locked",
        "Chờ đặt mật khẩu" => "Awaiting password setup",
        "Đang hoạt động" => "Active",
        "Hồ sơ nhân viên · " => "Employee profile · ",
        "Ảnh đại diện · tối đa 5 MiB" => "Profile photo · up to 5 MiB",
        "Lưu ảnh đại diện" => "Save profile photo",
        "Mã nhân viên" => "Employee code",
        "Chức danh" => "Job title",
        "Bộ phận" => "Department",
        "Hợp đồng" => "Contract",
        "Ngày vào làm" => "Start date",
        "Chưa cung cấp" => "Not provided",
        "Lưu hồ sơ nhân viên" => "Save employee profile",
        "Quyền tại chi nhánh khác · " => "Access to other clinics · ",
        "Hồ sơ nhân sự và lương vẫn ở chi nhánh chính. Thay đổi sẽ đăng xuất nhân viên khỏi mọi phiên." => {
            "Personnel records and payroll stay at the primary clinic. Changes sign the employee out of all sessions."
        }
        "Lưu quyền chi nhánh" => "Save clinic access",
        "Chi nhánh đã đóng" => "Clinic closed",
        "Thu hồi quyền tại " => "Revoke access to ",
        "Chi nhánh bổ sung" => "Additional clinic",
        "Chọn chi nhánh" => "Choose a clinic",
        "Cấp quyền chi nhánh" => "Grant clinic access",
        "Quản lý tài khoản" => "Manage account",
        "Đổi vai trò hoặc khóa tài khoản sẽ kết thúc các phiên đăng nhập." => {
            "Changing roles or locking the account ends all active sessions."
        }
        "Lưu vai trò" => "Save roles",
        "Cấp mã đặt mật khẩu" => "Issue password setup code",
        "Khóa tài khoản" => "Lock account",
        "Mở khóa tài khoản" => "Unlock account",
        "Đặt mật khẩu nhân viên" => "Staff password setup",
        "Trao riêng mã này cho nhân viên. Mã chỉ hiển thị một lần, dùng được trong 60 phút." => {
            "Share this code privately with the employee. It appears only once and expires in 60 minutes."
        }
        "Tại trang đăng nhập, chọn “Đặt mật khẩu bằng mã”." => {
            "On the sign-in page, select “Set password with a code”."
        }
        "Trở về danh sách" => "Back to list",
        "Lịch sử sơ đồ răng" => "Dental chart history",
        "Đặt lại riêng mốc " => "Reset only the stage ",
        "Tạo phiên bản trống cho mốc này. Giữ nguyên hai mốc khác và lịch sử." => {
            "Create a blank revision for this stage. Keep both other stages and all prior revisions."
        }
        "Đặt lại mốc này" => "Reset this stage",
        "Không có phiên bản trên trang này." => "No revisions on this page.",
        "Không có ghi nhận trên răng." => "No tooth findings.",
        _ => label,
    }
}
