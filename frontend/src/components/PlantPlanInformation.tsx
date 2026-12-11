import React, { useEffect, useState } from "react";
import { View } from "react-native";
import { useRouter } from "expo-router";
import { apiPublicGet } from "@/src/api/client";
import { AppText } from "@/src/components/ui/AppText";
import { Card } from "@/src/components/ui/Card";
import { Button } from "@/src/components/ui/Button";
import { useTheme } from "@/src/theme/ThemeProvider";
import { spacing } from "@/src/theme/tokens";

type Plan = { sku: string; name: string; duration: string; days: number; months: number; amount_minor: number; multi_role_accounts: number; monthly_reference_minor: number; savings_minor: number; savings_percent: number };
type Promotion = { sku: string; days: number; amount_minor: number };
type Catalog = { catalog_version: number; plans: Plan[]; promotions: Promotion[]; checkout_available: boolean };

function price(minor: number) {
  return "₹" + (minor / 100).toLocaleString("en-IN", { maximumFractionDigits: 2 });
}

/** Public informational pricing only; never launches a payment or grants access. */
export function PlantPlanInformation({ promotions = false }: { promotions?: boolean }) {
  const { colors } = useTheme();
  const router = useRouter();
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  const [error, setError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let active = true;
    setError(false);
    void apiPublicGet<Catalog>("/plant-plans/launch-catalog")
      .then(result => { if (active) setCatalog(result); })
      .catch(() => { if (active) { setCatalog(null); setError(true); } });
    return () => { active = false; };
  }, [attempt]);
  return <View style={{ gap: spacing.sm, width: "100%" }}>
    <AppText variant="heading">Plant subscription plans</AppText>
    {error ? <>
      <AppText variant="bodyMuted">Pricing unavailable. Please try again.</AppText>
      <Button label="Retry" onPress={() => setAttempt(n => n + 1)} />
    </> : !catalog ? <AppText variant="caption">Loading current pricing…</AppText> : <>
      <AppText variant="caption">Published prices per plant · Catalog v{catalog.catalog_version}. Taxes additional where legally applicable. Online purchase is not yet available.</AppText>
      {catalog.plans.map(plan => <Card key={plan.sku} testID={"plan-info-" + plan.sku}
        variant={plan.multi_role_accounts > 0 ? "brand" : "default"} style={{ gap: spacing.xs }}>
        <AppText variant="caption">{plan.duration}</AppText>
        <AppText variant="heading">{plan.name}</AppText>
        <AppText variant="title" color={colors.brand}>{price(plan.amount_minor)}</AppText>
        {plan.savings_minor > 0 ? <>
          <AppText variant="caption">Monthly plan equivalent: {price(plan.monthly_reference_minor)}</AppText>
          <AppText variant="label" color={colors.success}>Save {price(plan.savings_minor)} · {plan.savings_percent}%</AppText>
        </> : null}
        <AppText variant="bodyMuted">Standard plant modules and individual staff role access.</AppText>
        {plan.multi_role_accounts > 0 ? <AppText variant="label">Planned annual benefit: up to {plan.multi_role_accounts} owner-authorized multi-role staff accounts.</AppText> : null}
      </Card>)}
      <Card style={{ gap: spacing.sm }}>
        <AppText variant="heading">Billing and payment information</AppText>
        <AppText variant="bodyMuted">The listed amounts are prepaid package prices per plant. Manual renewals only; no automatic debit mandate is requested. Final tax treatment, merchant invoice information and commercial refund terms must be confirmed before live checkout is enabled.</AppText>
        <AppText variant="bodyMuted">New owner access requires onboarding approval. The planned onboarding target is 2 hours after verified payment, subject to verification. Existing plant records remain registered after expiry.</AppText>
        <AppText variant="bodyMuted">Payment screenshots, redirects and pending payment messages do not confirm a successful payment. The backend must verify the transaction with the payment provider.</AppText>
        <Button label="Terms & Conditions" variant="outline" onPress={() => router.push("/terms")} />
        <Button label="Privacy Policy" variant="outline" onPress={() => router.push("/privacy")} />
        <AppText variant="label">Billing support</AppText>
        <AppText variant="body">+91 74982 86760</AppText>
        <AppText variant="body">support@trackmyrmc.com</AppText>
        <AppText variant="caption">This card displays the catalog only. Checkout availability is checked separately on the verified billing screen.</AppText>
      </Card>
      {promotions ? <>
        <AppText variant="heading">Plant visibility promotions</AppText>
        {catalog.promotions.map(p => <Card key={p.sku} style={{ gap: spacing.xs }}>
          <AppText variant="label">{p.days} days</AppText>
          <AppText variant="heading">{price(p.amount_minor)}</AppText>
        </Card>)}
        <AppText variant="caption">Published promotion prices; existing enquiry workflow remains unchanged.</AppText>
      </> : null}
    </>}
  </View>;
}
