const actionNoticeErrorPattern =
  /denied|missing|bad|invalid|not-found|unavailable|unsupported|unreconciled|database|conflict|exists|empty|(?<!clinical-|c)locked|failed|error|expired|negative|unsigned|undelivered/i;
const actionNoticeSuccessPattern =
  /accepted|activated|adjusted|allocated|amended|approved|cancelled|clocked|commented|completed|confirmed|converted|created|deleted|disabled|generated|imported|invoiced|issued|locked|paid|printed|received|recorded|rejected|rescheduled|renewed|retried|saved|sent|signed|started|stopped|updated|uploaded|voided/i;

/** A refusal stays until it is dismissed; so does any result this list does not know. */
export function shouldKeepActionNotice(notice: string) {
  return actionNoticeErrorPattern.test(notice) || !actionNoticeSuccessPattern.test(notice);
}
