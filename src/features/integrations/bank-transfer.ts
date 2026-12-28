export type BankAccountLabel = { id: string; bankName: string; lastDigits: string };
export type BankTransferSettings = {
  clinics: { id: string; name: string }[];
  canManageOrganization: boolean;
  isDemo: boolean;
  banks: string[];
  connections: { clinicId: string | null; configured: boolean; enabled: boolean; accounts: BankAccountLabel[]; updatedAt: string }[];
};
export type BankTransferInstructions = {
  accounts: BankAccountLabel[];
  accountId: string;
  payload: string;
  bankBin: string;
  bankName: string;
  accountNumber: string;
  recipientName: string;
  amount: number;
  balance: number | null;
  memo: string;
  generatedAt: string;
  bankAccountVerified: false;
};
