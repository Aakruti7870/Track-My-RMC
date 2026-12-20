// Isolated staff browser QA: no live credentials, mutations or production data.
const { chromium } = require(process.env.OWNER_PLAYWRIGHT_MODULE || '../../admin-web/node_modules/playwright');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const roles = ['admin', 'dispatcher', 'operator', 'supervisor', 'accountant',
  'quality_engineer', 'fleet_manager', 'store_manager'];
const roleTabs = {
  admin: [['orders', 'orders'], ['fleet', 'fleet']],
  dispatcher: [['dispatch', 'dispatch'], ['fleet', 'fleet']],
  operator: [['production', 'production']],
  supervisor: [['operations', 'dispatch'], ['incidents', 'incidents']],
  accountant: [['billing', 'invoices'], ['ledger', 'ledger']],
  quality_engineer: [['quality', 'quality']],
  fleet_manager: [['fleet', 'fleet'], ['drivers', 'drivers']],
  store_manager: [['stock', 'inventory']],
};
const grants = ['dispatch_queue', 'fleet_availability', 'production_queue', 'incidents',
  'billing_ledger', 'quality_register', 'driver_roster', 'material_inventory',
  'rate_cards', 'mix_designs', 'suppliers', 'purchases', 'diesel_ledger',
  'quotations', 'expenses', 'payroll', 'plant_reports', 'workforce', 'employee_master'];
const out = process.env.STAFF_PREVIEW_DIR || 'staff-previews';
fs.mkdirSync(out, { recursive: true });

(async () => {
  const browser = await chromium.launch({ headless: true, args: ['--no-sandbox'],
    ...(process.env.OWNER_CHROMIUM_PATH ? { executablePath: process.env.OWNER_CHROMIUM_PATH } : {}) });
  try {
    for (const role of roles) {
      const routeName = role === "admin" ? "plant-admin" : role;
      for (const width of [320, 390, 768]) {
        const context = await browser.newContext({ viewport: { width, height: 920 } });
        await context.addInitScript(() => {
          localStorage.setItem('tmrmc_token', JSON.stringify('isolated-staff-dashboard-test'));
          localStorage.setItem('tmrmc_theme_mode', JSON.stringify('light'));
        });
        const page = await context.newPage();
        const errors = [];
        let productionStatus = 'confirmed';
        let produced = 0;
        const writes = [];
        page.on('pageerror', error => errors.push(error.message));
        await page.route('**/api/**', async route => {
          const path = new URL(route.request().url()).pathname;
          let json = {};
          if (path.endsWith('/me')) json = {
            id: 'staff-isolated', name: 'QA Staff', role, roles: [role],
            role_label: role.replaceAll('_', ' '), plant_id: 'qa-plant',
            status: 'active', kyc_status: 'verified',
          };
          else if (path.endsWith('/staff/home')) json = {
            role, role_label: role.replaceAll('_', ' '), name: 'QA Staff',
            plant_name: 'Fixture RMC Plant', kpis: [
              { label: 'Pending Orders', value: 0, icon: 'cube-outline' },
              { label: 'Available TMs', value: 2, icon: 'bus-outline' },
              { label: 'Staff Present Today', value: 3, icon: 'people-outline' },
              { label: 'Open Incidents', value: 0, icon: 'warning-outline' },
            ], primary: { title: role === 'quality_engineer' ? 'Quality Register' : "Today’s workspace", kind: role === 'quality_engineer' ? 'quality' : 'dispatch' },
          };
          else if (path.endsWith('/master/my-plants')) json = { plants: [{ id: 'qa-plant', name: 'Fixture RMC Plant' }] };
          else if (path.endsWith('/plant-operations/qa-plant/pipeline')) json = { counts: {}, total: 0, loads: [] };
          else if (path.endsWith('/staff/module-permissions')) json = {
            plant_id: 'qa-plant', permissions: grants.map(key => ({ key, view: true, edit: role === 'operator' && key === 'production_queue' })),
          };
          else if (path.endsWith('/staff/manager-access')) json = { enabled: false };
          else if (path.endsWith('/notifications')) json = { unread: 0, items: [] };
          else if (role === 'quality_engineer' && path.endsWith('/staff/collection/quality')) json = {
            title: 'Quality Register', empty: 'No items', items: [{
              id: 'isolated-quality', primary: 'Synthetic quality record', nav: '/quality-test/isolated-quality',
            }],
          };
          else if (path.endsWith('/staff/quality/isolated-quality')) json = {
            order_number: 'ISOLATED-QA', grade: 'M25', quantity: 3, site_name: 'Fixture site', quality_tests: [],
          };
          else if (path.endsWith('/staff/collection/production')) json = {
            title: 'Production Queue', empty: 'No items', items: [{
              id: 'isolated-production', primary: 'Synthetic production order', badge: productionStatus, badge_status: productionStatus,
            }],
          };
          else if (path.endsWith('/staff/orders/isolated-production/production')) json = {
            order_id: 'isolated-production', order_number: 'ISOLATED-PRODUCTION', grade: 'M25',
            status: productionStatus, ordered_quantity: 6, produced_quantity: produced, remaining_quantity: 6 - produced, batches: [],
          };
          else if (path.includes('/staff/orders/isolated-production/production/')) {
            assert.equal(route.request().method(), 'POST');
            const action = path.split('/').at(-1);
            writes.push(action);
            if (action === 'start') productionStatus = 'in_production';
            if (action === 'batch') {
              const body = route.request().postDataJSON();
              assert.equal(body.quantity, 6);
              assert.equal(body.consume_materials, true);
              assert(body.request_id);
              produced = body.quantity;
            }
            if (action === 'complete') {
              assert.equal(produced, 6);
              productionStatus = 'produced';
            }
            json = { success: true };
          }
          else if (path.endsWith('/business/plants/qa-plant/materials')) json = { materials: [{
            id: 'fixture-stock', name: 'Synthetic Cement Inventory Record',
            unit: 'kg', material_type: 'CEMENT', current_stock: '120', minimum_stock: '20',
          }] };
          else if (path.includes('/staff/collection/')) {
            const kind = path.split('/').at(-1);
            json = { title: 'Isolated ' + kind, empty: 'No items', items: [{
              id: 'fixture-' + kind, icon: 'cube-outline',
              primary: 'Synthetic ' + kind + ' record with a long label', badge: 'confirmed',
            }] };
          }
          await route.fulfill({ json });
        });
        await page.goto('http://127.0.0.1:8765/' + routeName + '/');
        const summary = role === 'admin' ? page.getByRole('button', { name: 'Open Operations', exact: true }) : page.getByTestId('staff-home-summary');
        await summary.waitFor({ timeout: 25000 });
        await page.getByTestId('staff-home-hero-banner').waitFor();
        await page.getByTestId('plant-home-supplier-enquiry').waitFor();
        const scroll = page.getByTestId('staff-home-scroll');
        await scroll.getByRole('heading', { name: 'Quick Access', exact: true }).waitFor();
        const profile = scroll.getByTestId('plant-home-profile');
        assert.equal(await profile.count(), 1);
        if (width === 390) {
          await page.setViewportSize({ width, height: 660 });
          const movement = await scroll.evaluate(node => {
            const supplier = node.querySelector('[data-testid="plant-home-supplier-enquiry"]');
            node.scrollTop = 0;
            const top = supplier.getBoundingClientRect().top;
            node.scrollTop = 120;
            return { offset: node.scrollTop, moved: top - supplier.getBoundingClientRect().top };
          });
          assert(movement.offset > 0 && Math.abs(movement.moved - movement.offset) <= 1);
          await page.setViewportSize({ width, height: 920 });
          await scroll.evaluate(node => { node.scrollTop = 0; });
        }
        await page.waitForFunction(() => document.querySelector('[data-testid="tab-home"]')?.getAttribute('aria-selected') === 'true');
        await page.waitForFunction(() => document.querySelector('[data-testid^="home-modules-"] [data-testid^="role-module-"]'));
        const homeCards = page.locator('[data-testid^="role-module-"]:not([data-testid="role-module-directory"])');
        const homeKeys = await homeCards.evaluateAll(nodes => nodes.map(node => node.getAttribute('data-testid')));
        assert(homeKeys.length > 0, role + ' Home must expose permission-approved operational cards');
        assert.equal(new Set(homeKeys).size, homeKeys.length, role + ' duplicated a Home card');
        assert(homeKeys.every(key => !['role-module-public-plant-profile', 'role-module-my-payslip'].includes(key)),
          role + ' must keep personal documents and profile cards on More only');
        let homeSizes = await homeCards.evaluateAll(nodes => nodes.map(node => ({
          width: node.getBoundingClientRect().width, height: node.getBoundingClientRect().height,
          quick: Boolean(node.closest('[data-testid="home-modules-quick-access"]')),
        })));
        assert(homeSizes.every(box => box.width >= (box.quick ? 60 : 72) && box.width <= 240 && box.height >= 76 && box.height <= 140),
          role + ' oversize or clipped Home card at ' + width + 'px: ' + JSON.stringify(homeSizes));
        assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1),
          role + ' Home horizontal overflow at ' + width);
        if (width === 390) await page.screenshot({ path: out + '/' + role + '-home-390.png', fullPage: true });
        const sections = await page.locator('[data-testid^="home-modules-"]').evaluateAll(nodes =>
          nodes.map(node => ({
            count: node.querySelectorAll('[data-testid^="role-module-"]').length,
            hasCustomerAction: node.dataset.testid === 'home-modules-quick-access' &&
              !!node.querySelector('[data-testid="role-module-add-customer"]'),
          })));
        assert(sections.every(({ count, hasCustomerAction }) => count > 0 && count <= (hasCustomerAction ? 5 : 4)), role + ' renders too many Home shortcuts');
        const seeAll = page.locator('[data-testid^="home-modules-"] [data-testid^="home-see-all-"]');
        assert(await seeAll.count(), role + ' needs a See All link for its longer categories');
        {
          const label = await seeAll.first().getAttribute('aria-label');
          const category = label.replace('See all ', '');
          await seeAll.first().click();
          await page.getByRole('heading', { name: category, exact: true }).waitFor();
          await page.waitForFunction(() => !document.body.innerText.includes('Checking staff permissions…'));
          const full = page.getByTestId('role-modules-page');
          assert((await full.locator('[data-testid^="role-module-"]:not([data-testid="role-module-directory"])').count()) > 2);
          const search = full.getByTestId('staff-module-search');
          await search.fill('no-module-matches-this-test');
          await full.getByText('No modules match this filter or your current access.').waitFor();
          await page.getByTestId('role-modules-back').click();
          await summary.waitFor();
        }
        if (role === 'admin') {
          await summary.click();
          const operation = page.getByTestId('plant-admin-operations');
          await operation.getByRole('button', { name: 'Track Fleet', exact: true }).waitFor();
          assert.equal(await operation.getByText('Plant Records', { exact: true }).count(), 1);
          assert.equal(await operation.getByText('Automation Centre', { exact: true }).count(), 0);
          await operation.getByRole('button', { name: 'Back to Plant Admin Home' }).click();
          await summary.waitFor();
        }
        if (width === 390) {
          for (const [tab, kind] of roleTabs[role]) {
            await page.getByTestId('tab-' + tab).click();
            await page.waitForFunction(name => document.querySelector('[data-testid="tab-' + name + '"]')?.getAttribute('aria-selected') === 'true', tab);
            if (kind === 'production') {
              await page.getByTestId('operator-production-heading').waitFor();
              await page.getByRole('button', { name: 'Start Production', exact: true }).click();
              await page.getByRole('button', { name: 'Post Production Batch', exact: true }).click();
              await page.getByRole('button', { name: 'Post Batch + Consume Materials', exact: true }).click();
              await page.getByText('Remaining 0 m³', { exact: true }).waitFor();
              await page.getByTestId('operator-complete-modal').click();
              await page.getByText('produced', { exact: true }).waitFor();
              assert.deepEqual(writes, ['start', 'batch', 'complete']);
            } else if (kind === 'inventory') {
              await page.getByText('Synthetic Cement Inventory Record', { exact: true }).waitFor();
            } else {
              const record = kind === 'quality' ? 'Synthetic quality record' : 'Synthetic ' + kind + ' record with a long label';
              await page.getByTestId('staff-collection-' + kind).getByText(record, { exact: true }).waitFor();
            }
            assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), role + ' ' + tab + ' overflows');
          }
        }
        await page.getByTestId('tab-more').click();
        await page.waitForFunction(() => document.querySelector('[data-testid="tab-more"]')?.getAttribute('aria-selected') === 'true');
        await page.getByTestId('staff-module-search').waitFor();
        await page.getByTestId('tab-more').click({ clickCount: 3 });
        await page.waitForURL(new RegExp('/' + routeName + '/more/?$'));
        assert.equal(await page.getByTestId('tab-more').getAttribute('aria-selected'), 'true');
        await page.waitForFunction(() => !document.body.innerText.includes('Checking staff permissions…'));
        const moreCards = page.locator('[data-testid="role-module-directory"]:has([data-testid="staff-module-search"]) [data-testid^="role-module-"]');
        const moreKeys = await moreCards.evaluateAll(nodes => nodes.map(node => node.getAttribute('data-testid')));
        assert.equal(new Set(moreKeys).size, moreKeys.length, role + ' duplicated a More card');
        for (const key of moreKeys) {
          assert(['role-module-public-plant-profile', 'role-module-my-payslip'].includes(key),
            role + ' More must contain only account and personal documents');
          assert(!homeKeys.includes(key), role + ' repeats ' + key + ' between Home and More');
        }
        assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1),
          role + ' More horizontal overflow at ' + width);
        if (width === 390) await page.screenshot({ path: out + '/' + role + '-more-390.png', fullPage: true });
        assert.deepEqual(errors, [], role + ' produced runtime browser errors');
        if (role === 'quality_engineer' && width === 390) {
          // Home and Quality contain the same record. The full register must
          // receive the click even while Home's preview remains mounted.
          await page.getByTestId('tab-quality').click();
          await page.waitForFunction(() => document.querySelector('[data-testid="tab-quality"]')?.getAttribute('aria-selected') === 'true');
          const register = page.getByTestId('staff-collection-quality');
          await register.getByTestId('open-isolated-quality').click();
          await page.getByTestId('qt-save').waitFor();
          assert.equal(await page.getByTestId('qt-save').isDisabled(), true);
          assert.deepEqual(errors, [], 'Quality navigation produced runtime browser errors');
          console.log('PASS quality: More to full register to inspection form, with cached Home preview');
        }
        await context.close();
        console.log('PASS staff: ' + role + ' ' + width + 'px — unique Home/More, responsive layout');
      }
    }
  } finally { await browser.close(); }
})().catch(error => { console.error(error); process.exitCode = 1; });
