import React, { useCallback, useMemo, useRef, useState } from "react";
import { Modal, Pressable, RefreshControl, ScrollView, StyleSheet, TextInput, View } from "react-native";
import { Ionicons } from "@expo/vector-icons";
import { VectorSymbol, type VectorSymbolName } from "@/src/components/VectorSymbol";
import { IconTile } from "@/src/components/IconTile";
import { useFocusEffect, useRouter, type Href } from "expo-router";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { apiErrorDetail, apiPost } from "@/src/api/client";
import { useAuth } from "@/src/auth/AuthContext";
import { useTheme } from "@/src/theme/ThemeProvider";
import { useToast } from "@/src/components/ui/Toast";
import { useGet } from "@/src/hooks/useApi";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Card } from "@/src/components/ui/Card";
import { Input } from "@/src/components/ui/Input";
import { Badge } from "@/src/components/ui/Badge";
import { Skeleton } from "@/src/components/ui/Skeleton";
import { ErrorView } from "@/src/components/StateViews";
import { fonts, fontSize, radius, spacing } from "@/src/theme/tokens";

const EMPTY_ITEMS: StaffItem[] = [];

const COLLECTION_SYMBOLS: Readonly<Record<string, VectorSymbolName>> = {
  inventory: "stock-register", quality: "concrete-cube-testing",
  dispatch: "driver-assignment", production: "production-queue",
  fleet: "transit-mixer-fleet", drivers: "drivers",
  orders: "plant-orders", incidents: "incident-register",
  invoices: "billing", ledger: "ledger", plants: "plants",
};

export type StaffAction = {
  key: string;
  label: string;
  style?: "primary" | "danger" | "outline";
  method?: string;
  path?: string;
  body?: Record<string, unknown>;
  input?: "amount" | "reason" | "quality" | "batch";
  sign?: number;
};

export type StaffItem = {
  id: string;
  icon: keyof typeof Ionicons.glyphMap;
  primary: string;
  secondary?: string | null;
  meta?: string | null;
  badge?: string | null;
  badge_status?: string | null;
  actions?: StaffAction[];
  nav?: Href | null;
  owner_assigned?: boolean;
};

type CreateDef = { label: string; path: string; form: "material" | "vehicle" };
type CollectionData = { title: string; empty: string; items: StaffItem[]; create?: CreateDef };

function ItemRow({ item, onAction, onPress, symbol, orderStatus }: { orderStatus: boolean; item: StaffItem; onAction: (i: StaffItem, a: StaffAction) => void; onPress?: () => void; symbol?: VectorSymbolName }) {
  const { colors } = useTheme();
  const rowContent = (
    <>
      {symbol ? <IconTile symbol={symbol} size={26} width={38} />
        : <IconTile icon={item.icon || "ellipse-outline"} size={18} width={38} />}
      <View style={styles.rowCopy}>
        <AppText style={{ fontFamily: fonts.semibold, fontSize: fontSize.base, color: colors.onSurface }}>{item.primary}</AppText>
        {item.secondary ? <AppText variant="caption">{item.secondary}</AppText> : null}
        {item.meta ? <AppText style={{ fontFamily: fonts.regular, fontSize: 11, color: colors.onSurfaceTertiary }}>{item.meta}</AppText> : null}
      </View>
      {item.badge ? <View style={styles.badge}><Badge label={item.badge} status={item.badge_status || item.badge} orderStatus={orderStatus} /></View> : null}
      {onPress ? <VectorSymbol name="chevron-right" size={18} color={colors.onSurfaceTertiary} /> : null}
    </>
  );

  return (
    <View style={styles.rowWrap}>
      {onPress ? (
        <Pressable accessibilityRole="button" style={styles.row} onPress={onPress} testID={`open-${item.id}`}>
          {rowContent}
        </Pressable>
      ) : (
        <View style={styles.row}>{rowContent}</View>
      )}
      {item.actions && item.actions.length > 0 ? (
        <View style={styles.actions}>
          {item.actions.map((a) => (
            <Pressable
              key={a.key}
              accessibilityRole="button"
              testID={`action-${a.key}-${item.id}`}
              onPress={() => onAction(item, a)}
              style={[
                styles.actionBtn,
                a.style === "danger"
                  ? { backgroundColor: colors.error + "1A", borderColor: colors.error + "55" }
                  : a.style === "outline"
                  ? { backgroundColor: colors.surfaceSecondary, borderColor: colors.border }
                  : { backgroundColor: colors.brand, borderColor: colors.brand },
              ]}
            >
              <AppText style={{ fontFamily: fonts.semibold, fontSize: 13, color: a.style === "danger" ? colors.error : a.style === "outline" ? colors.onSurface : colors.onBrand }}>
                {a.label}
              </AppText>
            </Pressable>
          ))}
        </View>
      ) : null}
    </View>
  );
}

export function StaffCollection({ kind, embedded = false, limit, onItemPress, adaptive = false }: { kind: string; embedded?: boolean; limit?: number; onItemPress?: (item: StaffItem) => void; adaptive?: boolean }) {
  const { colors } = useTheme();
  const { token } = useAuth();
  const router = useRouter();
  const toast = useToast();
  const insets = useSafeAreaInsets();
  const { data, loading, error, refetch, reload } = useGet<CollectionData>(adaptive ? `/staff/adaptive-workspace/collection/${kind}` : `/staff/collection/${kind}`);
  useFocusEffect(useCallback(() => { void refetch(); }, [refetch]));

  const [modal, setModal] = useState<{ item?: StaffItem; action?: StaffAction; create?: CreateDef } | null>(null);
  const batchRequest = useRef<string | null>(null);
  const [num, setNum] = useState("");
  const [text, setText] = useState("");
  const [f1, setF1] = useState("");
  const [f2, setF2] = useState("");
  const [f3, setF3] = useState("");
  const [busy, setBusy] = useState(false);
  const [query, setQuery] = useState("");
  const [statusFilter, setStatusFilter] = useState<string | null>(null);

  const allItems = useMemo(() => {
    if (!adaptive) return data?.items ?? EMPTY_ITEMS;
    if (error || loading) return EMPTY_ITEMS;
    return (data?.items ?? EMPTY_ITEMS).map(item => {
      const actions: StaffAction[] = [];
      // Construct only routes defined by the client contract.
      if (/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(item.id)) {
        if (kind === "incidents") {
          const path = "/staff/adaptive-workspace/incidents/" + item.id + "/acknowledge";
          if (item.actions?.some(action => action.key === "acknowledge-incident" && action.path === path)) {
            actions.push({key:"acknowledge-incident", label:"Acknowledge / Respond", style:"outline", input:"reason", path});
          }
        }
        if (kind === "production") {
          const base = "/staff/adaptive-workspace/production/" + item.id + "/";
          for (const [key, suffix, label] of [
            ["start-production", "start", "Start Production"],
            ["record-batch", "batch", "Record batch"],
            ["complete-production", "complete", "Complete Production"],
          ] as const) {
            const path = base + suffix;
            if (item.actions?.some(action => action.key === key && action.path === path)) {
              actions.push({key, label, style:"outline", path, input:suffix==="batch"?"batch":undefined});
            }
          }
        }
        if (kind === "inventory") {
          const path = "/staff/adaptive-workspace/inventory/" + item.id + "/adjust";
          if (item.actions?.some(action => action.key === "restock-material" && action.path === path)) {
            actions.push({key:"restock-material", label:"Restock Material", style:"outline", input:"amount", sign:1, path});
          }
        }
        if (kind === "fleet") {
          const path = "/staff/adaptive-workspace/fleet/" + item.id + "/status";
          for (const [key, label, status] of [
            ["mark-maintenance", "Set Maintenance", "maintenance"],
            ["mark-available", "Set Available", "idle"],
          ] as const) {
            if (item.actions?.some(action => action.key === key && action.path === path)) {
              actions.push({key, label, style:"outline", path, body:{status}});
            }
          }
        }
        if (kind === "dispatch") {
          const path = "/staff/adaptive-workspace/dispatch/" + item.id + "/dispatch";
          if (item.actions?.some(action => action.key === "dispatch-load" && action.path === path)) {
            actions.push({key:"dispatch-load", label:"Dispatch Load", style:"outline", path});
          }
        }
      }
      return { ...item, nav: null, actions };
    });
  }, [adaptive, error, loading, data, kind]);
  const badges = useMemo(() => {
    const seen = new Set<string>();
    allItems.forEach((i) => i.badge && seen.add(i.badge));
    return Array.from(seen);
  }, [allItems]);

  const searchable = !embedded && !limit;
  const filtered = useMemo(() => {
    if (!searchable) return limit ? allItems.slice(0, limit) : allItems;
    const q = query.trim().toLowerCase();
    return allItems.filter((i) => {
      if (statusFilter && i.badge !== statusFilter) return false;
      if (!q) return true;
      return [i.primary, i.secondary, i.meta].some((f) => (f || "").toLowerCase().includes(q));
    });
  }, [allItems, query, statusFilter, searchable, limit]);

  const items = filtered;
  const collectionSymbol: VectorSymbolName | undefined =
    kind === "inventory" && badges.some(b => /low stock|reorder|critical/i.test(b)) ? "low-stock-alert" :
    kind === "fleet" && badges.some(b => /maintenance|repair/i.test(b)) ? "vehicle-maintenance" :
    COLLECTION_SYMBOLS[kind];

  const runPost = async (path: string, body?: Record<string, unknown>) => {
    if (!token) {
      toast("Please sign in again", "error");
      return;
    }

    setBusy(true);
    try {
      await apiPost(path, token, body);
      toast(path.endsWith("/acknowledge") ? "Incident acknowledged. Plant Owner notified." : "Done", "success");
      setModal(null);
      setNum(""); setText(""); setF1(""); setF2(""); setF3("");
      refetch();
    } catch (error: unknown) {
      toast(apiErrorDetail(error, "Action failed"), "error");
    } finally {
      setBusy(false);
    }
  };

  const onAction = (item: StaffItem, action: StaffAction) => {
    if (action.input === "quality") {
      router.push({ pathname: "/quality-test/[id]", params: { id: item.id } });
      return;
    }
    if (action.input === "amount" || action.input === "reason" || action.input === "batch") {
      batchRequest.current = null;
      setNum(""); setText("");
      setModal({ item, action });
      return;
    }
    if (!action.path) {
      toast("Action unavailable", "error");
      return;
    }
    void runPost(action.path, action.body);
  };

  const openCreate = () => {
    if (adaptive || !data?.create) return;
    setF1(""); setF2(""); setF3("");
    setNum(""); setText("");
    setModal({ create: data.create });
  };

  const submitModal = () => {
    if (modal?.create) {
      if (modal.create.form === "material") {
        if (!f1.trim() || !f2.trim()) return toast("Name and unit required", "error");
        return runPost(modal.create.path, { name: f1.trim(), unit: f2.trim(), stock: Number(num || 0), reorder: Number(f3 || 0) });
      }
      if (!f1.trim() || !num) return toast("TM number and capacity required", "error");
      return runPost(modal.create.path, { tm_number: f1.trim(), capacity_m3: Number(num) });
    }

    const action = modal?.action;
    if (!action?.path) return toast("Action unavailable", "error");
    if (action.key === "acknowledge-incident" && text.trim().length < 10) {
      return toast("Explain the response in at least 10 characters", "error");
    }
    if (action.input === "batch") {
      const quantity = Number(num);
      if (!Number.isFinite(quantity) || quantity <= 0) return toast("Enter a positive batch quantity", "error");
      batchRequest.current ??= `${Date.now()}-${Math.random().toString(36).slice(2)}`;
      return runPost(action.path, {quantity, request_id:batchRequest.current, consume_materials:true});
    }
    if (action.input === "amount") {
      const amt = Number(num);
      if (!amt || amt <= 0) return toast("Enter a valid amount", "error");
      if (action.key === "restock-material" && Array.from(text.trim()).length < 10) {
        return toast("Explain the restock reason in at least 10 characters", "error");
      }
      return runPost(action.path, { delta: amt * (action.sign || 1), amount: amt, note: text.trim() || null });
    }
    return runPost(action.path, { reason: text.trim() || null });
  };

  const body = (
    <>
      {embedded && error && (!data || adaptive) ? <ErrorView message={error} onRetry={reload} /> : loading && !data ? (
        <View style={{ gap: spacing.md }}>
          <Skeleton height={70} style={{ borderRadius: radius.lg }} />
          <Skeleton height={70} style={{ borderRadius: radius.lg }} />
        </View>
      ) : data && items.length === 0 ? (
        <Card style={{ alignItems: "center", paddingVertical: spacing.xl, gap: spacing.sm }}>
          <Ionicons name="file-tray-outline" size={30} color={colors.onSurfaceTertiary} />
          <AppText variant="bodyMuted">{data.empty}</AppText>
        </Card>
      ) : (
        <Card padded={false}>
          {items.map((it, i) => {
            const nav = it.nav;
            const itemPress = onItemPress
              ? () => onItemPress(it)
              : nav
              ? () => router.push(nav)
              : undefined;

            return (
              <View key={it.id} style={i < items.length - 1 && { borderBottomColor: colors.divider, borderBottomWidth: StyleSheet.hairlineWidth }}>
                <ItemRow item={it} onAction={onAction} onPress={itemPress} orderStatus={["orders", "dispatch", "production"].includes(kind)}
                  symbol={kind === "incidents"
                    ? (it.badge?.toUpperCase() === "RESOLVED" ? "success"
                      : it.badge?.toUpperCase() === "OPEN" ? "emergency-sos" : "incident-register")
                    : kind === "inventory" && /low stock|reorder|critical|out of stock/i.test(it.badge || "")
                    ? "low-stock-alert"
                    : kind === "fleet" && /maintenance|repair/i.test(it.badge || "")
                    ? "vehicle-maintenance"
                    : collectionSymbol} />
              </View>
            );
          })}
        </Card>
      )}
    </>
  );

  const modalUI = (
    <Modal visible={!!modal} transparent animationType="fade" onRequestClose={() => setModal(null)}>
      <Pressable style={styles.backdrop} onPress={() => setModal(null)}>
        <Pressable style={[styles.sheet, { backgroundColor: colors.surface, borderColor: colors.border }]} onPress={() => {}}>
          <AppText variant="heading">
            {modal?.create ? modal.create.label : modal?.action?.label}
          </AppText>
          {modal?.create?.form === "material" ? (
            <>
              <Input label="Material name" value={f1} onChangeText={setF1} placeholder="e.g. Cement (OPC 53)" />
              <Input label="Unit" value={f2} onChangeText={setF2} placeholder="MT / L / bags" />
              <Input label="Opening stock" value={num} onChangeText={(t) => setNum(t.replace(/[^0-9.]/g, ""))} keyboardType="numeric" />
              <Input label="Reorder level" value={f3} onChangeText={(t) => setF3(t.replace(/[^0-9.]/g, ""))} keyboardType="numeric" />
            </>
          ) : modal?.create?.form === "vehicle" ? (
            <>
              <Input label="TM number" value={f1} onChangeText={setF1} placeholder="e.g. TS09UB4321" autoCapitalize="characters" />
              <Input label="Capacity (m³)" value={num} onChangeText={(t) => setNum(t.replace(/[^0-9.]/g, ""))} keyboardType="numeric" />
            </>
          ) : modal?.action?.input === "batch" ? (
            <Input label="Batch quantity (m³)" value={num} keyboardType="numeric" editable={!busy}
              onChangeText={value=>{ setNum(value.replace(/[^0-9.]/g,"")); }}/>
          ) : modal?.action?.input === "amount" ? (
            <>
              <Input label="Quantity" value={num} onChangeText={(t) => setNum(t.replace(/[^0-9.]/g, ""))} keyboardType="numeric" placeholder="0" />
              <Input
                label={modal?.action?.key === "restock-material" ? "Reason (10–255 characters)" : "Note (optional)"}
                value={text}
                maxLength={modal?.action?.key === "restock-material" ? 255 : 500}
                onChangeText={setText}
                placeholder={modal?.action?.key === "restock-material" ? "Describe supplier receipt or restock" : "e.g. supplier delivery"}
              />
            </>
          ) : (
            <Input label={modal?.action?.key === "acknowledge-incident" ? "Response note (10–500 characters)" : "Reason (optional)"}
              value={text} maxLength={500} onChangeText={setText}
              placeholder={modal?.action?.key === "acknowledge-incident" ? "Describe the action being taken" : "Reason for action"} />
          )}
          <View style={{ flexDirection: "row", gap: spacing.sm, marginTop: spacing.sm }}>
            <View style={{ flex: 1 }}><Button testID="modal-cancel" label="Cancel" variant="outline" onPress={() => setModal(null)} /></View>
            <View style={{ flex: 1 }}><Button testID="modal-confirm" label="Confirm" onPress={submitModal} loading={busy} /></View>
          </View>
        </Pressable>
      </Pressable>
    </Modal>
  );

  if (embedded) return <>{body}{modalUI}</>;

  return (
    <View testID={`staff-collection-${kind}`} style={{ flex: 1, backgroundColor: colors.surface }}>
      <View style={{ height: insets.top }} />
      {error && !data ? (
        <ErrorView message={error} onRetry={reload} />
      ) : (
        <ScrollView
          contentContainerStyle={[styles.content, { paddingBottom: 100 + insets.bottom }]}
          showsVerticalScrollIndicator={false}
          refreshControl={<RefreshControl refreshing={false} onRefresh={refetch} tintColor={colors.brand} />}
        >
          <View style={styles.head}>
            {collectionSymbol ? <VectorSymbol name={collectionSymbol} size={36} /> : null}
            <AppText variant="title" style={styles.title}>{data?.title || "List"}</AppText>
            {!adaptive && data?.create ? (
              <Pressable testID="staff-create" onPress={openCreate} style={[styles.addBtn, { backgroundColor: colors.brand }]}>
                <VectorSymbol name="add" size={18} color={colors.onBrand} />
                <AppText style={{ fontFamily: fonts.semibold, fontSize: 13, color: colors.onBrand }}>{data.create.label}</AppText>
              </Pressable>
            ) : null}
          </View>
          {allItems.length >= 4 ? (
            <View style={[styles.search, { backgroundColor: colors.surfaceSecondary, borderColor: colors.border }]}>
              <VectorSymbol name="search" size={18} color={colors.onSurfaceTertiary} />
              <TextInput
                testID="staff-search"
                value={query}
                onChangeText={setQuery}
                placeholder="Search…"
                placeholderTextColor={colors.onSurfaceTertiary}
                style={{ flex: 1, fontFamily: fonts.regular, fontSize: fontSize.base, color: colors.onSurface, paddingVertical: 0 }}
              />
              {query ? (
                <Pressable testID="staff-search-clear" onPress={() => setQuery("")}>
                  <VectorSymbol name="close" size={18} color={colors.onSurfaceTertiary} />
                </Pressable>
              ) : null}
            </View>
          ) : null}
          {badges.length >= 2 ? (
            <ScrollView horizontal showsHorizontalScrollIndicator={false} contentContainerStyle={{ gap: spacing.sm }}>
              {[null, ...badges].map((b) => {
                const sel = statusFilter === b;
                return (
                  <Pressable
                    key={b || "all"}
                    testID={`staff-filter-${b || "all"}`}
                    onPress={() => setStatusFilter(b)}
                    style={[styles.chip, { backgroundColor: sel ? colors.brand : colors.surfaceSecondary, borderColor: sel ? colors.brand : colors.border }]}
                  >
                    <AppText style={{ fontFamily: fonts.semibold, fontSize: 12, color: sel ? colors.onBrand : colors.onSurfaceSecondary }}>{b || "All"}</AppText>
                  </Pressable>
                );
              })}
            </ScrollView>
          ) : null}
          {body}
        </ScrollView>
      )}
      {modalUI}
    </View>
  );
}

const styles = StyleSheet.create({
  content: { width: "100%", maxWidth: 980, alignSelf: "center", padding: spacing.lg, gap: spacing.lg },
  head: { flexDirection: "row", flexWrap: "wrap", alignItems: "center", gap: spacing.sm },
  title: { flexGrow: 1, minWidth: 0 },
  addBtn: { flexDirection: "row", alignItems: "center", gap: 4, paddingHorizontal: spacing.md, height: 38, borderRadius: radius.pill },
  search: { flexDirection: "row", alignItems: "center", gap: spacing.sm, paddingHorizontal: spacing.md, height: 44, borderRadius: radius.md, borderWidth: 1 },
  chip: { height: 32, paddingHorizontal: spacing.md, borderRadius: radius.pill, borderWidth: 1, alignItems: "center", justifyContent: "center" },
  rowWrap: { paddingHorizontal: spacing.md, paddingVertical: spacing.sm },
  row: { flexDirection: "row", flexWrap: "wrap", alignItems: "center", gap: spacing.sm },
  rowCopy: { flexGrow: 1, flexBasis: 136, minWidth: 0, gap: 2 },
  badge: { maxWidth: "100%" },
  actions: { flexDirection: "row", flexWrap: "wrap", gap: spacing.sm, marginTop: spacing.sm },
  actionBtn: { paddingHorizontal: spacing.md, minHeight: 44, maxWidth: "100%", borderRadius: radius.md, borderWidth: 1, alignItems: "center", justifyContent: "center" },
  backdrop: { flex: 1, backgroundColor: "rgba(0,0,0,0.5)", justifyContent: "center", padding: spacing.lg },
  sheet: { borderRadius: radius.lg, borderWidth: 1, padding: spacing.lg, gap: spacing.md },
});
