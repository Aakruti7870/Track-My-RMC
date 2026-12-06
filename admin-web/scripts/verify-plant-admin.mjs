import { chromium, expect } from '@playwright/test';
import { createHmac, randomBytes } from 'node:crypto';
import { createServer } from 'node:http';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';
import {
  buildExpoEnv,
  cleanupChildren,
  isDiagnosticLine,
  positiveTimeoutMs,
  ready,
  sanitizeFailureMessage,
} from './lib/mobile-roles-harness.mjs';

assert.equal(process.env.GITHUB_ACTIONS, 'true');
assert.equal(process.env.APP_ENV, 'test');

const ADMIN_EMAIL = 'plant-admin-stage@trackmyrmc.invalid';
const PLANT_A_ID = '00000000-0000-4000-8000-00000000a001';
const PLANT_B_ID = '00000000-0000-4000-8000-00000000b001';
const ORDER_B_ID = '00000000-0000-4000-8000-00000000b101';
const root = fileURLToPath(new URL('../../', import.meta.url));

const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
function base32(bytes) {
  let bits = 0, value = 0, result = '';
  for (const byte of bytes) {
    value = (value << 8) | byte;
    bits += 8;
    while (bits >= 5) {
      bits -= 5;
      result += alphabet[(value >>> bits) & 31];
    }
  }
  return result;
}
let lastUsedTotpStep = -1n;
function nextTotp(secret) {
  let step = BigInt(Math.floor(Date.now() / 30000));
  if (step <= lastUsedTotpStep) {
    step = lastUsedTotpStep + 1n;
  }
  lastUsedTotpStep = step;
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(step);
  const mac = createHmac('sha1', secret).update(counter).digest();
  const offset = mac[19] & 15;
  return String((mac.readUInt32BE(offset) & 0x7fffffff) % 1000000).padStart(6, '0');
}

const authenticatorBytes = randomBytes(20);
const totpSecret = base32(authenticatorBytes);
const captureToken = randomBytes(32).toString('hex');
const deliveries = new Map();

async function takeOtp(destination) {
  assert.equal(destination, ADMIN_EMAIL);
  await expect.poll(() => deliveries.has(destination), { timeout: 30000 }).toBe(true);
  await expect.poll(() => new Promise((resolve, reject) => {
    const query = spawn('psql', [process.env.DATABASE_URL, '-XAtq', '-v', 'ON_ERROR_STOP=1', '-v', `destination=${destination}`], {
      stdio: ['pipe', 'pipe', 'ignore'],
    });
    let output = '';
    query.stdout.on('data', chunk => { output += chunk; });
    query.on('error', reject);
    query.on('close', status => status === 0 ? resolve(output.trim()) : reject(new Error('OTP fixture state query failed')));
    query.stdin.end("SELECT NOT EXISTS(SELECT 1 FROM otp_verifications WHERE destination=:'destination' AND is_pending);\n");
  }), { timeout: 30000 }).toBe('t');
  const code = deliveries.get(destination);
  deliveries.delete(destination);
  return code;
}

const sink = createServer(async (req, res) => {
  if (req.method !== 'POST' || req.url !== '/capture' || req.headers.authorization !== `Bearer ${captureToken}`) {
    res.writeHead(403).end();
    return;
  }
  try {
    let body = '';
    for await (const chunk of req) {
      body += chunk;
      if (body.length > 1024) throw new Error('Oversized fixture delivery');
    }
    const delivery = JSON.parse(body);
    assert.equal(delivery.destination, ADMIN_EMAIL);
    assert.match(delivery.otp, /^\d{6}$/);
    deliveries.set(delivery.destination, delivery.otp);
    res.writeHead(200, { 'Content-Type': 'application/json' }).end('{}');
  } catch {
    res.writeHead(400).end();
  }
});
await new Promise(resolve => sink.listen(8302, '127.0.0.1', resolve));

const children = [];
const startupDiagnostics = [];
function start(command, args, options = {}) {
  const child = spawn(command, args, {
    cwd: root,
    env: process.env,
    stdio: ['pipe', 'ignore', 'pipe'],
    detached: process.platform !== 'win32',
    ...options,
  });
  let partial = '';
  child.stderr.on('data', chunk => {
    partial += chunk;
    const lines = partial.split('\n');
    partial = lines.pop().slice(-1024);
    for (const line of lines) {
      if (isDiagnosticLine(line)) startupDiagnostics.push(line.trim());
    }
  });
  child.on('error', error => {
    const code = error?.code ? String(error.code) : 'SPAWN_ERROR';
    startupDiagnostics.push(`CI-FIXTURE: child_error=${code}`);
  });
  children.push(child);
  return child;
}

async function respectOtpCooldown() {
  console.log('RUN: waiting for OTP resend cooldown before replacement authentication');
  let remaining = Number(process.env.OTP_COOLDOWN_SECONDS || 60) * 1000 + 1000;
  while (remaining > 0) {
    const delay = Math.min(30000, remaining);
    await new Promise(resolve => setTimeout(resolve, delay));
    remaining -= delay;
  }
}

async function signInPlantAdminUi(page) {
  await page.getByTestId('login-plant-tab').click();
  await page.getByTestId('login-plant-email-input').fill(ADMIN_EMAIL);
  await page.getByTestId('login-plant-send-otp').click();
  const otpInput = page.getByTestId('login-plant-otp-input');
  await expect(otpInput).toBeEditable();
  const otp = await takeOtp(ADMIN_EMAIL);
  await otpInput.fill(otp, { force: true });
  const authenticatorInput = page.getByTestId('login-plant-authenticator-input');
  await expect(authenticatorInput).toBeEditable();
  await authenticatorInput.fill(nextTotp(authenticatorBytes), { force: true });
  await expect.poll(() => new URL(page.url()).pathname, { timeout: 60000 }).toMatch(/^\/plant-admin(\/|$)/);
}

let browser;
let activePage;
let phase = 'fixture startup';
const safeDiagnostics = [];
const safeSuccessfulPaths = new Set();

try {
  const api = start('cargo', ['run', '--manifest-path', 'backend/Cargo.toml', '--example', 'plant_admin_browser_fixture']);
  api.stdin.end(JSON.stringify({ capture_token: captureToken, totp_secret: totpSecret }));
  await ready('http://127.0.0.1:8301/health', api, {
    label: 'API fixture',
    requestTimeoutMs: 5000,
    deadlineMs: positiveTimeoutMs(process.env.FIXTURE_STARTUP_TIMEOUT_MS, 180000),
  });

  phase = 'Expo startup';
  const expoDeadlineMs = positiveTimeoutMs(process.env.EXPO_STARTUP_TIMEOUT_MS, 240000);
  start(
    process.execPath,
    ['node_modules/expo/bin/cli', 'start', '--web', '--localhost', '--port', '8081', '--max-workers', '2'],
    {
      cwd: fileURLToPath(new URL('../../frontend/', import.meta.url)),
      env: buildExpoEnv(process.env, 'http://127.0.0.1:8301'),
    },
  );
  await ready('http://127.0.0.1:8081', children[children.length - 1], {
    label: 'Expo dev server',
    requestTimeoutMs: Math.min(120000, expoDeadlineMs),
    deadlineMs: expoDeadlineMs,
  });

  browser = await chromium.launch(
    process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
      ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
      : {},
  );
  const context = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const page = await context.newPage();
  activePage = page;
  page.setDefaultTimeout(60000);

  let token = '';
  let currentIdentity;
  let expectingSessionReplacement = false;
  let awaitingAnonymousRefresh = true;
  const runtimeErrors = [];

  const isRefreshResponse = response =>
    response.url() === 'http://127.0.0.1:8301/api/auth/refresh' &&
    response.request().method() === 'POST';

  page.on('request', request => {
    if (request.url().startsWith('http://127.0.0.1:8301/api/')) {
      const auth = request.headers().authorization;
      if (auth?.startsWith('Bearer ')) token = auth.slice(7);
    }
  });
  page.on('pageerror', () => {
    runtimeErrors.push('Browser runtime error');
    safeDiagnostics.push('Browser runtime error');
  });
  page.on('response', async response => {
    if (!response.url().startsWith('http://127.0.0.1:8301/api/')) return;
    const path = new URL(response.url()).pathname;
    if (awaitingAnonymousRefresh && isRefreshResponse(response)) {
      awaitingAnonymousRefresh = false;
      return;
    }
    if (expectingSessionReplacement && response.status() === 401) return;
    if (response.status() >= 400) {
      safeDiagnostics.push(`${path}: ${response.status()}`);
      return;
    }
    safeSuccessfulPaths.add(path);
    if (path === '/api/me') {
      try {
        const identity = await response.json();
        if (!page.isClosed()) currentIdentity = identity;
      } catch {}
    }
  });

  phase = 'anonymous refresh check';
  const [anonymousRefresh] = await Promise.all([
    page.waitForResponse(isRefreshResponse, { timeout: 180000 }),
    page.goto('http://127.0.0.1:8081/login', { timeout: 180000 }),
  ]);
  assert.equal(anonymousRefresh.status(), 401);
  await expect(page.getByTestId('login-plant-tab')).toBeVisible({ timeout: 180000 });

  phase = 'Plant Admin OTP + TOTP login';
  await signInPlantAdminUi(page);
  await expect(page.getByTestId('staff-home-scroll')).toBeVisible();
  await expect(page.getByTestId('staff-home-hero-banner')).toBeVisible();
  await expect(page.getByTestId('staff-home-kpi-row')).toBeVisible();
  await expect.poll(() => currentIdentity?.role).toBe('admin');
  assert.equal(currentIdentity?.plant_id, PLANT_A_ID);
  await expect.poll(() => safeSuccessfulPaths.has('/api/staff/home')).toBe(true);
  assert.ok(token, 'Bearer token must be issued after MFA login');
  console.log('PASS: admin real Expo OTP + TOTP MFA login and /plant-admin landing');

  phase = 'Plant Admin Orders and Fleet tenant scoping';
  await page.getByTestId('tab-orders').click();
  await expect.poll(() => new URL(page.url()).pathname).toBe('/plant-admin/orders');
  const ordersView = page.getByTestId('staff-collection-orders');
  await expect(ordersView).toBeVisible();
  await expect(ordersView.getByText('ORD-PA-001')).toBeVisible();
  await expect(ordersView.getByText('ORD-PB-002')).toHaveCount(0);

  await page.getByTestId('tab-fleet').click();
  await expect.poll(() => new URL(page.url()).pathname).toBe('/plant-admin/fleet');
  const fleetView = page.getByTestId('staff-collection-fleet');
  await expect(fleetView).toBeVisible();
  await expect(fleetView.getByText('MH01PA1001')).toBeVisible();
  await expect(fleetView.getByText('MH02PB2002')).toHaveCount(0);

  phase = 'Plant Admin Operations & revoked module hiding';
  await page.goto('http://127.0.0.1:8081/plant-admin/operations');
  const opsView = page.getByTestId('plant-admin-operations');
  await expect(opsView).toBeVisible();
  await expect(opsView.getByText('Material Inventory', { exact: true })).toBeVisible();
  await expect(opsView.getByText('Other Expenses', { exact: true })).toHaveCount(0);

  await opsView.getByText('Material Inventory', { exact: true }).click();
  await expect.poll(() => new URL(page.url()).pathname).toBe('/business/inventory');
  await expect(page.getByText('OPC 53 Cement')).toBeVisible();
  await expect(page.getByText('Foreign Cement')).toHaveCount(0);
  console.log('PASS: admin UI hides revoked expenses and isolates Plant A vs Plant B records');

  phase = 'API authorization boundaries (denied module, Plant B, Control Center, Authority)';
  const apiChecks = [
    ['GET', `/api/ops/plants/${PLANT_A_ID}/expenses`, [403]],
    ['POST', `/api/ops/plants/${PLANT_A_ID}/expenses`, [403], { category: 'fuel', amount: 100 }],
    ['GET', `/api/master/plants/${PLANT_B_ID}/materials`, [403]],
    ['GET', `/api/business/plants/${PLANT_B_ID}/vehicles`, [403]],
    ['GET', `/api/ops/plants/${PLANT_B_ID}/purchases`, [403]],
    ['GET', `/api/staff/orders/${ORDER_B_ID}`, [403]],
    ['GET', '/api/plant-discovery/requests', [403]],
    ['GET', '/api/control-center/plants/master', [401, 403]],
    ['GET', '/api/authority/collections/customers', [401, 403]],
    ['GET', '/api/admin/service-enquiries', [401, 403]],
  ];
  for (const [method, path, expectedStatuses, payload] of apiChecks) {
    const reqOpts = { headers: { Authorization: `Bearer ${token}` } };
    if (payload) reqOpts.data = payload;
    const res = await (method === 'POST'
      ? context.request.post(`http://127.0.0.1:8301${path}`, reqOpts)
      : context.request.get(`http://127.0.0.1:8301${path}`, reqOpts));
    if (!expectedStatuses.includes(res.status())) {
      safeDiagnostics.push(`${method} ${path}: status=${res.status()} expected=${expectedStatuses.join('/')}`);
      assert.fail(`${method} ${path} returned unexpected status ${res.status()}`);
    }
  }
  console.log('PASS: admin denied module, cross-tenant Plant B, Control Center, and Authority routes return 403');

  phase = 'Plant Admin browser logout';
  await page.goto('http://127.0.0.1:8081/plant-admin/more');
  await page.getByTestId('logout-button').click();
  await expect(page.getByTestId('login-plant-tab')).toBeVisible();
  await expect.poll(() => safeSuccessfulPaths.has('/api/auth/logout')).toBe(true);
  const postLogoutMe = await context.request.get('http://127.0.0.1:8301/api/me', {
    headers: { Authorization: `Bearer ${token}` },
  });
  assert.ok([401, 403].includes(postLogoutMe.status()), 'Logged-out token must be rejected');
  console.log('PASS: admin UI logout revokes server session');

  phase = 'Plant Admin replacement-session eviction (401)';
  await respectOtpCooldown();
  await signInPlantAdminUi(page);
  await expect(page.getByTestId('staff-home-scroll')).toBeVisible();

  await respectOtpCooldown();
  const replacement = await browser.newContext();
  let freshToken = '';
  try {
    const sent = await replacement.request.post('http://127.0.0.1:8301/api/auth/otp/email/send', {
      data: { email: ADMIN_EMAIL },
    });
    assert.equal(sent.status(), 200);
    const otp2 = await takeOtp(ADMIN_EMAIL);
    const step1 = await replacement.request.post('http://127.0.0.1:8301/api/auth/otp/email/verify', {
      data: { email: ADMIN_EMAIL, otp: otp2 },
    });
    assert.equal(step1.status(), 200);
    const body1 = await step1.json();
    assert.equal(body1.status, 'MFA_REQUIRED');
    assert.ok(body1.challenge_token);
    const mfaRes = await replacement.request.post('http://127.0.0.1:8301/api/auth/staff/mfa/verify-totp', {
      data: { challenge_token: body1.challenge_token, code: nextTotp(authenticatorBytes) },
    });
    assert.equal(mfaRes.status(), 200);
    freshToken = (await mfaRes.json()).token;

    expectingSessionReplacement = true;
    await page.getByTestId('tab-orders').click();
    await expect(page.getByTestId('login-user-tab')).toBeVisible({ timeout: 30000 });
    await expect(page.getByText('This account was signed in on another device. Sign in again.', { exact: true })).toBeVisible();
    assert.equal(await page.evaluate(() => localStorage.getItem('tmrmc_token')), null);
    assert.equal(await page.evaluate(() => localStorage.getItem('tmrmc_refresh')), null);
    const logout2 = await replacement.request.post('http://127.0.0.1:8301/api/auth/logout', {
      headers: { Authorization: `Bearer ${freshToken}` },
      data: {},
    });
    assert.equal(logout2.status(), 200);
  } finally {
    await replacement.close();
  }
  console.log('PASS: admin replacement login forces previous Expo session 401 sign-out');

  assert.deepEqual(safeDiagnostics, [], 'Unexpected API or runtime failures during Plant Admin E2E');
  assert.deepEqual(runtimeErrors, [], 'Browser runtime failures');
  await context.close();
} catch (error) {
  let currentPath = 'unavailable';
  try {
    if (activePage && !activePage.isClosed()) currentPath = new URL(activePage.url()).pathname;
  } catch {}
  console.error(`FAIL: synthetic Plant Admin browser role phase=${phase} path=${currentPath}. No credential-bearing diagnostics retained.`);
  console.error(`Failure category: ${sanitizeFailureMessage(error)}`);
  for (const diagnostic of safeDiagnostics) console.error(diagnostic);
  console.error(`Completed API paths: ${[...safeSuccessfulPaths].join(', ')}`);
  for (const diagnostic of startupDiagnostics) console.error(diagnostic);
  process.exitCode = 1;
} finally {
  await browser?.close();
  await cleanupChildren(children);
  deliveries.clear();
  await new Promise(resolve => sink.close(resolve));
}
