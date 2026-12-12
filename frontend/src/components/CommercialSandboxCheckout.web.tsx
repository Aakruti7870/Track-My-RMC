import React, { useEffect, useRef, useState } from "react";
import { Pressable, View } from "react-native";
import { apiErrorDetail, apiPost } from "@/src/api/client";
import { useAuth } from "@/src/auth/AuthContext";
import { useGet } from "@/src/hooks/useApi";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Card } from "@/src/components/ui/Card";
import { useTheme } from "@/src/theme/ThemeProvider";
import { spacing } from "@/src/theme/tokens";

const BASE = "/payments/cashfree/commercial-sandbox";
type Package = { sku: string; name: string; amount_minor: number };
type Order = { id: string; sku: string; request_key: string; status: string; amount_minor: number; catalog_version: number };
type Receipt = { id: string; sku: string; amount_minor: number; receipt_number: string; email_status: string };
type Cycle = { cycle_number: number; used_days: number[]; available_days: number[] };
type TestPeriod = { sku: string; starts_at: string; ends_at: string; status: string; cycle_number: number | null; promotion_days: number | null; multi_role_accounts: number };
type Context = { environment: string; catalog_version: number; terms_version: string; terms_text: string; plant_id: string; packages: Package[];
  pending: Order | null; other_pending: boolean; recent: Receipt[]; test_cycle: Cycle; test_periods: TestPeriod[] };
type Created = { id: string; environment: string; payment_session_id: string; amount_minor: number };
type Result = { status: string; environment: string; receipt_number: string | null; email_status: string | null; entitlement_activated: boolean };
type CashfreeFactory = (options: { mode: "sandbox" }) => { checkout(options: { paymentSessionId: string; redirectTarget: "_modal" }): Promise<unknown> };
let scriptPromise: Promise<CashfreeFactory> | null = null;

function cashfreeFactory(): Promise<CashfreeFactory> {
  const browser = window as unknown as { Cashfree?: CashfreeFactory };
  if (typeof browser.Cashfree === "function") return Promise.resolve(browser.Cashfree);
  if (scriptPromise) return scriptPromise;
  scriptPromise = new Promise<CashfreeFactory>((resolve, reject) => {
    const script = document.createElement("script");
    script.src = "https://sdk.cashfree.com/js/v3/cashfree.js";
    script.async = true;
    const fail = () => { script.remove(); reject(new Error("Cashfree test checkout could not load")); };
    script.onload = () => typeof browser.Cashfree === "function" ? resolve(browser.Cashfree) : fail();
    script.onerror = fail;
    document.head.appendChild(script);
  }).catch(error => { scriptPromise = null; throw error; });
  return scriptPromise;
}
function money(minor: number) {
  return "₹" + (minor / 100).toLocaleString("en-IN", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
}

// Web-only staging harness. Server independently requires a dedicated test
// plant, authorized membership, sandbox credentials and non-production config.
export function CommercialSandboxCheckout({ plantId }: { plantId: string }) {
  const { token, user } = useAuth();
  if (process.env.EXPO_PUBLIC_COMMERCIAL_CASHFREE_SANDBOX !== "true" || !token || !user) return null;
  return <Checkout key={user.id + ":" + plantId} plantId={plantId} token={token} />;
}

function Checkout({ plantId, token }: { plantId: string; token: string }) {
  const { colors } = useTheme();
  const { data, refetch } = useGet<Context>(BASE + "/plants/" + encodeURIComponent(plantId));
  const [sku, setSku] = useState("");
  const [accepted, setAccepted] = useState(false);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const [result, setResult] = useState<Result | null>(null);
  const inFlight = useRef(false);
  const retryKey = useRef<{ sku: string; key: string; version: number; amount: number } | null>(null);
  const active = useRef(true);
  useEffect(() => { active.current = true; return () => { active.current = false; }; }, []);
  useEffect(() => { setAccepted(false); }, [data?.terms_version, data?.catalog_version, data?.pending?.id]);
  if (!data || data.environment !== "sandbox" || data.plant_id !== plantId) return null;
  const context = data;
  const eligible = (p: Package) => !p.sku.startsWith("PROMOTION_") ||
    context.test_cycle.available_days.includes(Number(p.sku.replace("PROMOTION_", "").replace("D", "")));
  const selected = context.packages.find(p => p.sku === (context.pending?.sku || retryKey.current?.sku || sku)) ||
    context.packages.find(eligible);
  const quoteVersion = context.pending?.catalog_version ?? retryKey.current?.version ?? context.catalog_version;
  const quoteAmount = context.pending?.amount_minor ?? retryKey.current?.amount ?? selected?.amount_minor;
  const canPurchase = !!selected && (eligible(selected) || !!context.pending) && quoteAmount !== undefined;
  const reconcile = async (id: string) => {
    const verified = await apiPost<Result>(BASE + "/orders/" + encodeURIComponent(id) + "/reconcile", token);
    if (verified.environment !== "sandbox" || verified.entitlement_activated) throw new Error("Unexpected payment response");
    if (active.current) {
      setResult(verified);
      setNotice(verified.status === "VERIFIED" ? "Test payment verified by Cashfree." :
        verified.status === "REVIEW" ? "Provider order requires reconciliation. Do not create a new test order." : "Payment not verified. Check status again.");
    }
  };
  const run = async (reconcileOnly = false) => {
    if (inFlight.current || context.other_pending || !selected || quoteAmount === undefined || (!reconcileOnly && (!accepted || !canPurchase))) return;
    inFlight.current = true;
    setBusy(true);
    setNotice("");
    try {
      if (reconcileOnly && context.pending) await reconcile(context.pending.id);
      else {
        // Retain the same request key if provider creation times out.
        const key = context.pending?.request_key || retryKey.current?.key || window.crypto.randomUUID();
        retryKey.current = { sku: selected.sku, key, version: quoteVersion, amount: quoteAmount };
        const created = await apiPost<Created>(BASE + "/checkout", token, {
          plant_id: plantId, sku: selected.sku, idempotency_key: key,
          terms_version: context.terms_version, catalog_version: quoteVersion, accepted: true
        });
        if (created.environment !== "sandbox" || created.amount_minor !== quoteAmount || !created.payment_session_id) {
          throw new Error("Unexpected checkout response");
        }
        if (!active.current) return;
        const factory = await cashfreeFactory();
        if (!active.current) return;
        try {
          await factory({ mode: "sandbox" }).checkout({
            paymentSessionId: created.payment_session_id, redirectTarget: "_modal"
          });
        } finally {
          // The SDK result is never considered proof of payment.
          if (active.current) await reconcile(created.id);
        }
      }
    } catch (error) {
      if (active.current) setNotice(apiErrorDetail(error, "Test payment status uncertain. Refresh and reconcile before retrying."));
    } finally {
      inFlight.current = false;
      if (active.current) {
        setBusy(false);
        setAccepted(false);
        void refetch();
      }
    }
  };
  return <Card variant="muted" style={{ gap: spacing.sm }} testID="commercial-cashfree-sandbox">
    <AppText variant="heading">Cashfree · staging test only</AppText>
    <AppText variant="caption" color={colors.warning}>No real funds or account activation. This panel is unavailable in production.</AppText>
    {context.other_pending ? <AppText variant="bodyMuted">Another authorized payer has a pending test order for this plant. Reconcile that order first.</AppText> : null}
    {context.pending ? <AppText variant="label">Existing test order: {context.pending.status}</AppText> : null}
    <AppText variant="label">Test promotion cycle {context.test_cycle.cycle_number} · {context.test_cycle.used_days.length}/3 purchased</AppText>
    {context.packages.map(p => <Pressable key={p.sku} accessibilityRole="radio"
      accessibilityState={{ checked: selected?.sku === p.sku, disabled: busy || !eligible(p) || !!context.pending || !!retryKey.current }}
      disabled={busy || !eligible(p) || !!context.pending || !!retryKey.current}
      onPress={() => { setSku(p.sku); setAccepted(false); setResult(null); }}
      style={{ padding: spacing.sm, borderWidth: 1, borderColor: selected?.sku === p.sku ? colors.brand : colors.border, borderRadius: 8 }}>
      <AppText variant="label">{p.name} · {money(p.amount_minor)}</AppText>
      {!eligible(p) ? <AppText variant="caption">Used in this test cycle</AppText> : null}
    </Pressable>)}
    {selected ? <View style={{ gap: spacing.xs }}>
      <AppText variant="label">Test payable amount · INR</AppText>
      <AppText variant="title">{money(quoteAmount ?? selected.amount_minor)}</AppText>
      <AppText variant="caption">Price version {quoteVersion} · No GST collected in this sandbox test.</AppText>
    </View> : null}
    <AppText variant="bodyMuted">{context.terms_text}</AppText>
    <Pressable accessibilityRole="checkbox" accessibilityState={{ checked: accepted, disabled: busy }}
      disabled={busy} onPress={() => setAccepted(v => !v)} style={{ paddingVertical: spacing.sm }}>
      <AppText variant="label">{accepted ? "☑" : "☐"} I accept the sandbox test terms ({context.terms_version}).</AppText>
    </Pressable>
    <Button label={context.pending ? "Resume test checkout" : "Open Cashfree test checkout"} disabled={!accepted || !canPurchase || context.other_pending || context.pending?.status === "REVIEW"} loading={busy} onPress={() => { void run(); }} />
    {context.pending ? <Button label="Verify test payment status" variant="outline" disabled={busy} onPress={() => { void run(true); }} /> : null}
    <Button label="Refresh test orders" variant="ghost" disabled={busy} onPress={() => { void refetch(); }} />
    {notice ? <AppText variant="bodyMuted">{notice}</AppText> : null}
    {result?.receipt_number ? <View style={{ gap: spacing.xs }}>
      <AppText variant="label">Test receipt: {result.receipt_number}</AppText>
      <AppText variant="caption">Email: {result.email_status || "Not queued"} · Not a tax invoice</AppText>
      <Button label="Start another test" variant="outline" disabled={busy} onPress={() => { retryKey.current = null; setSku(""); setAccepted(false); setResult(null); setNotice(""); void refetch(); }} />
    </View> : null}
    {context.test_periods.length > 0 ? <AppText variant="heading">Simulated service periods</AppText> : null}
    {context.test_periods.map(p => <View key={p.sku + ":" + p.starts_at} style={{ gap: spacing.xs }}>
      <AppText variant="label">{p.sku} · {p.status}</AppText>
      <AppText variant="caption">{new Date(p.starts_at).toLocaleDateString("en-IN", { timeZone: "Asia/Kolkata" })} – {new Date(p.ends_at).toLocaleDateString("en-IN", { timeZone: "Asia/Kolkata" })}</AppText>
      {p.multi_role_accounts > 0 ? <AppText variant="caption">Simulated annual benefit: {p.multi_role_accounts} multi-role accounts during this test period.</AppText> : null}
    </View>)}
    {context.recent.map(r => <View key={r.id} style={{ gap: spacing.xs }}>
      <AppText variant="label">{r.receipt_number} · {money(r.amount_minor)}</AppText>
      <AppText variant="caption">{r.sku} · Verified test · Email: {r.email_status}</AppText>
    </View>)}
  </Card>;
}
