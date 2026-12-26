//! The names the API gives to stored states; screens translate them.

use time::OffsetDateTime;

pub fn appointment_status_label(status: &str) -> &'static str {
    match status {
        "REQUESTED" => "Requested",
        "CONFIRMED" => "Confirmed",
        "ARRIVED" => "Arrived",
        "IN_CHAIR" => "In chair",
        "COMPLETED" => "Completed",
        "CANCELLED" => "Cancelled",
        "NO_SHOW" => "No-show",
        _ => "Confirmed",
    }
}

pub fn invoice_status_label(
    status: &str,
    due_date: OffsetDateTime,
    now: OffsetDateTime,
) -> &'static str {
    if status != "PAID" && status != "VOID" && due_date < now {
        return "Overdue";
    }
    match status {
        "DRAFT" => "Draft",
        "OPEN" => "Open",
        "PARTIAL" => "Partial",
        "PAID" => "Paid",
        "OVERDUE" => "Overdue",
        "VOID" => "Void",
        _ => "Open",
    }
}

pub fn treatment_status_label(status: &str) -> &'static str {
    match status {
        "DRAFT" => "Draft",
        "PRESENTED" => "Presented",
        "ACCEPTED" => "Accepted",
        "IN_PROGRESS" => "In progress",
        "COMPLETED" => "Completed",
        "DECLINED" => "Declined",
        _ => "Draft",
    }
}
