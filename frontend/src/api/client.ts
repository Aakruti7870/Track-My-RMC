import { Platform } from "react-native";
import { publishSessionLoss } from "../auth/sessionEvents";
// API client for TrackMyRMC. Base URL from env; all routes under /api.
const RAW_BACKEND = (process.env.EXPO_PUBLIC_BACKEND_URL || process.env.EXPO_PUBLIC_API_URL)?.trim();
const REQUEST_TIMEOUT_MS = 30_000;

export type ApiError = { status: number; detail: string; error_code?: string };

export function isApiError(error: unknown): error is ApiError {
  return Boolean(
    error &&
      typeof error === "object" &&
      "status" in error &&
      typeof error.status === "number" &&
      "detail" in error &&
      typeof error.detail === "string",
  );
}

export function apiErrorDetail(error: unknown, fallback: string): string {
  return isApiError(error) && error.detail.trim() ? error.detail : fallback;
}

function apiBase(): string {
  if (!RAW_BACKEND) {
    throw {
      status: 0,
      detail: "TrackMyRMC backend is not configured for this build",
    } as ApiError;
  }

  let parsed: URL;
  try {
    parsed = new URL(RAW_BACKEND);
  } catch {
    throw { status: 0, detail: "TrackMyRMC backend URL is invalid" } as ApiError;
  }

  const localHost = ["localhost", "127.0.0.1", "10.0.2.2"].includes(parsed.hostname);
  if (parsed.protocol !== "https:" && !(parsed.protocol === "http:" && process.env.NODE_ENV !== "production" && localHost)) {
    throw {
      status: 0,
      detail: "TrackMyRMC backend must use HTTPS in production",
    } as ApiError;
  }

  if (parsed.username || parsed.password || parsed.search || parsed.hash) {
    throw { status: 0, detail: "TrackMyRMC backend URL must not include credentials, a query or a fragment" } as ApiError;
  }

  // Build from the parsed URL so queries/fragments cannot swallow API paths.
  // Accept either a backend origin or an API base, without /api/api 404s.
  const base = `${parsed.origin}${parsed.pathname}`.replace(/\/+$/, "");
  return base.endsWith("/api") ? base : `${base}/api`;
}

function validatedApiPath(path: string): string {
  if (
    !path.startsWith("/") ||
    path.startsWith("//") ||
    path.includes("#") ||
    path.includes("\\") ||
    /[\u0000-\u001F\u007F]/.test(path)
  ) {
    throw { status: 0, detail: "Invalid TrackMyRMC API path" } as ApiError;
  }

  const pathname = path.split("?", 1)[0];
  let decodedPathname: string;
  try {
    decodedPathname = decodeURIComponent(pathname);
  } catch {
    throw { status: 0, detail: "Invalid TrackMyRMC API path encoding" } as ApiError;
  }

  if (decodedPathname.split("/").some((segment) => segment === "." || segment === "..")) {
    throw { status: 0, detail: "Invalid TrackMyRMC API path" } as ApiError;
  }

  return path;
}

export type AuthSessionResponse = {
  access_token?: string;
  token: string;
  refresh_token?: string;
  token_type: string;
  expires_at: string;
  role: string;
  name: string;
};

export type OtpRequestResponse = {
  status: string;
  channel: string;
  expires_in?: number;
  email?: string;
  message?: string;
  dev_otp?: string;
  mfa_setup_required?: boolean;
  delivery?: { adapter: string; configured: boolean };
};

export type StaffMfaChallengeResponse = {
  registration_session?: { token: string; expires_in: number; request_number: string };
  status: "MFA_REQUIRED" | "MFA_ENROLLMENT_REQUIRED" | "ONBOARDING_REQUIRED";
  challenge_token: string;
  expires_in: number;
  email: string;
  mfa_setup_required: boolean;
  message: string;
};

export type StaffAuthMethodResponse = {
  status: "AUTHENTICATOR_REQUIRED" | "EMAIL_OTP_REQUIRED";
  email: string;
  method: "totp" | "email_otp";
  recovery_available?: boolean;
  message?: string;
};

export type MfaEnrollmentStartResponse = {
  status: "MFA_ENROLLMENT_STARTED";
  issuer: string;
  account: string;
  manual_key: string;
  otpauth_uri: string;
  qr_data_uri?: string | null;
  expires_in: number;
  recovery_codes: string[];
};

export type MfaEnrollmentConfirmResponse = {
  status: "MFA_ENABLED";
  recovery_codes: string[];
  challenge_token: string;
  message: string;
};

export type PlayReviewRole = "customer" | "plant_owner" | "driver";

type JsonBody = Record<string, unknown> | unknown[] | string | number | boolean | null;

function validationDetail(value: unknown): string | null {
  if (!Array.isArray(value)) return null;
  const messages = value
    .map((item) => {
      if (!item || typeof item !== "object") return null;
      const msg = "msg" in item && typeof item.msg === "string" ? item.msg : null;
      const loc = "loc" in item && Array.isArray(item.loc) ? item.loc.map(String).join(".") : null;
      return msg ? (loc ? `${loc}: ${msg}` : msg) : null;
    })
    .filter((item): item is string => Boolean(item));
  return messages.length ? messages.join("; ") : null;
}

function normalizeErrorDetail(body: unknown, status: number): string {
  // Never expose raw proxy/server HTML or infrastructure details to users.
  // A 5xx response is an availability failure and must be presented as a
  // controlled login/application message rather than a coding paragraph.
  if (status >= 500 && status <= 599) return "The service is temporarily unavailable. Please try again.";

  if (body && typeof body === "object") {
    if ("detail" in body) {
      if (typeof body.detail === "string" && body.detail.trim()) return body.detail;
      const detail = validationDetail(body.detail);
      if (detail) return detail;
    }
    if ("message" in body && typeof body.message === "string" && body.message.trim()) {
      return body.message;
    }
  }
  // Proxy error pages and plain-text infrastructure diagnostics are not UI copy.
  return `Request failed (${status})`;
}

async function readResponseBody(res: Response): Promise<unknown> {
  const raw = await res.text();
  if (!raw) return null;
  try {
    return JSON.parse(raw) as JsonBody;
  } catch {
    return raw;
  }
}

async function handle<T>(res: Response): Promise<T> {
  const body = await readResponseBody(res);
  if (!res.ok) {
    const errorCode = body && typeof body === "object" && "error_code" in body
      && typeof body.error_code === "string" ? body.error_code : undefined;
    throw { status: res.status, detail: normalizeErrorDetail(body, res.status), error_code: errorCode } as ApiError;
  }
  return body as T;
}

async function request<T>(
  path: string,
  options: {
    method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
    token?: string;
    body?: unknown;
    formData?: FormData;
    signal?: AbortSignal;
  } = {},
): Promise<T> {
  const safePath = validatedApiPath(path);
  const controller = new AbortController();
  let timedOut = false;
  const abortFromCaller = () => controller.abort();

  if (options.signal?.aborted) {
    controller.abort();
  } else {
    options.signal?.addEventListener("abort", abortFromCaller, { once: true });
  }

  const timeout = setTimeout(() => {
    timedOut = true;
    controller.abort();
  }, REQUEST_TIMEOUT_MS);
  const headers: Record<string, string> = { Accept: "application/json" };

  if (options.token) headers.Authorization = `Bearer ${options.token}`;
  if (options.body !== undefined && !options.formData) headers["Content-Type"] = "application/json";

  try {
    const res = await fetch(`${apiBase()}${safePath}`, {
      method: options.method ?? "GET",
      // Wildcard CORS responses cannot be read with credentialed requests.
      // Same-origin production keeps HttpOnly refresh cookies; preview web
      // deployments with wildcard CORS use non-credentialed API calls.
      credentials: Platform.OS === "web"
        && typeof window !== "undefined"
        && new URL(apiBase()).origin !== window.location.origin
        && process.env.EXPO_PUBLIC_CROSS_ORIGIN_COOKIES !== "true"
        ? "omit"
        : "include",
      headers,
      body: options.formData ?? (options.body === undefined ? undefined : JSON.stringify(options.body)),
      signal: controller.signal,
    });
    return await handle<T>(res);
  } catch (error) {
    if (isApiError(error)) {
      if (options.token && safePath !== "/me" && error.status === 401
          && ["SESSION_REPLACED", "SESSION_REVOKED"].includes(error.error_code || "")) {
        publishSessionLoss({ token: options.token, error });
      }
      throw error;
    }
    if (error instanceof Error && error.name === "AbortError") {
      if (options.signal?.aborted && !timedOut) {
        throw { status: 0, detail: "Request cancelled" } as ApiError;
      }
      throw {
        status: 0,
        detail: "Request timed out. Check your connection and try again.",
      } as ApiError;
    }
    throw {
      status: 0,
      detail: "Unable to reach the TrackMyRMC server. Check your connection and try again.",
    } as ApiError;
  } finally {
    clearTimeout(timeout);
    options.signal?.removeEventListener("abort", abortFromCaller);
  }
}

export async function apiPublicGet<T>(path: string): Promise<T> {
  return request<T>(path);
}

export async function apiPublicPost<T>(path: string, body?: unknown): Promise<T> {
  return request<T>(path, { method: "POST", body });
}

export async function requestOtp(identifier: string) {
  return apiPublicPost<OtpRequestResponse>("/auth/otp/whatsapp/send", { phone: identifier });
}

export async function verifyOtp(identifier: string, code: string) {
  return apiPublicPost<AuthSessionResponse>("/auth/otp/whatsapp/verify", { phone: identifier, otp: code });
}

export async function requestStaffOtp(identifier: string) {
  return apiPublicPost<OtpRequestResponse>("/auth/otp/email/send", { email: identifier });
}

export async function verifyStaffOtp(identifier: string, code: string) {
  return apiPublicPost<StaffMfaChallengeResponse>("/auth/otp/email/verify", { email: identifier, otp: code });
}

export async function staffAuthMethod(identifier: string) {
  return apiPublicPost<StaffAuthMethodResponse>("/auth/staff/mfa/method", { identifier });
}

export async function verifyStaffTotp(challengeToken: string, code: string) {
  return apiPublicPost<AuthSessionResponse>("/auth/staff/mfa/verify-totp", {
    challenge_token: challengeToken,
    code,
  });
}

export async function verifyStaffRecovery(challengeToken: string, recoveryCode: string) {
  return apiPublicPost<AuthSessionResponse>("/auth/staff/mfa/verify-recovery", {
    challenge_token: challengeToken,
    code: recoveryCode,
  });
}

export async function startStaffMfaEnrollment(challengeToken: string) {
  return apiPublicPost<MfaEnrollmentStartResponse>("/auth/staff/mfa/enroll/start", {
    challenge_token: challengeToken,
  });
}

export async function confirmStaffMfaEnrollment(challengeToken: string, code: string) {
  return apiPublicPost<MfaEnrollmentConfirmResponse>("/auth/staff/mfa/enroll/confirm", {
    challenge_token: challengeToken,
    code,
  });
}

export async function playReviewLogin(role: PlayReviewRole, accessCode: string) {
  return apiPublicPost<AuthSessionResponse>("/auth/play-review", {
    role,
    access_code: accessCode,
  });
}

export async function startGoogleStaffLogin() {
  return apiPublicGet<{ authorization_url: string }>("/auth/google/start");
}

export async function exchangeGoogleStaffCode(code: string) {
  return apiPublicPost<AuthSessionResponse>("/auth/google/exchange", { code });
}

export async function demoLogin(role: string) {
  return apiPublicPost<AuthSessionResponse>("/auth/demo-login", { role });
}

export async function refreshSession(refreshToken?: string): Promise<AuthSessionResponse> {
  // Browser refresh secret lives in a __Host- HttpOnly cookie; Android uses SecureStore.
  return apiPublicPost<AuthSessionResponse>("/auth/refresh", refreshToken ? { refresh_token: refreshToken } : {});
}

export async function apiGet<T>(path: string, token: string, signal?: AbortSignal): Promise<T> {
  return request<T>(path, { token, signal });
}

export async function apiPost<T>(path: string, token: string, body?: unknown): Promise<T> {
  return request<T>(path, { method: "POST", token, body });
}

export async function apiPut<T>(path: string, token: string, body?: unknown): Promise<T> {
  return request<T>(path, { method: "PUT", token, body });
}

export async function apiPatch<T>(path: string, token: string, body?: unknown): Promise<T> {
  return request<T>(path, { method: "PATCH", token, body });
}

export async function apiDelete<T>(path: string, token: string): Promise<T> {
  return request<T>(path, { method: "DELETE", token });
}

/** Upload a scanned certificate through the existing authenticated storage service.
 * Only file references owned by the submitting user can be linked to a profile.
 */
export async function apiUploadCertificate(token: string, file: File | { uri: string; type: string; name: string }): Promise<{ path: string }> {
  const body = new FormData();
  if (typeof File !== "undefined" && file instanceof File) {
    body.append("file", file);
  } else {
    body.append("file", file as unknown as Blob, file.name);
  }
  body.append("purpose", "plant_cert");
  // Use the same timeout, cookie policy, normalized errors and session-loss
  // handling as all other authenticated requests. The runtime sets the boundary.
  return request<{ path: string }>("/upload", { method: "POST", token, formData: body });
}
