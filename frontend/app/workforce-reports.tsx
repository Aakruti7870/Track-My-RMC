import React, { useRef, useState } from "react";
import { ActivityIndicator, Pressable, ScrollView, Share, StyleSheet, View } from "react-native";
import { Ionicons } from "@expo/vector-icons";
import { useLocalSearchParams, useRouter } from "expo-router";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { apiErrorDetail, apiPost, apiPut } from "@/src/api/client";
import { useAuth } from "@/src/auth/AuthContext";
import { useGet } from "@/src/hooks/useApi";
import { ErrorView } from "@/src/components/StateViews";
import { AppText } from "@/src/components/ui/AppText";
import { Badge } from "@/src/components/ui/Badge";
import { Button } from "@/src/components/ui/Button";
import { Card } from "@/src/components/ui/Card";
import { Input } from "@/src/components/ui/Input";
import { useToast } from "@/src/components/ui/Toast";
import { useTheme } from "@/src/theme/ThemeProvider";
import { fonts, fontSize, radius, spacing } from "@/src/theme/tokens";

type Payroll = {
  id: string;
  status: string;
  basic_amount?: number;
  allowances?: number;
  overtime_amount?: number | null;
  deductions?: number;
  paid_days?: number | null;
  net_amount?: number;
  notes?: string | null;
  payment_reference?: string | null;
};

type EmployeeReport = {
  user_id: string;
  user_name: string;
  role: string;
  attendance_days: number;
  completed_shifts: number;
  open_shifts: number;
  attendance_hours: number;
  approved_leave_days: number;
  leave_days_by_type: Record<string, number>;
  completed_client_visits: number;
  approved_expenses: number;
  payroll: Payroll | null;
};

type PlantReport = {
  plant_id: string;
  plant_name: string;
  month: string;
  calendar_days: number;
  employee_count: number;
  present_records: number;
  completed_shift_records: number;
  open_shift_records: number;
  approved_leave_days: number;
  completed_client_visits: number;
  approved_expenses: number;
  payroll_visible: boolean;
  payroll_editable: boolean;
  payroll_total: number | null;
  payroll_status_counts: Record<string, number>;
  employees: EmployeeReport[];
  payroll_note: string;
};

type ReportsResponse = { month: string; reports: PlantReport[] };

type EditingPayroll = { plant: PlantReport; employee: EmployeeReport } | null;

function currentMonth() {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
}

function money(value: number | null | undefined) {
  return `₹${Number(value || 0).toLocaleString("en-IN", { maximumFractionDigits: 2 })}`;
}

function roleLabel(value: string) {
  return value.replaceAll("_", " ").replace(/\b\w/g, (m) => m.toUpperCase());
}

function payrollBadgeColor(status: string, colors: ReturnType<typeof useTheme>["colors"]) {
  if (status === "PAID" || status === "APPROVED") return colors.success;
  if (status === "RETURNED") return colors.error;
  return colors.warning;
}

export default function WorkforceReportsScreen() {
  const { colors } = useTheme();
  const { token, user, hydrating } = useAuth();
  const { view, plantId } = useLocalSearchParams<{ view?: string; plantId?: string }>();
  const payrollOnly = view === "payroll";
  const isOwner = user?.role === "plant_owner" || user?.role === "owner";
  const isAccountant = user?.role === "accountant";
  const router = useRouter();
  const toast = useToast();
  const insets = useSafeAreaInsets();
  const [month, setMonth] = useState(currentMonth);
  const activeAction = useRef(false);
  const [busy, setBusy] = useState(false);
  const [editing, setEditing] = useState<EditingPayroll>(null);
  const [decisionNote, setDecisionNote] = useState("");
  const [paymentReference, setPaymentReference] = useState("");
  const [paymentMethod, setPaymentMethod] = useState("bank_transfer");

  const [basic, setBasic] = useState("");
  const [allowances, setAllowances] = useState("0");
  const [overtime, setOvertime] = useState("0");
  const [deductions, setDeductions] = useState("0");
  const [paidDays, setPaidDays] = useState("0");
  const [payrollNotes, setPayrollNotes] = useState("");

  const allowed = isOwner || isAccountant || (payrollOnly && user?.role === "admin");
  const monthValid = /^\d{4}-(0[1-9]|1[0-2])$/.test(month);
  const query = new URLSearchParams();
  if (payrollOnly) query.set("payroll_only", "true");
  if (typeof plantId === "string") query.set("plant_id", plantId);
  const filter = query.toString();
  const { data, loading, error, reload, refetch } = useGet<ReportsResponse>(
    allowed && monthValid ? `/workforce-reports/monthly/${month}${filter ? "?" + filter : ""}` : null,
  );

  const changeMonth = (value: string) => {
    setMonth(value);
    setEditing(null);
    setDecisionNote("");
    setPaymentReference("");
  };

  const run = async (action: () => Promise<unknown>, success: string) => {
    if (activeAction.current) return false;
    activeAction.current = true;
    setBusy(true);
    try {
      await action();
      toast(success, "success");
      await refetch();
      return true;
    } catch (error: unknown) {
      toast(apiErrorDetail(error, "Action failed"), "error");
      return false;
    } finally {
      activeAction.current = false;
      setBusy(false);
    }
  };

  const openDraft = (plant: PlantReport, employee: EmployeeReport) => {
    const payroll = employee.payroll;
    setEditing({ plant, employee });
    setBasic(String(payroll?.basic_amount ?? ""));
    setAllowances(String(payroll?.allowances ?? 0));
    setOvertime(String(payroll?.overtime_amount ?? 0));
    setDeductions(String(payroll?.deductions ?? 0));
    setPaidDays(String(payroll ? payroll.paid_days ?? "" : employee.attendance_days));
    setPayrollNotes(payroll?.notes || "");
  };

  const saveDraft = async () => {
    if (!token || !editing || editing.plant.month !== month) return;
    const isExactDecimal = (raw: string) => /^\d+(?:\.\d{1,2})?$/.test(raw);
    const basicRaw = basic.trim();
    const allowanceRaw = allowances.trim() || "0";
    const overtimeRaw = overtime.trim() || "0";
    const deductionRaw = deductions.trim() || "0";
    const paidDayCount = Number(paidDays);
    if (
      !basicRaw
      || [basicRaw, allowanceRaw, overtimeRaw, deductionRaw].some((value) => !isExactDecimal(value))
      || !Number.isFinite(paidDayCount)
      || paidDayCount < 0
    ) {
      toast("Enter valid non-negative payroll amounts and paid days", "error");
      return;
    }
    const saved = await run(
      () => apiPut(
        `/workforce-reports/plants/${editing.plant.plant_id}/payroll/${editing.plant.month}/${editing.employee.user_id}/draft`,
        token,
        {
          basic_amount: basicRaw,
          allowances: allowanceRaw,
          overtime_amount: overtimeRaw,
          deductions: deductionRaw,
          paid_days: paidDays.trim() ? paidDayCount : undefined,
          notes: payrollNotes || undefined,
        },
      ),
      "Payroll draft saved",
    );
    if (saved) setEditing(current => current === editing ? null : current);
  };

  const ownerDecision = async (plant: PlantReport, employee: EmployeeReport, action: "APPROVE" | "RETURN") => {
    if (!token || plant.month !== month) return;
    if (action === "RETURN" && !decisionNote.trim()) {
      toast("Enter a reason before returning payroll", "error");
      return;
    }
    const decided = await run(
      () => apiPost(
        `/workforce-reports/plants/${plant.plant_id}/payroll/${plant.month}/${employee.user_id}/owner-decision`,
        token,
        { action, note: decisionNote || undefined },
      ),
      action === "APPROVE" ? "Payroll approved" : "Payroll returned",
    );
    if (decided) setDecisionNote("");
  };

  const markPaid = async (plant: PlantReport, employee: EmployeeReport) => {
    if (!token || plant.month !== month) return;
    const reference = paymentReference.trim();
    if (!reference || reference.length > 100) {
      toast("Enter a payment reference of up to 100 characters", "error");
      return;
    }
    const methods = ["cash", "upi", "bank_transfer", "cheque"];
    if (!methods.includes(paymentMethod.trim().toLowerCase())) {
      toast("Payment method: cash / upi / bank_transfer / cheque", "error");
      return;
    }
    const paid = await run(
      () => apiPost(
        `/workforce-reports/plants/${plant.plant_id}/payroll/${plant.month}/${employee.user_id}/mark-paid`,
        token,
        {
          payment_method: paymentMethod.trim().toLowerCase(),
          payment_reference: reference,
        },
      ),
      "Payroll marked paid and posted to finance",
    );
    if (paid) setPaymentReference("");
  };

  const shareReport = async (report: PlantReport) => {
    const lines = [
      `${report.plant_name} · Workforce Report · ${report.month}`,
      `Employees: ${report.employee_count}`,
      `Attendance records: ${report.present_records}`,
      `Approved leave days: ${report.approved_leave_days}`,
      `Completed client visits: ${report.completed_client_visits}`,
      `Approved staff expenses: ${money(report.approved_expenses)}`,
      ...(report.payroll_visible ? [`Payroll total on record: ${money(report.payroll_total)}`] : []),
      "",
      ...report.employees.map((e) => `${e.user_name}: ${e.attendance_days} attendance days · ${e.approved_leave_days} leave days${report.payroll_visible ? ` · payroll ${e.payroll?.status || "NOT PREPARED"}` : ""}`),
      "",
      report.payroll_note,
    ];
    await Share.share({ message: lines.join("\n") });
  };

  if (hydrating) return <ActivityIndicator accessibilityLabel="Loading account" color={colors.brand} />;

  if (!allowed) {
    return (
      <View style={[styles.center, { backgroundColor: colors.surface }]}>
        <AppText variant="heading">Payroll reporting is restricted.</AppText>
        <AppText variant="caption" center>Open Workforce Reports with a Plant Owner or Accountant account. Plant Admin accounts can open Payroll with an approved view grant.</AppText>
        <Button label="Go Back" onPress={() => router.back()} />
      </View>
    );
  }

  const reports = data?.reports ?? [];
  const canManagePayroll = reports.some(report => report.payroll_editable);
  const canReviewPayroll = isOwner && reports.some(report => report.payroll_visible);
  return (
    <View style={{ flex: 1, backgroundColor: colors.surface }}>
      <View style={{ height: insets.top }} />
      <View style={styles.header}>
        <Pressable accessibilityRole="button" accessibilityLabel="Go back" onPress={() => router.back()} style={[styles.back, { backgroundColor: colors.surfaceSecondary }]}>
          <Ionicons name="chevron-back" size={22} color={colors.onSurface} />
        </Pressable>
        <View style={{ flex: 1 }}>
          <AppText variant="title">{payrollOnly ? "Payroll" : "Workforce Reports"}</AppText>
          <AppText variant="caption">Monthly evidence · Payroll control</AppText>
        </View>
      </View>

      <ScrollView contentContainerStyle={{ padding: spacing.lg, paddingBottom: 120, gap: spacing.lg }} showsVerticalScrollIndicator={false}>
        <Card style={{ gap: spacing.md }}>
          <View style={styles.titleRow}>
            <View style={[styles.iconCircle, { backgroundColor: colors.surfaceSecondary }]}>
              <Ionicons name="calendar-outline" size={20} color={colors.brand} />
            </View>
            <View style={{ flex: 1 }}>
              <AppText variant="heading">Reporting month</AppText>
              <AppText variant="caption">Use YYYY-MM. Salary is never inferred automatically.</AppText>
            </View>
          </View>
          <Input label="Month" value={month} onChangeText={changeMonth} editable={!busy} placeholder="2026-08" />
          {!monthValid ? <AppText variant="caption" color={colors.error}>Enter the month in YYYY-MM format.</AppText> : null}
          <Button label="Refresh Report" variant="outline" loading={loading} disabled={!monthValid || busy} onPress={reload} />
        </Card>

        {canReviewPayroll ? (
          <Card style={{ gap: spacing.sm }}>
            <AppText variant="label">Owner decision note</AppText>
            <Input label="Decision note" value={decisionNote} onChangeText={setDecisionNote} placeholder="Required when returning payroll" autoCapitalize="sentences" />
          </Card>
        ) : null}

        {canManagePayroll ? (
          <Card style={{ gap: spacing.sm }}>
            <AppText variant="label">Payment posting</AppText>
            <AppText variant="caption">Used only when marking an Owner-approved payroll as paid.</AppText>
            <Input label="Payment method" value={paymentMethod} onChangeText={setPaymentMethod} placeholder="bank_transfer / upi / cash / cheque" autoCapitalize="none" />
            <Input label="Payment reference" value={paymentReference} onChangeText={setPaymentReference} placeholder="UTR / transaction / cheque reference" />
          </Card>
        ) : null}

        {editing ? (
          <Card style={{ gap: spacing.md }}>
            <View style={styles.titleRow}>
              <View style={{ flex: 1 }}>
                <AppText variant="heading">Prepare Payroll · {editing.employee.user_name}</AppText>
                <AppText variant="caption">Evidence: {editing.employee.attendance_days} attendance days · {editing.employee.approved_leave_days} approved leave days</AppText>
              </View>
              <Pressable onPress={() => setEditing(null)}><Ionicons name="close" size={22} color={colors.onSurfaceSecondary} /></Pressable>
            </View>
            <Input label="Basic amount" value={basic} onChangeText={setBasic} keyboardType="decimal-pad" placeholder="0" />
            <Input label="Allowances" value={allowances} onChangeText={setAllowances} keyboardType="decimal-pad" placeholder="0" />
            <Input label="Overtime amount" value={overtime} onChangeText={setOvertime} keyboardType="decimal-pad" placeholder="0" />
            <Input label="Deductions" value={deductions} onChangeText={setDeductions} keyboardType="decimal-pad" placeholder="0" />
            <Input label="Paid days" value={paidDays} onChangeText={setPaidDays} keyboardType="decimal-pad" placeholder="0" />
            <Input label="Notes" value={payrollNotes} onChangeText={setPayrollNotes} placeholder="Payroll note" autoCapitalize="sentences" />
            <Button label="Save Draft for Owner Approval" loading={busy} onPress={saveDraft} />
          </Card>
        ) : null}

        {error ? <ErrorView message={error} onRetry={reload} /> : null}
        {monthValid && !loading && !error && !reports.length ? (
          <Card><AppText variant="bodyMuted">No plants are available for this report.</AppText></Card>
        ) : null}
        {reports.map((report) => (
          <View key={report.plant_id} style={{ gap: spacing.lg }}>
            <Card style={{ gap: spacing.md }}>
              <View style={styles.titleRow}>
                <View style={{ flex: 1 }}>
                  <AppText variant="heading">{report.plant_name}</AppText>
                  <AppText variant="caption">{report.month} · {report.calendar_days} calendar days</AppText>
                </View>
                <Button label="Share" size="sm" variant="outline" onPress={() => shareReport(report)} />
              </View>
              <View style={styles.metrics}>
                <Metric label="Employees" value={String(report.employee_count)} />
                <Metric label="Attendance" value={String(report.present_records)} />
                <Metric label="Leave days" value={String(report.approved_leave_days)} />
                <Metric label="Visits" value={String(report.completed_client_visits)} />
                <Metric label="Staff expenses" value={money(report.approved_expenses)} compact />
                {report.payroll_visible ? <Metric label="Payroll" value={money(report.payroll_total)} compact /> : null}
              </View>
              {report.open_shift_records > 0 ? (
                <View style={[styles.warningBox, { backgroundColor: colors.surfaceSecondary }]}>
                  <Ionicons name="alert-circle-outline" size={18} color={colors.warning} />
                  <AppText variant="caption" style={{ flex: 1 }}>{report.open_shift_records} attendance record(s) have Punch In without Punch Out.</AppText>
                </View>
              ) : null}
              <AppText variant="caption">{report.payroll_note}</AppText>
            </Card>

            <Card style={{ gap: spacing.md }}>
              <AppText variant="heading">Employee monthly records</AppText>
              {report.employees.length === 0 ? <AppText variant="caption">No active plant workforce found.</AppText> : report.employees.map((employee) => {
                const payroll = employee.payroll;
                return (
                  <View key={employee.user_id} style={[styles.employee, { borderColor: colors.border }]}>
                    <View style={styles.titleRow}>
                      <View style={{ flex: 1 }}>
                        <AppText style={{ fontFamily: fonts.semibold, color: colors.onSurface }}>{employee.user_name}</AppText>
                        <AppText variant="caption">{roleLabel(employee.role)}</AppText>
                      </View>
                      {report.payroll_visible ? <Badge label={payroll?.status || "NOT PREPARED"} color={payroll ? payrollBadgeColor(payroll.status, colors) : colors.onSurfaceTertiary} /> : null}
                    </View>

                    <View style={styles.evidenceGrid}>
                      <Evidence label="Attendance" value={`${employee.attendance_days} days`} />
                      <Evidence label="Completed shifts" value={String(employee.completed_shifts)} />
                      <Evidence label="Hours" value={String(employee.attendance_hours)} />
                      <Evidence label="Approved leave" value={`${employee.approved_leave_days} days`} />
                      <Evidence label="Client visits" value={String(employee.completed_client_visits)} />
                      <Evidence label="Expenses" value={money(employee.approved_expenses)} />
                    </View>

                    {payroll ? (
                      <View style={[styles.payrollBox, { backgroundColor: colors.surfaceSecondary }]}>
                        <View style={{ flex: 1 }}>
                          <AppText variant="label">Payroll on record</AppText>
                          <AppText style={{ fontFamily: fonts.displayBold, fontSize: fontSize.xl, color: colors.onSurface }}>{money(payroll.net_amount)}</AppText>
                          <AppText variant="caption">Paid days: {payroll.paid_days ?? "—"}</AppText>
                          {payroll.payment_reference ? <AppText variant="caption">Ref: {payroll.payment_reference}</AppText> : null}
                        </View>
                      </View>
                    ) : null}

                    {report.payroll_editable && (!payroll || ["DRAFT", "RETURNED"].includes(payroll.status)) ? (
                      <Button label={payroll ? "Edit Payroll Draft" : "Prepare Payroll"} size="sm" onPress={() => openDraft(report, employee)} />
                    ) : null}
                    {report.payroll_editable && payroll?.status === "APPROVED" ? (
                      <Button label="Mark Paid + Post to Finance" size="sm" loading={busy} onPress={() => markPaid(report, employee)} />
                    ) : null}
                    {isOwner && report.payroll_visible && payroll?.status === "DRAFT" ? (
                      <View style={styles.actions}>
                        <Button label="Approve" size="sm" loading={busy} onPress={() => ownerDecision(report, employee, "APPROVE")} />
                        <Button label="Return" size="sm" variant="outline" loading={busy} onPress={() => ownerDecision(report, employee, "RETURN")} />
                      </View>
                    ) : null}
                    {isOwner && report.payroll_visible && payroll?.status === "APPROVED" ? (
                      <Button label="Return for Correction" size="sm" variant="outline" loading={busy} onPress={() => ownerDecision(report, employee, "RETURN")} />
                    ) : null}
                  </View>
                );
              })}
            </Card>
          </View>
        ))}
      </ScrollView>
    </View>
  );
}

function Metric({ label, value, compact }: { label: string; value: string; compact?: boolean }) {
  const { colors } = useTheme();
  return (
    <View style={[styles.metric, { backgroundColor: colors.surfaceSecondary }]}>
      <AppText style={{ fontFamily: fonts.displayBold, fontSize: compact ? fontSize.lg : fontSize.xl, color: colors.onSurface }} numberOfLines={1}>{value}</AppText>
      <AppText variant="caption" center>{label}</AppText>
    </View>
  );
}

function Evidence({ label, value }: { label: string; value: string }) {
  const { colors } = useTheme();
  return (
    <View style={[styles.evidence, { backgroundColor: colors.surfaceSecondary }]}>
      <AppText variant="caption">{label}</AppText>
      <AppText style={{ fontFamily: fonts.semibold, color: colors.onSurface }}>{value}</AppText>
    </View>
  );
}

const styles = StyleSheet.create({
  center: { flex: 1, alignItems: "center", justifyContent: "center", gap: spacing.md, padding: spacing.xl },
  header: { flexDirection: "row", alignItems: "center", gap: spacing.md, paddingHorizontal: spacing.lg, paddingTop: spacing.sm, paddingBottom: spacing.md },
  back: { width: 42, height: 42, borderRadius: 21, alignItems: "center", justifyContent: "center" },
  titleRow: { flexDirection: "row", alignItems: "center", gap: spacing.md },
  iconCircle: { width: 40, height: 40, borderRadius: 20, alignItems: "center", justifyContent: "center" },
  metrics: { flexDirection: "row", flexWrap: "wrap", gap: spacing.sm },
  metric: { width: "31%", minHeight: 76, borderRadius: radius.md, padding: spacing.sm, alignItems: "center", justifyContent: "center" },
  warningBox: { flexDirection: "row", alignItems: "center", gap: spacing.sm, padding: spacing.md, borderRadius: radius.md },
  employee: { borderWidth: 1, borderRadius: radius.md, padding: spacing.md, gap: spacing.md },
  evidenceGrid: { flexDirection: "row", flexWrap: "wrap", gap: spacing.sm },
  evidence: { width: "48%", borderRadius: radius.sm, padding: spacing.sm, gap: 2 },
  payrollBox: { flexDirection: "row", borderRadius: radius.md, padding: spacing.md },
  actions: { flexDirection: "row", justifyContent: "flex-end", gap: spacing.sm },
});
