import React from "react";
import { AppState, View } from "react-native";
import { useFocusEffect } from "expo-router";
import { useGet } from "@/src/hooks/useApi";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Card } from "@/src/components/ui/Card";
import { CommercialSandboxCheckout } from "@/src/components/CommercialSandboxCheckout";
import { CommercialLiveCheckout } from "@/src/components/CommercialLiveCheckout";
import { CommercialRazorpayCheckout } from "@/src/components/CommercialRazorpayCheckout";
import { useTheme } from "@/src/theme/ThemeProvider";
import { spacing } from "@/src/theme/tokens";

type PlantLifecycle = {
  plant_id: string;
  plant_name: string;
  server_now: string;
  subscription: {
    id: string;
    plan_code: string;
    name: string;
    status: string;
    starts_at: string;
    ends_at: string;
    days_remaining: number;
  } | null;
  promotion: { status: string; radius_km: number; ends_at: string | null } | null;
  promotion_cycle?: { cycle_number: number; used_days: number[]; available_days: number[] };
};
type LifecycleResponse = {
  plants: PlantLifecycle[];
  checkout_available: boolean;
  support_phone: string;
  support_email: string;
};

function indianDate(value: string) {
  const date = new Date(value);
  return Number.isFinite(date.getTime()) ? date.toLocaleString("en-IN", {
    timeZone: "Asia/Kolkata", day: "numeric", month: "short", year: "numeric",
    hour: "numeric", minute: "2-digit",
  }) + " IST" : "Unavailable";
}

/** Only displays server-authoritative entitlements. No local purchase or access grant. */
export function PlantSubscriptionStatus({ plantId }: { plantId?: string }) {
  const { colors } = useTheme();
  const { data, error, loading, refetch } = useGet<LifecycleResponse>("/plant-plans/lifecycle");
  useFocusEffect(React.useCallback(() => {
    void refetch();
    const refreshTimer = setInterval(() => {
      if (AppState.currentState === "active") void refetch();
    }, 60_000);
    const resume = AppState.addEventListener("change", state => {
      if (state === "active") void refetch();
    });
    return () => { clearInterval(refreshTimer); resume.remove(); };
  }, [refetch]));
  const plants = data?.plants?.filter(p => !plantId || p.plant_id === plantId) ?? [];
  if (!error && !loading && plants.length === 0) return null;
  return <Card style={{ gap: spacing.sm }}>
    <AppText variant="heading">Plant subscription</AppText>
    {error ? <>
      <AppText variant="bodyMuted">Subscription status could not be verified. Your existing access is unchanged.</AppText>
      <Button label="Refresh status" onPress={() => { void refetch(); }} />
    </> : !data ? <AppText variant="caption">Checking subscription status…</AppText> :
      plants.map(plant => {
        const plan = plant.subscription;
        const active = plan?.status === "ACTIVE";
        return <View key={plant.plant_id} testID={"plant-subscription-" + plant.plant_id}
          style={{ gap: spacing.xs, paddingVertical: spacing.xs }}>
          <AppText variant="label">{plant.plant_name}</AppText>
          {plan ? <>
            <AppText variant="body">{plan.name} · {plan.status === "EXPIRED" ? "Expired" : plan.status === "ACTIVE" ? "Active" : plan.status}</AppText>
            {active ? <AppText variant="title" color={plan.days_remaining <= 3 ? colors.warning : colors.success}>
              {plan.days_remaining} {plan.days_remaining === 1 ? "day" : "days"} remaining
            </AppText> : null}
            <AppText variant="caption">{plan.status === "SCHEDULED" ? "Starts " + indianDate(plan.starts_at) + " · Ends " : "Ends "}{indianDate(plan.ends_at)}</AppText>
            {plan.status === "EXPIRED" ? <AppText variant="bodyMuted">Your plant and subscription history remain registered. Renewal availability depends on your account.</AppText> : null}
          </> : <AppText variant="bodyMuted">No recorded subscription for this plant.</AppText>}
          {plant.promotion_cycle ? <View style={{ gap: spacing.xs }}>
            <AppText variant="heading">Plant promotion</AppText>
            <AppText variant="caption">Cycle {plant.promotion_cycle.cycle_number} · {plant.promotion_cycle.used_days.length}/3 purchased</AppText>
            {[7, 15, 30].map(days => {
              const used = plant.promotion_cycle!.used_days.includes(days);
              const eligible = plant.promotion_cycle!.available_days.includes(days);
              return <View key={days} testID={`promotion-cycle-${plant.plant_id}-${days}`}
                style={{ padding: spacing.sm, borderWidth: 1, borderColor: colors.border, borderRadius: 8, gap: spacing.xs }}>
                <AppText variant="label">{days} Days · {days === 7 ? "Visibility Boost" : days === 15 ? "Growth Boost" : "Maximum Reach"}</AppText>
                <AppText variant="caption" color={used ? colors.warning : colors.onSurface}>
                  {used ? "Purchased in this cycle" : eligible ? "Eligible for a new promotion" : "Unavailable"}
                </AppText>
              </View>;
            })}
            <AppText variant="caption">Each package can be used once per plant in a cycle. All three reopen after the cycle completes.</AppText>
          </View> : null}
          {plant.promotion ? <AppText variant="caption">
            Promotion: {plant.promotion.status} · {plant.promotion.radius_km} km
            {plant.promotion.ends_at ? " · Ends " + indianDate(plant.promotion.ends_at) : ""}
          </AppText> : null}
          <CommercialSandboxCheckout plantId={plant.plant_id} />
          <CommercialLiveCheckout plantId={plant.plant_id} />
          <CommercialRazorpayCheckout plantId={plant.plant_id} />
        </View>;
      })}
  </Card>;
}
