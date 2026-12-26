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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    use time::macros::datetime;

    #[test]
    fn invoice_status_label_respects_overdue_and_terminal_states() {
        let now = datetime!(2026-05-10 10:00:00 UTC);
        let past = datetime!(2026-05-01 10:00:00 UTC);
        let future = datetime!(2026-05-20 10:00:00 UTC);

        assert_eq!(invoice_status_label("OPEN", past, now), "Overdue");
        assert_eq!(invoice_status_label("PARTIAL", past, now), "Overdue");
        assert_eq!(invoice_status_label("PAID", past, now), "Paid");
        assert_eq!(invoice_status_label("VOID", past, now), "Void");
        assert_eq!(invoice_status_label("OPEN", future, now), "Open");
        assert_eq!(invoice_status_label("DRAFT", future, now), "Draft");
    }

    #[test]
    fn treatment_status_labels_match_ts() {
        assert_eq!(treatment_status_label("DRAFT"), "Draft");
        assert_eq!(treatment_status_label("PRESENTED"), "Presented");
        assert_eq!(treatment_status_label("ACCEPTED"), "Accepted");
        assert_eq!(treatment_status_label("IN_PROGRESS"), "In progress");
        assert_eq!(treatment_status_label("COMPLETED"), "Completed");
        assert_eq!(treatment_status_label("DECLINED"), "Declined");
        assert_eq!(treatment_status_label("UNKNOWN"), "Draft");
    }
}
