// Synthetic browser data only. All API requests are intercepted, including invitations.
const assert = require("node:assert/strict");
module.exports = async function assertPlantCustomers(browser, out) {
  for (const [role, route, width, create] of [
    ["plant_owner", "owner", 390, true], ["admin", "plant-admin", 320, true],
    ["accountant", "accountant", 768, true], ["accountant", "accountant", 390, false],
  ]) {
    const page = await browser.newPage({ viewport: { width, height: 844 } });
    page.setDefaultTimeout(12000);
    await page.addInitScript(theme => {
      localStorage.setItem("tmrmc_token", JSON.stringify("isolated-customer-test"));
      localStorage.setItem("tmrmc_theme_mode", JSON.stringify(theme));
    }, role === "admin" ? "dark" : "light");
    const requests = [], errors = [];
    page.on("pageerror", err => errors.push(err.message));
    await page.route("**/api/**", async r => {
      const request = r.request(), path = new URL(request.url()).pathname;
      let json = {};
      if (path.endsWith("/me")) json = { id: "test", role, roles: [role], name: "Plant QA", status: "active", plant_id: "one" };
      else if (path.endsWith("/master/my-plants")) json = { plants: [
        { id: "one", name: "Panvel RMC" }, ...(role === "plant_owner" ? [{ id: "two", name: "Pune RMC" }] : []),
      ] };
      else if (path.endsWith("/staff/home")) json = { role, role_label: role, kpis: [], primary: { title: "Orders", kind: "dispatch" } };
      else if (path.endsWith("/staff/module-permissions")) json = {
        plant_id: "one", role, permissions: [{ key: "quotations", view: true, create }, { key: "rate_cards", view: true }],
      };
      else if (path.endsWith("/notifications")) json = { unread: 0, items: [] };
      else if (path.endsWith("/customers")) {
        if (request.method() === "POST") {
          const body = request.postDataJSON();
          requests.push({ path, ...body });
          json = { success: true, invite_status: body.whatsapp_consent ? "pending" : "not_requested" };
        } else json = { customers: requests.map((r, i) => ({
          ...r, id: String(i), total_orders: 0, invite_phone: r.phone, invite_status: r.whatsapp_consent ? "pending" : "not_requested",
        })) };
      }
      await r.fulfill({ json });
    });
    try {
      await page.goto("http://127.0.0.1:8765/" + route + "/");
      const shortcut = page.getByTestId((role === "plant_owner" ? "owner-shortcut-" : "role-module-") + "add-customer");
      if (!create) {
        await page.getByTestId("role-module-business-customers").waitFor();
        assert.equal(await shortcut.count(), 0);
        await page.getByTestId("role-module-business-customers").click();
        await page.getByText("No records yet.").waitFor();
        assert.equal(await page.getByRole("button", { name: "Add Customer" }).count(), 0);
        continue;
      }
      await shortcut.click();
      const save = page.getByTestId("save-customer");
      await save.waitFor();
      if (role === "plant_owner") await page.getByRole("button", { name: "Pune RMC" }).click();
      await page.screenshot({ path: out + "/add-customer-" + role + ".png" });
      assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1));
      await save.click();
      await page.getByText("Enter the customer’s name.").waitFor();
      assert.equal(requests.length, 0);
      await page.getByTestId("customer-name").fill("Test Buyer");
      await page.getByTestId("customer-mobile").fill("90000 00001");
      await page.getByTestId("customer-consent").click();
      await save.click();
      await page.getByText("Invite queued", { exact: true }).waitFor();
      assert.deepEqual(requests, [{ path: "/api/business/plants/" + (role === "plant_owner" ? "two" : "one") + "/customers",
        name: "Test Buyer", phone: "+919000000001", whatsapp_consent: true }]);
      await page.getByRole("button", { name: "Add another customer" }).click();
      assert.equal(await page.getByTestId("customer-mobile").inputValue(), "");
      assert.equal(await save.getAttribute("aria-label"), "Save customer");
      await page.getByTestId("customer-name").fill("Second Buyer");
      await page.getByTestId("customer-mobile").fill("9000000002");
      await save.click();
      await page.getByText("No invite requested").waitFor();
      assert.equal(requests[1].whatsapp_consent, false);
      await page.getByRole("button", { name: "View plant customers" }).click();
      await page.getByText("Second Buyer", { exact: true }).waitFor();
      await page.getByRole("button", { name: "Invite on WhatsApp" }).click();
      await page.getByRole("heading", { name: "Invite Customer" }).waitFor();
      await save.waitFor();
      assert.equal(await page.getByTestId("customer-mobile").inputValue(), "+919000000002");
      assert(await save.isDisabled());
      assert.deepEqual(errors, []);
    } catch (error) {
      console.error(role, page.url(), errors, (await page.locator("body").innerText()).slice(0, 650));
      throw error;
    } finally { await page.close(); }
  }
  console.log("PASS Add Customer, plant selection, permissions, WhatsApp consent and contact list");
};
