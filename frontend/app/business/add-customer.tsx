import React, { useRef, useState } from "react";
import { KeyboardAvoidingView, Platform, Pressable, ScrollView, StyleSheet, TextInput, View } from "react-native";
import { useLocalSearchParams, useRouter, type Href } from "expo-router";
import { Ionicons } from "@expo/vector-icons";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { apiErrorDetail, apiPost } from "@/src/api/client";
import { useAuth } from "@/src/auth/AuthContext";
import { formatAccountMobile } from "@/src/auth/phone";
import { roleRouteFor } from "@/src/auth/roleRoutes";
import { ErrorView } from "@/src/components/StateViews";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Card } from "@/src/components/ui/Card";
import { Input } from "@/src/components/ui/Input";
import { useGet } from "@/src/hooks/useApi";
import { canAddCustomer, customerPhone, invitationLabels, type CustomerGrants } from "@/src/navigation/plantCustomers";
import { businessPath, type WorkspacePlant } from "@/src/owner/PlantOperations";
import { useTheme } from "@/src/theme/ThemeProvider";
import { spacing } from "@/src/theme/tokens";

type Contact = { id: string; name: string; invite_phone?: string; invite_status?: string };

export default function AddCustomer() {
  const { user } = useAuth();
  const router = useRouter();
  const { colors } = useTheme();
  const insets = useSafeAreaInsets();
  const { plantId, contactId } = useLocalSearchParams<{ plantId?: string; contactId?: string }>();
  const [selection, select] = useState<string>();
  const [busy, setBusy] = useState(false);
  const owner = canAddCustomer(user?.role);
  const plants = useGet<{ plants: WorkspacePlant[] }>("/master/my-plants");
  const grants = useGet<CustomerGrants>(owner ? null : "/staff/module-permissions");
  const allowed = canAddCustomer(user?.role, grants.data);
  const options = (plants.data?.plants ?? []).filter(p => owner || p.id === grants.data?.plant_id);
  const plant = options.find(p => p.id === (selection || plantId || options[0]?.id));
  const path = plant ? `/business/plants/${encodeURIComponent(plant.id)}/customers` : "";
  const contacts = useGet<{ customers: Contact[] }>(contactId && allowed && path ? path : null);
  const existing = contacts.data?.customers.find(c => c.id === contactId);
  const failed = [plants, grants, contacts].find(r => r.error);
  const back = () => router.canGoBack() ? router.back() : router.replace(roleRouteFor(user?.role, user?.adaptive_workspace) as Href);

  return <KeyboardAvoidingView style={{ flex: 1, backgroundColor: colors.surface }} behavior={Platform.OS === "ios" ? "padding" : undefined}>
    <ScrollView keyboardShouldPersistTaps="handled" contentContainerStyle={[styles.page, {
      paddingTop: insets.top + spacing.sm, paddingBottom: insets.bottom + spacing.lg,
    }]}>
      <View style={styles.row}>
        <Pressable disabled={busy} accessibilityRole="button" accessibilityLabel="Go back" onPress={back}
          style={[styles.back, { backgroundColor: colors.surfaceSecondary }]}>
          <Ionicons name="arrow-back" size={22} color={colors.onSurface} />
        </Pressable>
        <AppText variant="title" accessibilityRole="header" style={{ flex: 1 }}>{contactId ? "Invite Customer" : "Add Customer"}</AppText>
      </View>
      {failed ? <ErrorView message={failed.error!} onRetry={failed.reload} />
        : plants.loading || grants.loading || contacts.loading ? <AppText>Checking plant access…</AppText>
        : !allowed ? <AppText>Ask your plant owner for permission to create quotations and customers.</AppText>
        : !plant ? <AppText>This plant is unavailable. Return home to choose an active plant.</AppText>
        : contactId && (!existing?.invite_phone || !["not_requested", "skipped"].includes(existing.invite_status ?? "")) ?
          <AppText>This contact is unavailable or an invitation has already been requested.</AppText>
        : <>
          <View style={styles.row}>
            <Ionicons name="business-outline" size={20} color={colors.accentText} />
            <AppText variant="label" style={{ flex: 1 }}>{plant.name}</AppText>
          </View>
          {options.length > 1 && !contactId && !busy ? <View style={styles.choices}>
            {options.map(p => <Button key={p.id} label={p.name} size="sm" fullWidth={false}
              variant={p.id === plant.id ? "primary" : "outline"} onPress={() => select(p.id)} />)}
          </View> : null}
          <CustomerForm key={JSON.stringify([plant.id, contactId, user?.id])} plant={plant} path={path}
            existing={existing} setBusy={setBusy} />
        </>}
    </ScrollView>
  </KeyboardAvoidingView>;
}

function CustomerForm({ plant, path, existing, setBusy }: {
  plant: WorkspacePlant; path: string; existing?: Contact; setBusy: (busy: boolean) => void;
}) {
  const { token } = useAuth();
  const { colors } = useTheme();
  const router = useRouter();
  const mobile = useRef<TextInput>(null);
  const lock = useRef(false);
  const [name, setName] = useState(existing?.name ?? "");
  const [phone, setPhone] = useState(existing?.invite_phone ?? "");
  const [consent, setConsent] = useState(false);
  const [attempted, setAttempted] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState("");
  const number = customerPhone(phone);
  const validName = !!name.trim() && name.trim().length <= 120;
  const viewCustomers = () => router.dismissTo(businessPath("customers", plant.id));
  async function save() {
    setAttempted(true);
    setError("");
    if (lock.current || !token || !validName || !number || (existing && !consent)) return;
    lock.current = true;
    setSaving(true);
    setBusy(true);
    try {
      const result = await apiPost<{ invite_status: string }>(path, token, {
        name: name.trim(), phone: number, whatsapp_consent: consent,
      });
      setSaved(result.invite_status);
    } catch (cause) {
      setError(apiErrorDetail(cause, "Could not save. Check your connection and try again."));
    } finally {
      lock.current = false;
      setSaving(false);
      setBusy(false);
    }
  }
  if (saved) return <Card testID="customer-saved" style={styles.stack}>
    <Ionicons name="checkmark-circle" size={44} color={colors.accentText} />
    <AppText variant="sectionTitle" accessibilityLiveRegion="polite">{existing ? "Invitation updated" : "Customer saved"}</AppText>
    <AppText>{name.trim()} · {formatAccountMobile(number)}</AppText>
    <AppText variant="label">{invitationLabels[saved] ?? "Check invitation status in Plant Customers"}</AppText>
    {saved === "pending" ? <AppText variant="bodyMuted">Refresh Plant Customers to check WhatsApp delivery.</AppText> : null}
    {saved === "skipped" ? <AppText variant="bodyMuted">Check plant messaging settings and customer consent before trying again.</AppText> : null}
    {!existing ? <Button label="Add another customer" onPress={() => {
      setName(""); setPhone(""); setConsent(false); setAttempted(false); setSaved("");
    }} /> : null}
    <Button label="View plant customers" variant={existing ? "primary" : "outline"} onPress={viewCustomers} />
  </Card>;

  return <>
    <Card style={styles.stack}>
      <Input testID="customer-name" label="Customer name" required value={name} onChangeText={setName}
        placeholder="Full name" maxLength={120} editable={!existing && !saving} autoCapitalize="words"
        onSubmitEditing={() => mobile.current?.focus()} error={attempted && !validName ? "Enter the customer’s name." : null} />
      <Input ref={mobile} testID="customer-mobile" label="Mobile number" required value={phone} onChangeText={value => {
        setPhone(value); setConsent(false);
      }} placeholder="10-digit mobile number" keyboardType="phone-pad" editable={!existing && !saving}
        hint={number ? formatAccountMobile(number) : "India (+91) by default. Include +country code for other countries."}
        error={attempted && !number ? "Enter 10 digits or a number with +country code." : null} />
    </Card>
    <Card variant={consent ? "brand" : "outline"}>
      <Pressable testID="customer-consent" accessibilityRole="checkbox" accessibilityState={{ checked: consent }}
        disabled={saving} onPress={() => setConsent(!consent)} style={styles.row}>
        <Ionicons name="logo-whatsapp" size={26} color={colors.accentText} />
        <View style={{ flex: 1, gap: 4 }}>
          <AppText variant="label">Invite on WhatsApp</AppText>
          <AppText variant="caption">The customer agreed to receive a TrackMyRMC download link at this number.</AppText>
        </View>
        <Ionicons name={consent ? "checkbox" : "square-outline"} size={26} color={colors.accentText} />
      </Pressable>
    </Card>
    {error ? <AppText accessibilityRole="alert" color={colors.error}>{error}</AppText> : null}
    <Button testID="save-customer" label={existing ? "Request invitation" : consent ? "Save & invite" : "Save customer"}
      onPress={save} loading={saving} loadingLabel="Saving…" disabled={!!existing && !consent} />
    <AppText variant="caption" center>{consent || existing ? "Delivery depends on WhatsApp eligibility and plant settings." : "Saves this contact only. No message will be sent."}</AppText>
    {!existing && <Button label="View plant customers" variant="ghost" disabled={saving} onPress={viewCustomers} />}
  </>;
}

const styles = StyleSheet.create({
  page: { width: "100%", maxWidth: 580, alignSelf: "center", paddingHorizontal: spacing.lg, gap: spacing.md },
  stack: { gap: spacing.md },
  row: { flexDirection: "row", alignItems: "center", gap: spacing.md },
  choices: { flexDirection: "row", flexWrap: "wrap", gap: spacing.sm },
  back: { width: 44, height: 44, borderRadius: 22, alignItems: "center", justifyContent: "center" },
});
