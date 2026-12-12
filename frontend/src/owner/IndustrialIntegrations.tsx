import React, { useCallback, useState } from "react";
import { Pressable, View } from "react-native";
import { useFocusEffect } from "expo-router";
import { useAuth } from "@/src/auth/AuthContext";
import { apiErrorDetail, apiPost } from "@/src/api/client";
import { AppText } from "@/src/components/ui/AppText";
import { useGet } from "@/src/hooks/useApi";
import { OwnerGlass, useOwnerPalette } from "./OwnerUI";
import { IndustrialVariance } from "./IndustrialVariance";

type Category = { category: string; name: string; status: string | null; requestable: boolean };
const labels: Record<string, string> = {
  REQUESTED: "Setup requested",
  APPROVED: "Commissioning approved",
  SUSPENDED: "Suspended",
};

export function IndustrialIntegrations({ plantId }: { plantId: string }) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const palette = useOwnerPalette();
  const { token } = useAuth();
  const path = "/integrations/v1/plants/" + encodeURIComponent(plantId);
  const { data, loading, error, refetch } = useGet<{ categories: Category[] }>(open ? path : null);
  useFocusEffect(useCallback(() => { if (open) void refetch(); }, [open, refetch]));

  async function request(category: string) {
    if (!token || busy) return;
    setBusy(true);
    setFailure("");
    try {
      await apiPost(path + "/" + encodeURIComponent(category) + "/request", token);
      await refetch();
    } catch (err) {
      setFailure(apiErrorDetail(err, "Could not request commissioning."));
    } finally {
      setBusy(false);
    }
  }

  return <OwnerGlass style={{ padding: 12, gap: 10 }}>
    <Pressable accessibilityRole="button" accessibilityState={{ expanded: open }}
      onPress={() => setOpen(!open)} style={{ minHeight: 44, justifyContent: "center" }}>
      <AppText style={{ color: palette.text, fontWeight: "700" }}>Industrial Integrations</AppText>
    </Pressable>
    {open && <>
      {loading && !data && <AppText>Loading integrations…</AppText>}
      {(error || failure) && <AppText accessibilityRole="alert">{error || failure}</AppText>}
      {error && <Pressable accessibilityRole="button" onPress={() => void refetch()}><AppText>Retry</AppText></Pressable>}
      {!error && data?.categories.map(item => <View key={item.category} style={{ gap: 4 }}>
        <AppText>{item.name}</AppText>
        <AppText variant="caption">{item.status ? labels[item.status] || "Review required" : "Setup required"}</AppText>
        {!item.status && item.requestable && <Pressable accessibilityRole="button"
          accessibilityLabel={"Request setup for " + item.name} disabled={busy}
          style={{ minHeight: 44, justifyContent: "center" }} onPress={() => void request(item.category)}>
          <AppText style={{ color: palette.accent }}>Request setup</AppText>
        </Pressable>}
      </View>)}
      <IndustrialVariance key={plantId} plantId={plantId} />
    </>}
  </OwnerGlass>;
}
