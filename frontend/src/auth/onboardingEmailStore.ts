// Short-lived in-memory handoff for OTP-verified work emails moving into
// Plant Owner onboarding, keeping PII out of browser URLs and history.
let pendingOnboardingEmail: string | null = null;

export function setPendingOnboardingEmail(email: string): void {
  const cleaned = email.trim().toLowerCase();
  pendingOnboardingEmail = cleaned || null;
}

export function consumePendingOnboardingEmail(): string {
  const value = pendingOnboardingEmail || "";
  pendingOnboardingEmail = null;
  return value;
}
