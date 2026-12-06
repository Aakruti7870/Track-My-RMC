import { chromium, expect } from '@playwright/test';
import { createHmac, randomBytes } from 'node:crypto';
import { createServer } from 'node:http';
import { readFile, mkdir } from 'node:fs/promises';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

// The real Expo UI, Rust router and disposable PostgreSQL database are used.
// Only delivery is replaced. All transient codes remain in process memory;
// No traces, response bodies or credential-bearing errors are saved. Screenshots
// are limited to the consent screen and synthetic post-login discovery fixtures.
assert.equal(process.env.GITHUB_ACTIONS, 'true');
assert.equal(process.env.APP_ENV, 'test');
const root = fileURLToPath(new URL('../../', import.meta.url));
const frontendRequire = createRequire(new URL('../../frontend/package.json', import.meta.url));
const typescript = frontendRequire('typescript');
const catalogSource = await readFile(new URL('../../frontend/src/navigation/moduleCatalog.ts', import.meta.url), 'utf8');
const transpiledCatalog = typescript.transpileModule(catalogSource, {
  compilerOptions: { module: typescript.ModuleKind.ES2022, target: typescript.ScriptTarget.ES2022 },
}).outputText;
const { modulesForRole } = await import(`data:text/javascript;base64,${Buffer.from(transpiledCatalog).toString('base64')}`);

const manifest = JSON.parse(await readFile(new URL('../../backend/tests/fixtures/staging_identities.json', import.meta.url)));
assert.equal(manifest.live_provider_delivery_allowed, false);
assert.equal(manifest.persistent_privileged_accounts_allowed, false);
const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
function base32(bytes) {
  let bits = 0, value = 0, result = '';
  for (const byte of bytes) {
    value = (value << 8) | byte;
    bits += 8;
    while (bits >= 5) { bits -= 5; result += alphabet[(value >>> bits) & 31]; }
  }
  return result;
}
function totp(secret) {
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30000)));
  const mac = createHmac('sha1', secret).update(counter).digest();
  const offset = mac[19] & 15;
  return String((mac.readUInt32BE(offset) & 0x7fffffff) % 1000000).padStart(6, '0');
}
const authenticators = new Map(manifest.users.filter(user => user.email).map(user => [user.role, randomBytes(20)]));
const captureToken = randomBytes(32).toString('hex');
const deliveries = new Map();
const approved = new Set(manifest.users.map(user => user.email ?? user.phone.replace(/^\+/, '')));
async function takeOtp(destination) {
  assert.ok(approved.has(destination));
  await expect.poll(() => deliveries.has(destination)).toBe(true);
  // The transport capture precedes the Rust transaction that makes the code usable.
  await expect.poll(() => new Promise((resolve, reject) => {
    const query = spawn('psql', [process.env.DATABASE_URL, '-XAtq', '-v', 'ON_ERROR_STOP=1', '-v', `destination=${destination}`], {
      stdio: ['pipe', 'pipe', 'ignore'],
    });
    let output = '';
    query.stdout.on('data', chunk => { output += chunk; });
    query.on('error', reject);
    query.on('close', status => status === 0 ? resolve(output.trim()) : reject(new Error('OTP fixture state query failed')));
    query.stdin.end("SELECT NOT EXISTS(SELECT 1 FROM otp_verifications WHERE destination=:'destination' AND is_pending);\n");
  })).toBe('t');
  const code = deliveries.get(destination);
  deliveries.delete(destination);
  return code;
}
const sink = createServer(async (req, res) => {
  if (req.method !== 'POST' || req.url !== '/capture' || req.headers.authorization !== `Bearer ${captureToken}`) {
    res.writeHead(403).end(); return;
  }
  try {
    let body = '';
    for await (const chunk of req) {
      body += chunk;
      if (body.length > 1024) throw new Error('Oversized fixture delivery');
    }
    const delivery = JSON.parse(body);
    assert.ok(approved.has(delivery.destination));
    assert.match(delivery.otp, /^\d{6}$/);
    deliveries.set(delivery.destination, delivery.otp);
    res.writeHead(200, { 'Content-Type': 'application/json' }).end('{}');
  } catch { res.writeHead(400).end(); }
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
      if (/^CI-FIXTURE: [a-z0-9=_ -]+$/i.test(line.trim())) startupDiagnostics.push(line.trim());
    }
  });
  child.on('error', error => {
    const code = error?.code ? String(error.code) : 'SPAWN_ERROR';
    startupDiagnostics.push(`CI-FIXTURE: child_error=${code}`);
  });
  children.push(child);
  return child;
}
function positiveTimeoutMs(value, fallback) {
  const parsed = Number(value);
  return Number.isFinite(parsed) && parsed >= 5000 ? parsed : fallback;
}
async function ready(url, child, { label = 'fixture', requestTimeoutMs = 5000, deadlineMs = 180000 } = {}) {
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
      const response = await fetch(url, { signal: AbortSignal.timeout(timeoutMs) });
      if (response.ok) return;
      lastStatus = `HTTP ${response.status}`;
    } catch (error) {
      lastStatus = error?.cause?.code || error?.name || 'request_error';
    }
    const retryWaitMs = Math.min(1000, Math.max(0, deadline - Date.now()));
    if (retryWaitMs > 0) await new Promise(resolve => setTimeout(resolve, retryWaitMs));
  }
  throw new Error(`${label} startup deadline exceeded (${lastStatus})`);
}
let browser;
let activeRole = 'startup', phase = 'fixture';
let safeDiagnostics = [];
let safeSuccessfulPaths = new Set();
async function respectOtpCooldown(){
  console.log('RUN: waiting for the real OTP resend cooldown before another authentication');
  let remaining=Number(process.env.OTP_COOLDOWN_SECONDS || 60)*1000+1000;
  while(remaining>0){const delay=Math.min(30000,remaining);await new Promise(resolve=>setTimeout(resolve,delay));remaining-=delay;}
}
try {
  const api = start('cargo', ['run', '--manifest-path', 'backend/Cargo.toml', '--example', 'mobile_browser_fixture']);
  api.stdin.end(JSON.stringify({ capture_token: captureToken, totp_secrets: Object.fromEntries([...authenticators].map(([role, bytes]) => [role, base32(bytes)])) }));
  await ready('http://127.0.0.1:8301/health', api, {
    label: 'API fixture',
    requestTimeoutMs: 5000,
    deadlineMs: positiveTimeoutMs(process.env.FIXTURE_STARTUP_TIMEOUT_MS, 180000),
  });
  phase = 'Expo startup';
  const expoEnv = {
    PATH: process.env.PATH,
    HOME: process.env.HOME,
    TMPDIR: process.env.TMPDIR,
    CI: 'true',
    EXPO_OFFLINE: '1',
    EXPO_NO_TELEMETRY: '1',
    EXPO_PUBLIC_BACKEND_URL: 'http://127.0.0.1:8301',
    EXPO_PUBLIC_CROSS_ORIGIN_COOKIES: 'true',
  };
  if (process.env.__UNSAFE_EXPO_HOME_DIRECTORY) {
    expoEnv.__UNSAFE_EXPO_HOME_DIRECTORY = process.env.__UNSAFE_EXPO_HOME_DIRECTORY;
  }
  const web = start(process.execPath, ['node_modules/expo/bin/cli', 'start', '--web', '--localhost', '--port', '8081', '--max-workers', '2'], {
    cwd: fileURLToPath(new URL('../../frontend/', import.meta.url)),
    env: expoEnv,
  });
  const expoDeadlineMs = positiveTimeoutMs(process.env.EXPO_STARTUP_TIMEOUT_MS, 240000);
  await ready('http://127.0.0.1:8081', web, {
    label: 'Expo dev server',
    requestTimeoutMs: Math.min(120000, expoDeadlineMs),
    deadlineMs: expoDeadlineMs,
  });
  browser = await chromium.launch(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE ? {executablePath:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE} : {});
  for (const user of manifest.users) {
    activeRole = user.role;
    assert.ok(!['admin', 'authority', 'central_admin'].includes(user.role));
    phase = 'login';
    const context = await browser.newContext({ viewport: { width: 390, height: 844 } });
    const page = await context.newPage();
    if (user.role === 'customer') {
      // Even an existing OS grant must not override the user's manual choice.
      await context.grantPermissions(['geolocation']);
      await context.setGeolocation({latitude:19.076,longitude:72.877});
      await page.addInitScript(() => {
        window.__tmLocationRequests = 0;
        const original = navigator.geolocation.getCurrentPosition.bind(navigator.geolocation);
        navigator.geolocation.getCurrentPosition = (...args) => {
          window.__tmLocationRequests++;
          return original(...args);
        };
      });
    }
    page.setDefaultTimeout(60000);
    const failures = [], runtimeErrors = [];
    const expiredAccessTokens = new Set();
    let secondTab;
    safeDiagnostics = failures;
    const successfulPaths = new Set();
    safeSuccessfulPaths = successfulPaths;
    let token;
    let currentIdentity;
    let expectingSessionReplacement=false;
    let awaitingAnonymousRefresh = true;
    const isRefreshResponse = response =>
      response.url() === 'http://127.0.0.1:8301/api/auth/refresh' &&
      response.request().method() === 'POST';
    page.on('request', request => {
      if (request.url().startsWith('http://127.0.0.1:8301/api/')) {
        const authorization = request.headers().authorization;
        if (authorization?.startsWith('Bearer ')) token = authorization.slice(7);
      }
    });
    page.on('pageerror', () => {
      runtimeErrors.push('Browser runtime error');
      failures.push('Browser runtime error');
    });
    page.on('response', async response => {
      if (!response.url().startsWith('http://127.0.0.1:8301/api/')) return;
      const path = new URL(response.url()).pathname;
      // The first refresh in this fresh context is asserted before sign-in below.
      if (awaitingAnonymousRefresh && isRefreshResponse(response)) {
        awaitingAnonymousRefresh = false;
        return;
      }
      if (path === '/api/me' && response.status() === 401
          && expiredAccessTokens.has(response.request().headers().authorization?.slice(7))) return;
      if (expectingSessionReplacement && response.status() === 401) return;
      if (response.status() >= 400) failures.push(`${path}: ${response.status()}`);
      else {
        successfulPaths.add(path);
        if (path === '/api/me') {
          try {
            const identity = await response.json();
            if (!page.isClosed()) currentIdentity = identity;
          } catch (error) {
            // Navigation/logout can discard a completed request's body before
            // this asynchronous observer reads it. The initial identity is still
            // required by expect.poll below; discard only this browser race.
            if (!/No data found for resource|Response body is not available|Target.*closed|has been closed/.test(String(error?.message))) {
              failures.push('/api/me: unreadable identity response');
            }
          }
        }
      }
    });
    const [anonymousRefresh] = await Promise.all([
      page.waitForResponse(isRefreshResponse, { timeout: 180000 }),
      page.goto('http://127.0.0.1:8081/login', { timeout: 180000 }),
    ]);
    assert.equal(anonymousRefresh.status(), 401, 'Anonymous session restoration must be rejected');
    assert.equal((await anonymousRefresh.json()).message, 'Refresh credential required');
    await expect(page.getByRole('tab', { name: 'USER LOGIN', exact: true })).toHaveAttribute('data-testid', 'login-user-tab', { timeout: 180000 });
    await expect(page.getByRole('tab', { name: 'PLANT STAFF', exact: true })).toHaveAttribute('data-testid', 'login-plant-tab');
    if (user.role === 'customer') {
      const card = page.getByTestId('login-card');
      const reviewer = card.getByRole('button', { name: 'Google Play Reviewer Access', exact: true });
      await expect(reviewer).toBeVisible();
      const bounds = await reviewer.boundingBox();
      const legal = await card.getByTestId('login-terms-link').boundingBox();
      const shell = await card.boundingBox();
      assert(bounds && legal && shell && bounds.height >= 44 && bounds.y + bounds.height <= legal.y,
        'Reviewer action must have a touch target above the legal links');
      assert(bounds.x >= shell.x && bounds.x + bounds.width <= shell.x + shell.width,
        'Reviewer action must fit inside the login card');
    }
    const destination = user.email ?? user.phone.replace(/^\+/, '');
    if (user.email) {
      await page.getByTestId('login-plant-tab').click();
      await page.getByTestId('login-plant-email-input').fill(user.email);
      await page.getByTestId('login-plant-send-otp').click();
    } else {
      await page.getByTestId('login-mobile-input').fill(user.phone);
      await page.getByRole('button', { name: 'Continue Securely', exact: true }).click();
    }
    const otpInput = page.getByTestId(user.email ? 'login-plant-otp-input' : 'login-user-otp-input');
    phase = 'email/WhatsApp OTP';
    await expect(otpInput).toBeEditable();
    const otp = await takeOtp(destination);
    await otpInput.fill(otp, { force: true });
    if (user.email) {
      phase = 'authenticator';
      const authenticatorInput = page.getByTestId('login-plant-authenticator-input');
      await expect(authenticatorInput).toBeEditable();
      await authenticatorInput.fill(totp(authenticators.get(user.role)), { force: true });
    }
    const rolePath = user.alias ?? user.role;
    phase = 'role navigation';
    await page.waitForURL(url => url.pathname === `/${rolePath}` || url.pathname === `/${rolePath}/`);
    if (user.role === 'customer') {
      phase = 'post OTP native permissions are on demand';
      // The combined permission screen must not block the dashboard.
      await expect(page.getByTestId('permission-introduction')).not.toBeVisible();
      await expect(page.getByTestId('customer-home-scroll')).toBeVisible();
      await mkdir(new URL('../../artifacts/customer-experience/',import.meta.url),{recursive:true});
      await page.screenshot({path:new URL('../../artifacts/customer-experience/dashboard-mobile.png',import.meta.url).pathname});
    }
    phase = 'dashboard';
    const summary = user.role === 'customer' ? 'customer-home-scroll' : `${['plant_owner', 'driver'].includes(user.role) ? rolePath : 'staff'}-home-summary`;
    await expect(page.getByTestId(summary)).toBeVisible();
    await expect.poll(() => currentIdentity?.role).toBe(user.role);
    const homePath = user.role === 'plant_owner'
      ? `/api/plant-operations/${currentIdentity.plant_id}/pipeline`
      : `/api/${['customer', 'driver'].includes(user.role) ? rolePath : 'staff'}/home`;
    await expect.poll(() => successfulPaths.has(homePath)).toBe(true);
    assert.ok(currentIdentity.name && token);
    if (user.role === 'customer') {
      phase = 'automatic nearby discovery with optional location off';
      await page.getByTestId('tab-supply').click();
      await page.getByTestId('customer-directory-plant-map').click();
      await expect(page.getByTestId('plants-list')).toBeVisible();
      await expect.poll(() => successfulPaths.has('/api/customer/plants/search')).toBe(true);
      await expect(page.getByRole('button',{name:'Show Browser staging plant on map',exact:true})).toBeVisible();
      assert.equal(await page.evaluate(() => window.__tmLocationRequests),0,'Manual preference must prevent automatic GPS even with an OS grant');
      await page.screenshot({path:new URL('../../artifacts/customer-experience/plants-mobile.png',import.meta.url).pathname});
      await page.reload();
      await expect(page.getByTestId('plants-list')).toBeVisible();
      await expect(page.getByTestId('permission-introduction')).not.toBeVisible();
      phase = 'four-field search: open filters';
      await page.getByRole('button',{name:'Location filters',exact:true}).click();
      phase = 'four-field search: validate filter fields';
      for (const field of ['State','District','Taluka','City']) {
        await expect(page.getByTestId('plants-filter-' + field.toLowerCase())).toBeVisible();
      }
      // Removed legacy manual-site, grade/radius and Apply/Clear controls must stay absent.
      for (const label of ['Use this site','Apply','Clear Filters','Find this location','All registered plants']) {
        await expect(page.getByRole('button',{name:label,exact:true})).toHaveCount(0);
      }
      // Real Google geocoding is not needed in a self-contained CI fixture.
      // Intercept only geocoding; the resulting registered-plant search must
      // still use the real Rust API and PostgreSQL records.
      phase = 'four-field search: install geocoding fixture';
      await page.route('**/api/customer/plants/locate',route => route.fulfill({
        status:200,
        contentType:'application/json',
        body:JSON.stringify({lat:19.076,lng:72.877,label:'Mumbai, Maharashtra, India'}),
      }));
      // Browser fixture intentionally has no paid Google Places key. Keep
      // live-provider calls mocked while registered-plant searches remain real.
      await page.route('**/api/customer/plants/google-nearby',route => route.fulfill({
        status:200,
        contentType:'application/json',
        body:JSON.stringify({places:[],source:'google_places',attribution:'Google Maps',radius_km:50}),
      }));
      phase = 'four-field search: await API search with state and coordinates';
      const filteredGeoSearch = page.waitForResponse(response => {
        if (new URL(response.url()).pathname !== '/api/customer/plants/search' || response.status() !== 200) return false;
        const body = response.request().postDataJSON();
        return body?.state === 'Maharashtra' && body?.lat === 19.076 && body?.lng === 72.877;
      });
      phase = 'four-field search: enter Maharashtra';
      await page.getByTestId('plants-filter-state').fill('Maharashtra');
      phase = 'four-field search: await geocoded registered-plant response';
      const geoResult = await (await filteredGeoSearch).json();
      const returned = geoResult.plants.find(plant => plant.name === 'Browser staging plant');
      assert.ok(returned?.id, 'The state-filtered API must return the fixture plant');
      phase = 'four-field search: verify returned plant card';
      await page.getByRole('button',{name:'Hide location filters',exact:true}).click();
      const plantCard = page.getByTestId(`nearby-plant-${returned.id}`);
      await expect(plantCard.getByRole('button',{name:'Show Browser staging plant on map',exact:true})).toBeVisible();
      await plantCard.getByRole('button',{name:'Plant Profile',exact:true}).click();
      await expect(page.getByRole('button',{name:'Close details',exact:true})).toBeVisible();
      await page.getByRole('button',{name:'Close details',exact:true}).click();
      await expect(page.getByRole('button',{name:'Close details',exact:true})).not.toBeVisible();
      await page.setViewportSize({width:1280,height:900});
      await expect(plantCard).toBeVisible();
      await page.screenshot({path:new URL('../../artifacts/customer-experience/plants-desktop.png',import.meta.url).pathname});
      await page.setViewportSize({width:390,height:844});
      phase = 'browser permission revocation drops GPS coordinates';
      const preference = await context.request.put('http://127.0.0.1:8301/api/me/permission-consent',{headers:{Authorization:`Bearer ${token}`},data:{version:1,location_choice:'granted',notification_choice:'manual'}});
      assert.equal(preference.status(),200);
      const gpsSearch = page.waitForResponse(response => new URL(response.url()).pathname === '/api/customer/plants/search' && response.status()===200 && response.request().postDataJSON()?.lat != null);
      await page.reload();
      await gpsSearch;
      await expect.poll(() => page.evaluate(() => window.__tmLocationRequests)).toBeGreaterThan(0);
      const noLocationSearch = page.waitForResponse(response => {
        if (new URL(response.url()).pathname !== '/api/customer/plants/search' || response.status() !== 200) return false;
        return response.request().postDataJSON()?.lat == null;
      });
      await context.clearPermissions();
      await noLocationSearch;
      await expect(page.getByRole('button',{name:'Enable Location',exact:true})).toBeVisible();
      phase = 'network unavailable and retry recovery';
      await context.setOffline(true);
      await page.getByTestId('plants-search').fill('network-outage-regression');
      await expect(page.getByTestId('error-view')).toBeVisible();
      await context.setOffline(false);
      await page.getByTestId('retry-button').click();
      await expect(page.getByTestId('plants-search')).toBeVisible();
      await page.getByTestId('plants-search').fill('');
      await expect(page.getByRole('button',{name:'Show Browser staging plant on map',exact:true})).toBeVisible();
      phase = 'owned active delivery tracking and browser back';
      const ordersResponse = await context.request.get('http://127.0.0.1:8301/api/customer/orders',{headers:{Authorization:`Bearer ${token}`}});
      assert.equal(ordersResponse.status(),200);
      const ownedOrders = await ordersResponse.json();
      const activeDelivery = ownedOrders.orders.find(order => order.status === 'EN_ROUTE');
      assert.ok(activeDelivery);
      await page.goto(`http://127.0.0.1:8081/track/${activeDelivery.id}`);
      await expect(page.getByText('Mixer location',{exact:true})).toBeVisible();
      await expect(page.getByText('CI-MOBILE-TM',{exact:true}).first()).toBeVisible();
      await page.screenshot({path:new URL('../../artifacts/customer-experience/tracking-mobile.png',import.meta.url).pathname});
      await page.goBack();
      await expect(page.getByTestId('plants-list')).toBeVisible();
      await expect(page.getByTestId('permission-introduction')).not.toBeVisible();
      await page.getByTestId('tab-home').click();
    }
    if (user.role !== 'customer') assert.ok(currentIdentity.plant_id);
    phase = 'role module discovery';
    // Verify the rendered Expo menu against the same typed catalog that CI
    // checks for existing routes. Do not capture response bodies or credentials.
    if (user.role === 'customer') {
      await expect(page.getByTestId('home-quick-actions')).toBeVisible();
      // Customer Notifications are accessed from the Home header, not More.
      await expect(page.getByTestId('notifications-bell')).toBeVisible();
      await page.getByTestId('tab-account').click();
      await expect(page.getByTestId('tab-account')).toHaveAttribute('aria-selected', 'true');
    }
    // Verify each unique module destination across the redesigned tab surfaces.
    // The old single-page catalog assertion must not duplicate Home cards.
    // The dispatcher fixture has neither a plant_reports nor a workforce grant.
    const disabledKeys = user.role === 'dispatcher' ? ['business-reports', 'business-attendance'] : [];
    const visibleKeys = user.role === 'customer'
      ? ['account-deletion', 'customer-support']
      : modulesForRole(user.role).map(module => module.key)
        .filter(key => key !== 'notifications' && !disabledKeys.includes(key));
    // Staff and Driver notifications are exclusively in the shared header.
    if (user.role !== 'customer') await expect(page.getByTestId('operational-notifications')).toBeVisible();
    const visibleModuleCards = async (locator = page, prefix = 'role-module-') => {
      const cards = locator.locator(`[data-testid^="${prefix}"]:not([data-testid="role-module-directory"])`)
        .filter({ visible: true });
      return cards.evaluateAll((nodes, prefixLength) =>
        nodes.map(node => node.getAttribute('data-testid').slice(prefixLength)), prefix.length);
    };
    const roleModulesPage = page.getByTestId('role-modules-page');
    async function openSection(link, category) {
      await link.click();
      await expect(page.getByRole('heading', { name: category, exact: true }).filter({ visible: true })).toBeVisible();
      await expect(roleModulesPage).toBeVisible();
    }
    async function returnFromSection() {
      await page.getByTestId('role-modules-back').click();
      await expect(roleModulesPage).not.toBeVisible();
      await expect(page.getByTestId(summary)).toBeVisible();
    }
    if (user.role === 'plant_owner') {
      phase = 'owner Home shortcuts and Load Pipeline';
      await expect(page.getByTestId('owner-quick-access').locator('[data-testid^="owner-shortcut-"]')).toHaveCount(5);
      const homeKeys = await page.getByTestId('owner-quick-access').locator('[data-testid^="owner-shortcut-"]').filter({ visible: true })
        .evaluateAll(nodes => nodes.map(node => node.getAttribute('data-testid').slice('owner-shortcut-'.length)));
      assert.deepEqual(new Set(homeKeys), new Set([
        'owner-orders', 'business-inventory', 'business-reports', 'business-fleet', 'business-quotations',
      ]), 'Owner Home must expose the five current role shortcuts');
      await expect(page.getByTestId('plant-load-pipeline')).toBeVisible();
      await expect(page.locator('[data-testid^="owner-metric-"]')).toHaveCount(0);
      for (const id of ['owner-shortcut-insights', 'home-modules-owner-commercial', 'home-modules-owner-workforce', 'role-module-owner-drivers']) {
        await expect(page.getByTestId(id)).toHaveCount(0);
      }

      phase = 'owner Operations tab';
      await page.getByTestId('tab-operations').click();
      await expect(page.getByTestId('owner-native-automation-center')).toBeVisible();
      await expect(page.getByTestId('owner-operations-team')).toBeVisible();
      const ownerRegisters = page.getByTestId('owner-operations-registers');
      await expect(ownerRegisters.getByRole('button')).toHaveCount(14);
      await expect(ownerRegisters.getByRole('button', { name: 'Raw Material Purchases', exact: true })).toBeVisible();
      await expect(page.getByRole('button', { name: 'WhatsApp Dispatch settings', exact: true })).toBeVisible();
      await expect(page.getByTestId('owner-operations-module-directory')).toHaveCount(0);
      await expect(page.getByText('Review tasks', { exact: true })).toHaveCount(0);
      await expect(page.getByText(/^Recent automation:/)).toHaveCount(0);
      phase = 'owner Business results';
      await page.getByTestId('tab-business').click();
      await expect(page.getByTestId('owner-business-results').getByText('Invoices issued', { exact: true })).toBeVisible();
      await expect.poll(() => successfulPaths.has(`/api/owner/plants/${currentIdentity.plant_id}/business-summary`)).toBe(true);
      await page.getByTestId('owner-business-card-purchase').click();
      phase = 'owner RMC Costing sources';
      const costingButton = page.getByTestId('owner-business-results').getByRole('button', { name: 'RMC Costing', exact: true });
      await expect(costingButton).toHaveAttribute('aria-expanded', 'false');
      await costingButton.click();
      await expect(costingButton).toHaveAttribute('aria-expanded', 'true');
      const plantId = currentIdentity.plant_id;
      const costingSources = [
        `/api/master/plants/${plantId}/mix-designs`,
        `/api/business/plants/${plantId}/materials`,
        `/api/ops/plants/${plantId}/purchases`,
      ];
      await expect.poll(() => costingSources.every(path => successfulPaths.has(path))).toBe(true);
      await expect(page.getByText('No active mix designs for this plant.', { exact: true })).toBeVisible();
      await costingButton.click();
      await expect(costingButton).toHaveAttribute('aria-expanded', 'false');
      phase = 'owner More navigation';
      await page.getByTestId('tab-more').click();
      phase = 'owner More account and access';
      await expect(page.getByTestId('role-module-directory')).toBeVisible();
      const ownerMoreDirectory = page.getByTestId('role-module-directory');
      await expect(ownerMoreDirectory.locator('[data-testid^="role-module-"]')).toHaveCount(4);
      await expect(page.getByTestId('owner-staff-module-access')).toBeVisible();
      await expect(page.getByTestId('owner-permission-settings')).toBeVisible();
      await expect(page.getByTestId('owner-workforce-directory')).toBeVisible();
      await expect(page.getByTestId('owner-support')).toBeVisible();
      await expect(page.getByTestId('owner-logout')).toBeVisible();
      const moreKeys = await visibleModuleCards(ownerMoreDirectory);
      assert.deepEqual(new Set(moreKeys), new Set(['account-kyc', 'owner-premium', 'public-plant-profile', 'business-profile']));
    } else if (user.role === 'customer') {
      await expect(page.getByTestId('role-module-directory')).toBeVisible();
      for (const key of visibleKeys) await expect(page.getByTestId('role-module-' + key)).toBeVisible();
    } else if (user.role === 'driver') {
      phase = 'driver Quick Access';
      const quickAccess = page.getByTestId('home-modules-driver-quick-access');
      await expect(quickAccess.getByRole('heading', { name: 'Quick Access', exact: true })).toBeVisible();
      assert.deepEqual(await visibleModuleCards(quickAccess, 'driver-shortcut-'),
        ['driver-trips', 'driver-attendance', 'shift-roster', 'my-payslip']);
      phase = 'driver Workforce preview and See All';
      const preview = page.getByTestId('home-modules-driver-workforce');
      await expect(preview.getByTestId('role-module-workforce')).toBeVisible();
      assert.deepEqual(await visibleModuleCards(preview), ['workforce']);
      await openSection(preview.getByTestId('home-see-all-driver-workforce'), 'Workforce');
      assert.deepEqual(new Set(await visibleModuleCards(roleModulesPage)),
        new Set(['driver-attendance', 'workforce', 'shift-roster', 'my-payslip']));
      await returnFromSection();
      phase = 'driver Trips See All';
      await page.getByTestId('home-see-all-driver-trips').click();
      await expect(page.getByTestId('driver-trips-list')).toBeVisible();
      assert.ok(successfulPaths.has('/api/driver/trips'));
      phase = 'driver More navigation';
      await page.getByTestId('tab-more').click();
      await expect(page.getByTestId('tab-more')).toHaveAttribute('aria-selected', 'true');
      phase = 'driver More module discovery';
      const driverDirectory = page.getByTestId('role-module-directory').filter({ visible: true });
      await expect(driverDirectory).toBeVisible();
      const driverKeys = await visibleModuleCards(driverDirectory);
      assert.equal(new Set(driverKeys).size, driverKeys.length, 'Driver More must not duplicate module cards');
      assert.deepEqual(new Set(driverKeys), new Set(visibleKeys),
        'All authorized driver modules must be discoverable exactly once on More');
    } else {
      const nativeTabKeys = {
        admin: ['admin-orders', 'admin-fleet'],
        dispatcher: ['dispatcher-queue', 'dispatcher-fleet'],
        operator: ['operator-production'],
        supervisor: ['supervisor-operations', 'supervisor-incidents'],
        accountant: ['accountant-billing', 'accountant-ledger'],
        quality_engineer: ['engineer-quality'],
        fleet_manager: ['fleet-manager-fleet', 'fleet-manager-drivers'],
        store_manager: ['store-manager-stock'],
      }[user.role] ?? [];
      const personalKeys = ['public-plant-profile', 'my-payslip'];
      const expectedHome = modulesForRole(user.role).filter(({ key }) =>
        visibleKeys.includes(key) && !nativeTabKeys.includes(key) && !personalKeys.includes(key));
      const staffHome = page.getByTestId('staff-home-scroll');
      phase = 'staff Home permission resolution';
      await expect.poll(() => successfulPaths.has('/api/staff/module-permissions')).toBe(true);

      const quickAccess = staffHome.getByTestId('home-modules-quick-access');
      phase = 'staff Quick Access';
      await expect(quickAccess.getByRole('heading', { name: 'Quick Access', exact: true })).toBeVisible();
      await expect.poll(async () => (await visibleModuleCards(quickAccess)).length).toBe(Math.min(4, expectedHome.length));
      const quickKeys = await visibleModuleCards(quickAccess);
      const allowedHomeKeys = new Set(expectedHome.map(({ key }) => key));
      assert.equal(new Set(quickKeys).size, quickKeys.length, 'Staff Quick Access repeats a shortcut');
      assert(quickKeys.every(key => allowedHomeKeys.has(key)), 'Staff Quick Access exposes a shortcut outside effective permissions');

      const remaining = expectedHome.filter(({ key }) => !quickKeys.includes(key));
      const categories = [...new Set(remaining.map(({ group }) => group))];
      await expect(staffHome.locator('[data-testid^="home-modules-"]')).toHaveCount(categories.length + 1);
      const homeKeys = new Set(quickKeys);
      const previewKeysSeen = new Set(quickKeys);
      for (const category of categories) {
        const slug = category.toLowerCase();
        const preview = staffHome.getByTestId(`home-modules-${slug}`);
        const categoryKeys = expectedHome.filter(({ group }) => group === category).map(({ key }) => key);
        const remainingKeys = remaining.filter(({ group }) => group === category).map(({ key }) => key);
        phase = `staff ${category} preview`;
        await expect.poll(async () => (await visibleModuleCards(preview)).length).toBe(Math.min(4, remainingKeys.length));
        const previewKeys = await visibleModuleCards(preview);
        for (const key of previewKeys) {
          assert(remainingKeys.includes(key), `${category} Home exposes a shortcut outside the role's section`);
          assert(!previewKeysSeen.has(key), `${category} Home repeats shortcut ${key}`);
          previewKeysSeen.add(key);
          homeKeys.add(key);
        }
        const seeAll = preview.getByTestId(`home-see-all-${slug}`);
        if (categoryKeys.length <= 2) {
          await expect(seeAll).toHaveCount(0);
          continue;
        }
        phase = `staff ${category} See All`;
        await openSection(seeAll, category);
        await expect(roleModulesPage.getByText('Checking staff permissions…', { exact: true })).not.toBeVisible();
        await expect.poll(async () => (await visibleModuleCards(roleModulesPage)).length).toBe(categoryKeys.length);
        const fullKeys = await visibleModuleCards(roleModulesPage);
        assert.deepEqual(new Set(fullKeys), new Set(categoryKeys), `${category} directory must reflect effective permissions`);
        const search = roleModulesPage.getByTestId('staff-module-search');
        await search.fill('no-module-matches-this-test');
        await expect(roleModulesPage.getByText('No modules match this filter or your current access.')).toBeVisible();
        await expect.poll(async () => (await visibleModuleCards(roleModulesPage)).length).toBe(0);
        fullKeys.forEach(key => homeKeys.add(key));
        await returnFromSection();
      }
      phase = 'staff More account-only inventory';
      await page.getByTestId('tab-more').click();
      const moreDirectory = page.locator('[data-testid="role-module-directory"]:has([data-testid="staff-module-search"])')
        .filter({ visible: true });
      await expect(moreDirectory).toBeVisible();
      await expect.poll(async () => (await moreDirectory.innerText()).includes('Checking staff permissions…')).toBe(false);
      const moreKeys = await visibleModuleCards(moreDirectory);
      assert(moreKeys.every(key => personalKeys.includes(key)),
        'Staff More must contain only personal/account destinations');
      const rendered = [...nativeTabKeys, ...homeKeys, ...moreKeys];
      assert.equal(new Set(rendered).size, rendered.length, 'Staff module cards must not repeat');
      assert.deepEqual(new Set(rendered), new Set(visibleKeys),
        'Effective staff module catalog must be discoverable across native tabs, Home and More');
      for (const key of disabledKeys) assert(!rendered.includes(key), 'Restricted module leaked: ' + key);
    }
    if (user.role === 'plant_owner') {
      phase = 'Owner staff slots and Manager delegation';
      await page.goto('http://127.0.0.1:8081/business/staff');
      await expect(page.getByText('Seven employee role slots', {exact:true})).toBeVisible();
      for (const role of ['dispatcher','operator','supervisor','accountant','quality_engineer','fleet_manager','store_manager']) {
        await expect(page.getByTestId('staff-record-'+role)).toBeVisible();
      }
      const supervisor=page.getByTestId('staff-record-supervisor');
      await supervisor.getByRole('button',{name:'Appoint Plant Manager',exact:true}).click();
      await expect(supervisor.getByRole('button',{name:'Revoke Manager Delegation',exact:true})).toBeVisible();
      await supervisor.getByRole('button',{name:'Revoke Manager Delegation',exact:true}).click();
      await expect(supervisor.getByRole('button',{name:'Appoint Plant Manager',exact:true})).toBeVisible();
      await page.getByRole('button',{name:'Configure employee module permissions',exact:true}).click();
      phase='Owner five-action permission editor';
      await expect(page.getByTestId('save-staff-permissions')).toBeVisible();
      await page.getByText('Staging dispatcher · dispatcher',{exact:true}).click();
      await expect(page.getByTestId('permission-dispatch_queue-create')).toBeVisible();
      await expect(page.getByTestId('permission-dispatch_queue-export')).toBeVisible();
      await page.goto('http://127.0.0.1:8081/owner/more');
      console.log('PASS: real Expo Owner seven-slot directory, Manager appointment/revocation and five-action permission editor');
    }
    if (user.role === 'customer') {
      await expect(page.getByTestId('role-module-directory').locator('[data-testid^="role-module-"]')).toHaveCount(2);
      await expect(page.getByTestId('role-module-notifications')).toHaveCount(0);
      await expect(page.getByText('All Customer Modules', { exact: true })).toHaveCount(0);
    }
    if (user.role === 'customer') {
      await page.getByText('Home', { exact: true }).last().click();
      await expect(page.getByTestId('customer-home-scroll')).toBeVisible();
    }
    if (user.role === 'customer') {
      phase = 'orders';
      await page.getByText('Orders', { exact: true }).last().click();
      await expect(page.getByTestId('orders-list')).toBeVisible();
      await expect(page.getByText('Browser site', { exact: true }).first()).toBeVisible();
      assert.ok(successfulPaths.has('/api/customer/orders'));
      phase = 'project hub: open Plan';
      await page.getByTestId('tab-plan').click();
      await page.getByTestId('customer-directory-projects').click();
      phase = 'project hub: route navigation';
      await page.waitForURL(url => url.pathname === '/customer/projects' || url.pathname === '/customer/projects/');
      phase = 'project hub: route heading';
      await expect(page.getByTestId('project-hub-heading')).toBeVisible();
      phase = 'project hub: authorized API';
      await expect.poll(() => successfulPaths.has('/api/customer/project-sites')).toBe(true);
      phase = 'project hub: return to Plan';
      // The native header back button uses expo-router's history, which is
      // not necessarily equivalent to browser history in Expo web tests.
      await page.getByTestId('project-hub-back').click();
      await expect(page.getByTestId('customer-plan')).toBeVisible();
      await page.getByTestId('tab-home').click();
      phase = 'support create';
      await page.getByTestId('header-help').click();
      await page.getByTestId('customer-support-open-center').click();
      await page.getByTestId('support-category-GENERAL').click();
      await page.getByTestId('support-choice-other').click();
      await page.getByTestId('support-message').fill('Synthetic browser issue');
      const created = page.waitForResponse(response => new URL(response.url()).pathname === '/api/assistant/support' && response.request().method() === 'POST');
      await page.getByTestId('support-escalate').click();
      const supportResponse = await created;
      assert.equal(supportResponse.status(), 200);
      const supportCase = (await supportResponse.json()).case_id;
      await expect(page.getByTestId('support-case-confirmation')).toBeVisible();
      await page.getByTestId(`support-case-${supportCase}`).click();
      await expect(page.getByTestId('support-case-detail').getByText('Synthetic browser issue', { exact: true })).toBeVisible();
      phase = 'support reply persistence';
      await page.getByTestId('support-case-reply').fill('Synthetic customer follow-up');
      await page.getByTestId('support-case-send-reply').click();
      await expect(page.getByTestId('support-case-detail').getByText('Synthetic customer follow-up', { exact: true })).toBeVisible();
      await page.reload();
      await page.getByTestId(`support-case-${supportCase}`).click();
      await expect(page.getByTestId('support-case-detail').getByText('Synthetic customer follow-up', { exact: true })).toBeVisible();
      await page.goBack();
    } else if (!['plant_owner', 'driver'].includes(user.role)) {
      phase = 'authorized collection';
      await expect.poll(() => [...successfulPaths].some(path => path.startsWith('/api/staff/collection/'))).toBe(true);
    }
    if (user.role === 'quality_engineer') {
      // Module discovery finishes on More. Open the native Quality tab before
      // looking for collection rows; the Home preview's earlier API request
      // does not establish that the collection screen is currently visible.
      phase = 'quality inspection: open Quality tab';
      await page.getByTestId('tab-quality').click();
      await expect(page.getByTestId('tab-quality')).toHaveAttribute('aria-selected', 'true');
      await page.waitForURL(url => url.pathname === '/quality_engineer/quality');
      phase = 'quality inspection: locate quality register';
      // Home can retain measurable preview rows behind the active tab. Scope
      // both the click and the later persisted-status assertion to the register.
      const qualityCollection = page.getByTestId('staff-collection-quality');
      await expect(qualityCollection).toBeVisible();
      await expect(qualityCollection.getByText('Quality Register', { exact: true })).toBeVisible();
      const qualityRow = qualityCollection.getByTestId(/^open-/).first();
      await expect(qualityRow).toBeVisible();
      phase = 'quality inspection: open batch details';
      const inspectedRowId = await qualityRow.getAttribute('data-testid');
      await qualityRow.click();
      phase = 'quality inspection: read engineer form';
      await expect(page.getByTestId('qt-save')).toBeDisabled();
      phase = 'quality inspection';
      await page.getByTestId('qt-slump').fill('125');
      await page.getByTestId('qt-cube7').fill('22.35');
      await page.getByTestId('qt-remarks').fill('Synthetic quality observation');
      await page.getByTestId('qt-result-FAIL').click();
      const saved = page.waitForResponse(response => new URL(response.url()).pathname === '/api/staff/quality' && response.request().method() === 'POST');
      await page.getByTestId('qt-save').click();
      const recorded = await saved;
      assert.equal(recorded.status(), 200);
      const inspectionId = (await recorded.json()).test_id;
      await expect(page.getByTestId('qt-history-' + inspectionId)).toContainText('Engineer assessment: FAIL');
      await expect(page.getByTestId('qt-slump')).toHaveValue('');
      await expect(page.getByTestId('qt-save')).toBeDisabled();
      phase = 'quality persistence: reload';
      await page.reload();
      phase = 'quality persistence: recorded strength';
      await expect(page.getByTestId('qt-history-' + inspectionId)).toContainText('22.35 MPa');
      phase = 'quality persistence: recorded remarks';
      await expect(page.getByTestId('qt-history-' + inspectionId)).toContainText('Synthetic quality observation');
      phase = 'quality persistence: single assessment';
      await expect(page.getByTestId('qt-history').getByText('Engineer assessment: FAIL', { exact: true })).toHaveCount(1);
      phase = 'quality persistence: return to collection';
      await page.getByTestId('qt-back').click();
      phase = 'quality persistence: collection status';
      await expect(qualityCollection.getByTestId(inspectedRowId).getByText('Engineer FAIL', { exact: true })).toBeVisible();
    }
    if (user.role === 'customer') {
      phase = 'shared browser refresh across tabs';
      const originalAccess = token;
      expiredAccessTokens.add(originalAccess);
      let rotations = 0;
      const countRotation = request => {
        if (request.url() === 'http://127.0.0.1:8301/api/auth/refresh'
            && request.method() === 'POST') rotations++;
      };
      context.on('request', countRotation);
      const expireAccess = async route => {
        if (route.request().headers().authorization === `Bearer ${originalAccess}`) {
          await route.fulfill({
            status: 401, contentType: 'application/json',
            body: JSON.stringify({message:'Synthetic access expiry',error_code:'TOKEN_ERROR'}),
            headers: {
              'Access-Control-Allow-Origin':'http://127.0.0.1:8081',
              'Access-Control-Allow-Credentials':'true',
            },
          });
        } else await route.continue();
      };
      await context.route('http://127.0.0.1:8301/api/me', expireAccess);
      secondTab = await context.newPage();
      await Promise.all([
        page.reload(),
        secondTab.goto('http://127.0.0.1:8081/customer'),
      ]);
      await expect(page.getByTestId('customer-home-scroll')).toBeVisible();
      await expect(secondTab.getByTestId('customer-home-scroll')).toBeVisible();
      assert.equal(rotations, 1, 'Both tabs must share one refresh rotation');
      await expect.poll(() => token !== originalAccess).toBe(true);
      const renewedAccess = token;
      assert.equal((await context.request.get('http://127.0.0.1:8301/api/me', {
        headers:{Authorization:`Bearer ${renewedAccess}`},
      })).status(), 200);
      await secondTab.reload();
      await expect(secondTab.getByTestId('customer-home-scroll')).toBeVisible();
      assert.equal(rotations, 1, 'A tab with an obsolete closure must adopt the renewed token');
      context.off('request', countRotation);
      await context.unroute('http://127.0.0.1:8301/api/me', expireAccess);
      console.log('PASS: real Expo tabs share one rotating credential and adopt renewed access');
    }
    phase = 'logout';
    await page.getByTestId(user.role === 'customer' ? 'tab-account' : 'tab-more').click();
    const logout = user.role === 'plant_owner' ? 'owner-logout' : user.role === 'driver' ? 'driver-logout' : 'logout-button';
    await page.getByTestId(logout).click();
    await expect(page.getByTestId('login-user-tab')).toBeVisible();
    await expect.poll(() => successfulPaths.has('/api/auth/logout')).toBe(true);
    if (secondTab) {
      await expect(secondTab.getByTestId('login-user-tab')).toBeVisible();
      for (const tab of [page, secondTab]) {
        assert.equal(await tab.evaluate(() => localStorage.getItem('tmrmc_token')), null);
        assert.equal(await tab.evaluate(() => localStorage.getItem('tmrmc_refresh')), null);
      }
      console.log('PASS: sign-out clears credentials and signs out the other Expo tab');
    }
    if (user.role === 'customer') {
      phase = 'real replacement login revokes an active Expo client';
      await respectOtpCooldown();
      await page.getByTestId('login-mobile-input').fill(user.phone);
      await page.getByRole('button',{name:'Continue Securely',exact:true}).click();
      await expect(page.getByTestId('login-user-otp-input')).toBeEditable();
      const firstCode = await takeOtp(destination);
      await page.getByTestId('login-user-otp-input').fill(firstCode,{force:true});
      await expect(page.getByTestId('customer-home-scroll')).toBeVisible();
      await respectOtpCooldown();
      const replacement=await browser.newContext();
      try {
        const sent=await replacement.request.post('http://127.0.0.1:8301/api/auth/otp/whatsapp/send',{data:{phone:user.phone}});
        assert.equal(sent.status(),200);
        const nextCode = await takeOtp(destination);
        const completed=await replacement.request.post('http://127.0.0.1:8301/api/auth/otp/whatsapp/verify',{data:{phone:user.phone,otp:nextCode}});
        assert.equal(completed.status(),200);
        const fresh=await completed.json();
        expectingSessionReplacement=true;
        await page.getByText('Orders',{exact:true}).last().click();
        await expect(page.getByTestId('login-user-tab')).toBeVisible();
        await expect(page.getByText('This account was signed in on another device. Sign in again.',{exact:true})).toBeVisible();
        assert.equal(await page.evaluate(()=>localStorage.getItem('tmrmc_token')),null);
        assert.equal(await page.evaluate(()=>localStorage.getItem('tmrmc_refresh')),null);
        const cleanup=await replacement.request.post('http://127.0.0.1:8301/api/auth/logout',{headers:{Authorization:'Bearer '+fresh.token},data:{}});
        assert.equal(cleanup.status(),200);
      }finally{await replacement.close();}
      console.log('PASS: second verified login forces the old Expo client to clear credentials on protected API 401');
    }
    const revoked = await context.request.get('http://127.0.0.1:8301/api/me', { headers: { Authorization: `Bearer ${token}` } });
    assert.ok([401, 403].includes(revoked.status()), 'Logout must revoke the server session');
    assert.deepEqual(failures, [], 'Browser API failures');
    assert.deepEqual(runtimeErrors, [], 'Browser runtime failures');
    await context.close();
    console.log(`PASS: ${user.role} real Expo login, authorized dashboard/records and revoked logout`);
  }
} catch (error) {
  // Playwright errors can contain fill values. Never print the original error.
  console.error(`FAIL: synthetic mobile browser role=${activeRole} phase=${phase}. No credential-bearing diagnostics retained.`);
  const safeFailure = String(error?.message).includes('strict mode violation') ? 'Ambiguous locator' : String(error?.message).includes('Timeout') ? 'Timeout' : 'Assertion or runtime failure';
  console.error(`Failure category: ${safeFailure}`);
  for (const diagnostic of safeDiagnostics) console.error(diagnostic);
  console.error(`Completed API paths: ${[...safeSuccessfulPaths].join(', ')}`);
  for (const diagnostic of startupDiagnostics) console.error(diagnostic);
  if (activeRole === 'startup' && /^(API fixture|Expo dev server) /.test(String(error?.message))) {
    console.error(String(error.message));
  }
  process.exitCode = 1;
} finally {
  await browser?.close();
  for (const child of children.reverse()) {
    if (child.exitCode === null && child.signalCode === null && child.pid) {
      try {
        if (process.platform !== 'win32') process.kill(-child.pid, 'SIGTERM');
        else child.kill('SIGTERM');
      } catch {
        try { child.kill('SIGTERM'); } catch {}
      }
    }
  }
  deliveries.clear();
  authenticators.clear();
  await new Promise(resolve => sink.close(resolve));
}
