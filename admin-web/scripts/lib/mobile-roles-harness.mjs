export function positiveTimeoutMs(value, fallback) {
  const parsed = Number(value);
  return Number.isFinite(parsed) && parsed >= 5000 ? parsed : fallback;
}

export function buildExpoEnv(env = process.env, backendUrl = 'http://127.0.0.1:8301') {
  const expoEnv = {
    PATH: env.PATH,
    HOME: env.HOME,
    TMPDIR: env.TMPDIR,
    CI: 'true',
    EXPO_OFFLINE: '1',
    EXPO_NO_TELEMETRY: '1',
    EXPO_PUBLIC_BACKEND_URL: backendUrl,
    EXPO_PUBLIC_CROSS_ORIGIN_COOKIES: 'true',
  };
  if (env.__UNSAFE_EXPO_HOME_DIRECTORY) {
    expoEnv.__UNSAFE_EXPO_HOME_DIRECTORY = env.__UNSAFE_EXPO_HOME_DIRECTORY;
  }
  return expoEnv;
}

export function isDiagnosticLine(line) {
  return /^CI-FIXTURE: [a-z0-9=_ -]+$/i.test(String(line ?? '').trim());
}

export function sanitizeFailureMessage(error) {
  const message = String(error?.message ?? '');
  if (message.includes('strict mode violation')) return 'Ambiguous locator';
  if (message.includes('Timeout')) return 'Timeout';
  return 'Assertion or runtime failure';
}

export async function ready(
  url,
  child,
  {
    label = 'fixture',
    requestTimeoutMs = 5000,
    deadlineMs = 180000,
    pollIntervalMs = 1000,
    fetchImpl = fetch,
  } = {},
) {
  const startedAt = Date.now();
  const deadline = startedAt + deadlineMs;
  let lastStatus = 'unreachable';
  while (Date.now() < deadline) {
    if (child.exitCode !== null || child.signalCode !== null) {
      throw new Error(`${label} stopped unexpectedly (code=${child.exitCode}, signal=${child.signalCode})`);
    }
    const remainingMs = deadline - Date.now();
    const timeoutMs = Math.max(1000, Math.min(requestTimeoutMs, remainingMs));
    try {
      const response = await fetchImpl(url, { signal: AbortSignal.timeout(timeoutMs) });
      if (response.ok) return;
      lastStatus = `HTTP ${response.status}`;
    } catch (error) {
      lastStatus = error?.cause?.code || error?.name || 'request_error';
    }
    const retryWaitMs = Math.min(pollIntervalMs, Math.max(0, deadline - Date.now()));
    if (retryWaitMs > 0) {
      await new Promise(resolve => setTimeout(resolve, retryWaitMs));
    }
  }
  throw new Error(`${label} startup deadline exceeded (${lastStatus})`);
}

function sendSignal(child, signal, { platform, kill }) {
  if (!child?.pid || (child.exitCode !== null || child.signalCode !== null)) return;
  try {
    if (platform !== 'win32') kill(-child.pid, signal);
    else child.kill(signal);
  } catch (error) {
    if (error?.code === 'ESRCH') return;
    try {
      child.kill(signal);
    } catch {}
  }
}

export async function killChildTree(
  child,
  { platform = process.platform, kill = process.kill, graceMs = 1500 } = {},
) {
  if (!child || child.exitCode !== null || child.signalCode !== null || !child.pid) {
    return;
  }
  sendSignal(child, 'SIGTERM', { platform, kill });
  if (graceMs > 0 && typeof child.once === 'function') {
    await new Promise(resolve => {
      let settled = false;
      const done = () => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        if (typeof child.off === 'function') child.off('exit', done);
        else if (typeof child.removeListener === 'function') child.removeListener('exit', done);
        resolve();
      };
      const timer = setTimeout(done, graceMs);
      child.once('exit', done);
      if (child.exitCode !== null || child.signalCode !== null) done();
    });
  }
  if (child.exitCode === null && child.signalCode === null) {
    sendSignal(child, 'SIGKILL', { platform, kill });
  }
}

export async function cleanupChildren(children, options = {}) {
  const ordered = [...children].reverse();
  await Promise.allSettled(ordered.map(child => killChildTree(child, options)));
}
