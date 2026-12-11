#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import process from "node:process";

const frontendRoot = process.cwd();
const repoRoot = path.resolve(frontendRoot, "..");
const read = (relative) => fs.readFileSync(path.join(repoRoot, relative), "utf8");
const fail = (message) => {
  console.error(`PLAY POLICY GATE FAILED: ${message}`);
  process.exitCode = 1;
};
const expect = (condition, message) => { if (!condition) fail(message); };
const expectIncludes = (content, needle, message) => expect(content.includes(needle), message);

const app = JSON.parse(read("frontend/app.json"));
const expo = app.expo || {};
const android = expo.android || {};
const permissions = new Set(android.permissions || []);
const blocked = new Set(android.blockedPermissions || []);

expect(expo.version === "2.0.40", "Expo version must be 2.0.40 for vc100.");
expect(android.versionCode === 100, "Android versionCode must be 100.");
expect(android.package === "com.trackmyrmc.concreteking", "Android package identity changed unexpectedly.");
for (const permission of [
  "android.permission.READ_MEDIA_IMAGES",
  "android.permission.READ_MEDIA_VIDEO",
  "android.permission.READ_EXTERNAL_STORAGE",
  "android.permission.WRITE_EXTERNAL_STORAGE",
]) expect(blocked.has(permission), `${permission} must remain blocked.`);
for (const permission of ["READ_MEDIA_IMAGES", "READ_MEDIA_VIDEO", "READ_EXTERNAL_STORAGE", "WRITE_EXTERNAL_STORAGE"]) {
  expect(!permissions.has(permission) && !permissions.has(`android.permission.${permission}`), `${permission} must not be requested.`);
}
expect(permissions.has("ACCESS_BACKGROUND_LOCATION"), "Background location must remain limited to active Driver delivery tracking.");

const tripTracking = read("frontend/src/location/tripTracking.ts");
const tripScreen = read("frontend/app/trip/[id].tsx");
const locationConsent = read("frontend/src/location/BackgroundLocationConsent.tsx");
const customerPlants = read("frontend/app/customer/plants.tsx");
const driverHome = read("frontend/app/driver/index.tsx");
expectIncludes(tripTracking, "options: { allowBackground?: boolean }", "Background permission must have an explicit caller option.");
expectIncludes(tripTracking, "options.allowBackground === true", "Background permission must be gated by app-owned consent.");
expectIncludes(tripScreen, "This app collects location data to enable live mixer delivery tracking even when the app is closed or not in use.", "Background-location disclosure is missing.");
expectIncludes(tripScreen, "Agree & Continue", "Background-location disclosure needs affirmative consent.");
expectIncludes(tripScreen, "Not now", "Background-location disclosure needs a decline path.");
expectIncludes(locationConsent, "requestNearbyPlantsLocationConsent", "Nearby Plants consent bridge is missing.");
expectIncludes(locationConsent, "This customer feature does not use background location.", "Foreground/background location purposes must be distinguished.");
expectIncludes(customerPlants, "requestNearbyPlantsLocationConsent()", "Nearby Plants must request app-owned consent first.");
expectIncludes(customerPlants, "TrackMyRMC Play Review Plant", "The review plant must be visibly identifiable.");
expectIncludes(customerPlants, "Location is optional; choose Not now", "Nearby Plants must remain usable without location.");
expectIncludes(driverHome, "PLAY-REVIEW-001", "Driver review path must identify the review trip.");

const currentLocation = read("frontend/src/location/currentLocation.ts");
const workforce = read("frontend/app/workforce.tsx");
const workforceEvidence = read("frontend/src/location/workforceEvidence.ts");
const plantOnboarding = read("frontend/app/plant-onboarding.tsx");
const podScreen = read("frontend/app/pod/[id].tsx");
expectIncludes(currentLocation, "requestAttendanceLocationConsent", "Attendance location access must have an app-owned disclosure.");
expectIncludes(currentLocation, "requestSosLocationConsent", "SOS location access must have an app-owned disclosure.");
expectIncludes(workforceEvidence, "requestFieldVisitLocationConsent", "Field-visit location access must have an app-owned disclosure.");
expectIncludes(plantOnboarding, "requestPlantOnboardingLocationConsent", "Plant onboarding location access must have an app-owned disclosure.");
expectIncludes(podScreen, "Camera access for proof of delivery", "Camera access must have an app-owned disclosure before the OS prompt.");
expectIncludes(podScreen, "Choose a proof-of-delivery photo", "Photo selection must explain what data is attached.");
expect(fs.existsSync(path.join(repoRoot, "frontend/app/privacy_policy.tsx")), "Public /privacy_policy route must exist for Google Play and login links.");

const frontendSourceFiles = [];
function walk(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full);
    else if (/\.(ts|tsx|js|jsx)$/.test(entry.name)) frontendSourceFiles.push(full);
  }
}
walk(path.join(repoRoot, "frontend", "app"));
walk(path.join(repoRoot, "frontend", "src"));
const bgPermissionCallers = frontendSourceFiles.filter((file) =>
  fs.readFileSync(file, "utf8").includes("requestBackgroundPermissionsAsync(")
);
expect(
  bgPermissionCallers.length === 1 && bgPermissionCallers[0].endsWith(path.join("src", "location", "tripTracking.ts")),
  "Background-location runtime permission must be requested only by tripTracking.ts."
);

const pushClient = read("frontend/src/notifications/pushClient.ts");
const pushBridge = read("frontend/src/notifications/PushNotificationBridge.tsx");
const notificationsScreen = read("frontend/app/notifications.tsx");
expectIncludes(pushClient, "requestPermission = false", "Push registration must not request notification permission by default.");
expectIncludes(pushClient, 'if (permission.status !== "granted" && requestPermission)', "Notification prompt must require explicit caller consent.");
const unifiedPermissions = read("frontend/src/permissions/PermissionProvider.tsx");
expectIncludes(unifiedPermissions, "Allow notifications", "Single post-login card must offer affirmative notification consent.");
expectIncludes(unifiedPermissions, 'label="Not now"', "Single post-login card must allow declining notifications.");
expect(!pushBridge.includes("<Modal"), "The old login-time notification modal must remain removed.");
expectIncludes(pushBridge, "registerPushDevice(token, false)", "Push bridge must only register an already-permitted Android device.");
expectIncludes(notificationsScreen, "Enable device notifications", "Users must be able to opt into notifications later.");

// RMC physical-supplier transactions must not reintroduce Owner subscription checkout.
const ownerPlans = read("frontend/app/plans-promotions.tsx");
const cashfreeSandbox = read("backend/src/routes/cashfree_sandbox.rs");
const rmcPrepaid = read("backend/src/routes/cashfree_rmc_prepaid.rs");
expectIncludes(ownerPlans, "Open Onboarding Form", "Owner commercial enquiries must use onboarding.");
expectIncludes(ownerPlans, "support@trackmyrmc.com", "Owner support contact must be shown.");
for (const prohibited of ["cashfreeCheckout", "Continue to Secure Payment", "/plant-plans/activate"]) {
  expect(!ownerPlans.includes(prohibited), "Owner subscription payment checkout is prohibited in the Play UI: " + prohibited);
}
expectIncludes(cashfreeSandbox, 'input.kind.eq_ignore_ascii_case("PLAN")', "Legacy Cashfree Owner plan checkout must fail closed.");
expectIncludes(rmcPrepaid, 'check_role(&user, &["customer"])', "RMC prepaid checkout must be customer-only.");
expectIncludes(rmcPrepaid, "RMC_PREPAID_SANDBOX_ENABLED", "RMC prepaid must remain explicitly sandbox-gated.");
expect(!rmcPrepaid.includes("api.cashfree.com"), "Live Cashfree host must not be callable by sandbox-only RMC module.");

const reviewScreen = read("frontend/app/review-access.tsx");
const apiClient = read("frontend/src/api/client.ts");
const rustRoutes = read("backend/src/routes/mod.rs");
const rustConfig = read("backend/src/config.rs");
const servicePath = path.join(repoRoot, "backend/src/services/play_review.rs");
const migrationsPath = path.join(repoRoot, "backend/migrations");
const migrationFiles = fs.readdirSync(migrationsPath).filter((name) => name.endsWith(".sql"));
expectIncludes(reviewScreen, "6-digit reviewer OTP", "Reviewer access must clearly request the Google Play reviewer credential.");
expectIncludes(apiClient, '"/auth/play-review"', "Review UI must use the dedicated reviewer API client.");
expectIncludes(rustRoutes, '"/api/auth/play-review"', "Rust backend must implement the isolated Play reviewer login endpoint.");
expectIncludes(rustConfig, "PLAY_REVIEW_ACCESS_CODE", "Reviewer access code must be configured server-side.");
expect(fs.existsSync(servicePath), "Rust backend must provide a dedicated isolated Play review service.");
expect(
  migrationFiles.some((name) => read(path.join("backend/migrations", name)).includes("play_review_fixture")),
  "A migration must create isolated Play review fixtures and demo data.",
);
expectIncludes(rustRoutes, '"/api/account-deletion/public-request"', "Rust backend must implement the public account-deletion request endpoint.");
expectIncludes(rustRoutes, '"/.well-known/assetlinks.json"', "Android asset-links endpoint must be implemented by the Rust API.");
expect(!reviewScreen.includes('role: "authority"'), "Authority must not be exposed through mobile reviewer access.");

if (process.exitCode) process.exit(process.exitCode);
console.log("Google Play policy readiness assertions passed for TrackMyRMC v2.0.40 / vc100.");
