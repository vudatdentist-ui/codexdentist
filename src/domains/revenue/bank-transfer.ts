// NAPAS VietQR format v1.0, section 5 (38/01 is itself a nested template),
// EMVCo Merchant-Presented QR v1.1 section 4.7.3 (CRC 1021, initial FFFF).
// https://vietqr.net/portal-service/download/documents/QR_Format_T%26C_v1.0_VN_092021.pdf
// Pure offline instructions. This module neither verifies a bank account nor moves money.
export const MAX_BANK_TRANSFER_VND = 499_999_999;
