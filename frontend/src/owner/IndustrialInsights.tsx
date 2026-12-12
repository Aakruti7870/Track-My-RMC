import { useState } from "react";
import { View } from "react-native";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { ErrorView } from "@/src/components/StateViews";
import { useGet } from "@/src/hooks/useApi";
import { OwnerGlass } from "./OwnerUI";

type Snapshot = {
  as_of: string;
  demand: { observed_order_days: number; history_calendar_days: number; historical_order_m3: number;
    daily_observed_order_baseline_m3: number | null; scheduled_order_m3_next_7_days: number; baseline_note: string };
  maintenance: { id: string; registration_number: string; status: string; last_report: string | null;
    reports_30d: number; review_signal: string }[];
  passports: { id: string; load_number: number; order_number: string; concrete_grade: string;
    quantity_m3: number; status: string; ledger_batches: number; completed_batch_records: number;
    engineer_tests: number; failed_tests: number; passed_tests: number; legacy_tests: number;
    order_level_tests_not_attributed: number; challan_number: string | null; pod_recorded_at: string | null }[];
};

export function IndustrialInsights({ plantId }: { plantId: string }) {
  const [open, setOpen] = useState(false);
  const { data, loading, error, reload } = useGet<Snapshot>(
    open ? "/owner/plants/" + encodeURIComponent(plantId) + "/industrial-insights" : null,
  );
  const visible = !error && !loading ? data : null;
  return <OwnerGlass highlighted={false} style={{ padding: 10, gap: 8 }}>
    <Button label={open ? "Hide industrial intelligence" : "Industrial Intelligence"}
      variant="outline" expanded={open} onPress={() => setOpen(value => !value)} />
    {open ? <>
      <AppText variant="caption">Read-only operational intelligence. No automatic plant control or quality approval.</AppText>
      <Button label="Refresh evidence" variant="ghost" disabled={loading} onPress={() => void reload()} />
      {loading ? <AppText variant="caption">Loading plant evidence…</AppText> : null}
      {error ? <ErrorView message={error} onRetry={reload} /> : null}
      {visible ? <>
        <AppText variant="label">Demand planning · rule-based baseline</AppText>
        <AppText variant="caption">{visible.demand.observed_order_days}/28 historical days with qualifying orders</AppText>
        <AppText>Observed-day average: {visible.demand.daily_observed_order_baseline_m3 ?? "Insufficient history"} m³</AppText>
        <AppText>Scheduled next 7 days: {visible.demand.scheduled_order_m3_next_7_days} m³</AppText>
        <AppText variant="caption">{visible.demand.baseline_note}</AppText>
        <AppText variant="label">Maintenance review · up to 50 mixers</AppText>
        <AppText variant="caption">Driver-reported history, not sensor diagnostics, service due dates or predicted failures. No trigger does not mean safe.</AppText>
        {!visible.maintenance.length ? <AppText variant="caption">No active mixers recorded.</AppText> : null}
        {visible.maintenance.map(m => <View key={m.id} style={{ gap: 3 }}>
          <AppText variant="label">{m.registration_number} · {m.review_signal.replace(/_/g, " ")}</AppText>
          <AppText variant="caption">Reports in 30 days: {m.reports_30d} · Last: {m.last_report ? new Date(m.last_report).toLocaleString() : "Not recorded"}</AppText>
        </View>)}
        <AppText variant="label">Digital quality passport · latest 30 loads</AppText>
        <AppText variant="caption">Record presence only; not a certified compliance or strength acceptance document.</AppText>
        {!visible.passports.length ? <AppText variant="caption">No recent loads recorded.</AppText> : null}
        {visible.passports.map(p => <View key={p.id} style={{ gap: 3 }}>
          <AppText variant="label">{p.order_number} · Load {p.load_number} · {p.concrete_grade}</AppText>
          <AppText variant="caption">{p.quantity_m3} m³ · {p.status}</AppText>
          <AppText>Ledger batches: {p.ledger_batches} · Completed batch records: {p.completed_batch_records}</AppText>
          <AppText>Engineer tests: {p.engineer_tests} · Passed: {p.passed_tests} · Failed: {p.failed_tests}</AppText>
          <AppText variant="caption">Legacy tests: {p.legacy_tests} · Order-only tests (not attributed): {p.order_level_tests_not_attributed}</AppText>
          <AppText>Challan: {p.challan_number ?? "Not recorded"} · POD: {p.pod_recorded_at ? "Recorded" : "Not recorded"}</AppText>
        </View>)}
        <AppText variant="caption">Snapshot: {new Date(visible.as_of).toLocaleString()}</AppText>
      </> : null}
    </> : null}
  </OwnerGlass>;
}
