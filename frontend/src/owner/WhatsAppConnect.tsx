import React, { useCallback, useState } from "react";
import { Pressable } from "react-native";
import { useFocusEffect } from "expo-router";
import { useAuth } from "@/src/auth/AuthContext";
import { apiErrorDetail, apiPost } from "@/src/api/client";
import { AppText } from "@/src/components/ui/AppText";
import { useGet } from "@/src/hooks/useApi";
import { OwnerGlass, useOwnerPalette } from "./OwnerUI";

type Status = "NOT_REQUESTED" | "REQUESTED" | "APPROVED" | "CONNECTED" | "SUSPENDED" | "WITHDRAWN" | "REAUTH_REQUIRED";
type Overview = {
  pilot_enabled: boolean;
  authorization_enabled: boolean;
  messaging_enabled: boolean;
  connection: { status: Status; token_expires_at: string | null };
};
const labels: Record<Status, string> = {
  NOT_REQUESTED: "Not requested",
  REQUESTED: "Awaiting approval",
  APPROVED: "Approved · signup not completed",
  CONNECTED: "Meta account authorized · messaging not active",
  SUSPENDED: "Suspended",
  WITHDRAWN: "Withdrawn",
  REAUTH_REQUIRED: "Authorization expired · request new pilot access",
};

export function WhatsAppConnect({ plantId }: { plantId: string }) {
  const [open, setOpen] = useState(false);
  const [consent, setConsent] = useState(false);
  const [confirmWithdrawal, setConfirmWithdrawal] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const { token } = useAuth();
  const palette = useOwnerPalette();
  const path = "/meta/connect/plants/" + encodeURIComponent(plantId);
  const { data, loading, error, refetch } = useGet<Overview>(open ? path : null);
  useFocusEffect(useCallback(() => {
    if (open) void refetch();
  }, [open, refetch]));

  async function act(action: "request" | "withdraw") {
    if (!token || busy || (action === "request" && !consent) ||
        (action === "withdraw" && !confirmWithdrawal)) return;
    setBusy(true);
    setFailure("");
    try {
      await apiPost(path + "/" + action, token,
        action === "request" ? { consent: true, consent_version: "meta-connect-pilot-v1" } : undefined);
      setConsent(false);
      setConfirmWithdrawal(false);
      await refetch();
    } catch (err) {
      setFailure(apiErrorDetail(err, "Could not update WhatsApp Connect. Refresh and retry."));
    } finally {
      setBusy(false);
    }
  }

  const status = data?.connection.status;
  const requestable = data?.pilot_enabled && (status === "NOT_REQUESTED" || status === "WITHDRAWN" || status === "REAUTH_REQUIRED");
  const withdrawable = status && status !== "NOT_REQUESTED" && status !== "WITHDRAWN";
  return <OwnerGlass style={{ padding: 12, gap: 10 }}>
    <Pressable accessibilityRole="button" accessibilityState={{ expanded: open }}
      onPress={() => setOpen(!open)} style={{ minHeight: 44, justifyContent: "center" }}>
      <AppText style={{ color: palette.text, fontWeight: "700" }}>WhatsApp Connect</AppText>
    </Pressable>
    {open && <>
      <AppText variant="caption">Connect your plant-owned WhatsApp Business account. TrackMyRMC login messages remain separate.</AppText>
      {loading && !data && <AppText>Loading connection…</AppText>}
      {(error || failure) && <AppText accessibilityRole="alert">{error || failure}</AppText>}
      <Pressable accessibilityRole="button" disabled={busy || loading}
        onPress={() => void refetch()} style={{ minHeight: 44, justifyContent: "center" }}>
        <AppText style={{ color: palette.accent }}>Refresh status</AppText>
      </Pressable>
      {!error && data && <>
        <AppText style={{ fontWeight: "700" }}>{labels[data.connection.status]}</AppText>
        {data.connection.token_expires_at && Date.parse(data.connection.token_expires_at) <= Date.now() &&
          <AppText accessibilityRole="alert">Meta authorization expired; request fresh pilot approval before reconnecting.</AppText>}
        {!data.pilot_enabled && <AppText variant="caption">Pilot onboarding is not open yet.</AppText>}
        {data.pilot_enabled && status === "APPROVED" &&
          <AppText variant="caption">The Meta signup interface is pending rollout. No credentials are needed here.</AppText>}
        {requestable && <>
          <Pressable accessibilityRole="checkbox" accessibilityState={{ checked: consent, disabled: busy }}
            disabled={busy} onPress={() => setConsent(!consent)}
            style={{ minHeight: 44, justifyContent: "center" }}>
            <AppText>{consent ? "✓ " : "□ "}I authorize a pilot setup request for this plant. Actual Meta authorization is a separate step.</AppText>
          </Pressable>
          <Pressable accessibilityRole="button" disabled={!consent || busy || loading}
            onPress={() => void act("request")} style={{ minHeight: 44, justifyContent: "center", opacity: consent ? 1 : 0.5 }}>
            <AppText style={{ color: palette.accent }}>Request pilot access</AppText>
          </Pressable>
        </>}
        {withdrawable && <>
          {confirmWithdrawal && <AppText variant="caption">This removes local connection credentials. If you authorized Meta, also revoke the TrackMyRMC Connect integration in Meta Business Settings.</AppText>}
          <Pressable accessibilityRole="button" disabled={busy || loading}
            onPress={() => confirmWithdrawal ? void act("withdraw") : setConfirmWithdrawal(true)}
            style={{ minHeight: 44, justifyContent: "center" }}>
            <AppText style={{ color: palette.accent }}>{confirmWithdrawal ? "Confirm withdrawal" : "Withdraw pilot / disconnect"}</AppText>
          </Pressable>
          {confirmWithdrawal && <Pressable accessibilityRole="button" disabled={busy}
            onPress={() => setConfirmWithdrawal(false)} style={{ minHeight: 44, justifyContent: "center" }}><AppText>Cancel</AppText></Pressable>}
        </>}
      </>}
    </>}
  </OwnerGlass>;
}
