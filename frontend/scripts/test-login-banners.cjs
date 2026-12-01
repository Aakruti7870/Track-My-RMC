/* Keep login hero quality, pixel dimensions and sheet geometry stable across builds. */
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { describe, it } = require("node:test");
const { dimensions } = require("./webp-asset-utils.cjs");

const frontend = path.resolve(__dirname, "..");
const screen = fs.readFileSync(path.join(frontend, "src/screens/LoginScreen.tsx"), "utf8");

const assets = [
  ["HERO_LIGHT", "TrackMyRMC_Login_Top_Banner_light.webp", 1227],
  ["HERO_DARK", "TrackMyRMC_Login_Top_Banner_Dark.webp", 1229],
];

describe("optimized login banner assets and non-cropping layout", () => {
  for (const [variable, filename, width] of assets) {
    it(`bundles the reference crop as a lossless WebP for ${variable}`, () => {
      const requirePath = `../../assets/images/${filename}`;
      assert.ok(screen.includes(`const ${variable} = require("${requirePath}");`));
      const compressedPath = path.join(frontend, "assets/images", filename);
      const originalPath = compressedPath.replace(/\.webp$/, ".png");
      assert.deepEqual(dimensions(compressedPath), { width, height: 615 });
      assert.deepEqual(dimensions(originalPath), { width, height: 615 });
      assert.ok(fs.readFileSync(compressedPath).includes(Buffer.from("VP8L")), "WebP must preserve the decoded reference pixels");
      assert.ok(fs.statSync(compressedPath).size < fs.statSync(originalPath).size, "WebP must be smaller than original PNG");
    });
  }

  it("selects the matching theme without cropping the original hero crop", () => {
    assert.ok(screen.includes("colors.isDark ? HERO_DARK : HERO_LIGHT"));
    assert.ok(screen.includes('contentFit="contain"'));
    assert.match(screen, /aspectRatio: heroAspect/);
    assert.match(screen, /heroAspect = \(colors\.isDark \? 1229 : 1227\) \/ 615/);
    assert.match(screen, /heroImage:\s*\{\s*width:\s*"100%",\s*height:\s*"100%"/);
  });

  it("retains login card width, hero seam, and existing options", () => {
    assert.match(screen, /heroWidth = Math\.min\(width, 760\)/);
    assert.match(screen, /edgeGap = width < 600 \? Math\.max\(12, Math\.round\(width \* 0\.042\)\) : 205/);
    assert.match(screen, /bottomGap = Math\.max\(insets\.bottom, Math\.round\(120 \* \(heroWidth \/ 760\)\)\)/);
    assert.match(screen, /cardWidth = Math\.min\(width - edgeGap \* 2, 350\)/);
    assert.match(screen, /width: cardWidth, marginTop: artworkScale \* 4/);
    assert.match(screen, /testID="login-backdrop"[\s\S]*?colors=\{look\.page\}[\s\S]*?testID="login-hero-edge"[\s\S]*?colors=\{look\.heroEdge\}[\s\S]*?colors=\{look\.heroBlend\}[\s\S]*?testID="login-card"/);
    assert.match(screen, /key: "user", testID: "login-user-tab".*label: "USER LOGIN"/);
    assert.match(screen, /key: "plant", testID: "login-plant-tab".*label: "PLANT STAFF"/);
    assert.ok(screen.includes('testID="login-review-access"'));
    assert.ok(screen.includes('renderContinue("login-send-otp", "Continue Securely"'), "User login CTA must use Continue Securely");
    assert.ok(screen.includes('renderContinue("login-plant-send-otp", "Continue Securely"'), "Plant Staff CTA must use Continue Securely");
    assert.match(screen, /continueButton:\s*\{[\s\S]*?width:\s*"100%"[\s\S]*?minHeight:\s*48/);
    assert.match(screen, /screenFooter:\s*\{[\s\S]*?marginTop:\s*"auto"/);
    assert.ok(screen.includes("Math.max(insets.bottom, 20)"), "Powered by footer must maintain a 20px bottom gap");
  });
  it("routes unregistered work emails to Plant Owner onboarding only after OTP without putting email in the URL", () => {
    assert.ok(!screen.includes('label="Work Email Address"'), "Redundant Work Email Address label above email input should be removed");
    assert.ok(!screen.includes("WhatsApp Mobile Number"), "Redundant WhatsApp Mobile Number label above phone input should be removed");
    assert.ok(!screen.includes('testID="login-open-onboarding-form"'), "Standalone green Register As Plant Owner button must be removed");
    assert.ok(screen.includes('testID="login-plant-onboarding-hint"'), "Subtle onboarding helper hint should appear under Continue Securely");
    assert.ok(screen.includes('challenge.status === "ONBOARDING_REQUIRED"'), "OTP verify must route unregistered verified emails to onboarding");
    assert.ok(screen.includes('pathname: "/plant-onboarding"'));
    assert.ok(screen.includes('params: { mode: "owner_registration" }'));
    assert.ok(!screen.includes("email: plantEmail.trim().toLowerCase()"));
    assert.ok(screen.includes("entryFormBox: { minHeight: 136"), "User Login and Plant Staff cards must share a matched height");
    assert.ok(screen.includes("friendlyLoginError"), "Login errors must mask raw HTTP codes with friendly upgrade copy");
  });

});
