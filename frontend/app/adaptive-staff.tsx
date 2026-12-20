import { addCustomerPath, canAddCustomer } from "@/src/navigation/plantCustomers";
import React, { useCallback, useState } from "react";
import { ActivityIndicator, ScrollView, View } from "react-native";
import { Redirect, useFocusEffect, useRouter, type Href } from "expo-router";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { useAuth, type Me } from "@/src/auth/AuthContext";
import { canOpenStandardModule, roleRouteFor } from "@/src/auth/roleRoutes";
import { staffModulesForScope, STAFF_MODULE_PERMISSIONS, type StaffModuleGrant } from "@/src/screens/StaffModuleDirectory";
import { useGet } from "@/src/hooks/useApi";
import { apiErrorDetail, apiPost } from "@/src/api/client";
import { useHomeAttendance } from "@/src/hooks/useHomeAttendance";
import { HomeAttendanceCard } from "@/src/components/HomeAttendanceCard";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Card } from "@/src/components/ui/Card";
import { ErrorView } from "@/src/components/StateViews";
import { StaffCollection } from "@/src/screens/StaffCollection";
import { useTheme } from "@/src/theme/ThemeProvider";
import { spacing } from "@/src/theme/tokens";

const collections = [
  { key:"dispatch_queue", kind:"dispatch", title:"Dispatch" },
  { key:"production_queue", kind:"production", title:"Production" },
  { key:"quality_register", kind:"quality", title:"Quality" },
  { key:"fleet_availability", kind:"fleet", title:"Fleet" },
  { key:"material_inventory", kind:"inventory", title:"Inventory" },
  { key:"billing_ledger", kind:"invoices", title:"Invoices" },
  { key:"billing_ledger", kind:"ledger", title:"Ledger" },
  { key:"challan_gate_pass", kind:"challans", title:"Challan & Gate Pass" },
  { key:"payroll", kind:"payroll", title:"Payroll" },
  { key:"mix_designs", kind:"mix-designs", title:"Mix Designs" },
  { key:"diesel_ledger", kind:"diesel", title:"Diesel Ledger" },
  { key:"suppliers", kind:"suppliers", title:"Suppliers" },
  { key:"purchases", kind:"purchases", title:"Purchase Receipts" },
  { key:"quotations", kind:"quotations", title:"Quotations" },
  { key:"expenses", kind:"expenses", title:"Expenses" },
  { key:"rate_cards", kind:"rate-cards", title:"Rate Cards" },
  { key:"workforce", kind:"workforce", title:"Workforce & Attendance" },
  { key:"incidents", kind:"incidents", title:"Incidents" },
  { key:"plant_reports", kind:"reports", title:"Plant Reports" },
  { key:"driver_roster", kind:"driver-roster", title:"Driver Roster" },
  { key:"employee_master", kind:"employees", title:"Employee Master" },
] as const;

function Workspace({ me, reload }: { me:Me; reload:()=>void }) {
  const { colors } = useTheme();
  const insets = useSafeAreaInsets();
  const router = useRouter();
  const { signOut, token } = useAuth();
  const [switching, setSwitching] = useState(false);
  const [switchError, setSwitchError] = useState("");
  const workspace = me.adaptive_workspace;
  async function selectRole(role:string) {
    if (!token || !workspace || switching) return;
    setSwitching(true);
    setSwitchError("");
    try {
      await apiPost("/staff/adaptive-workspace/operational-role", token, {version:workspace.version, role});
      reload();
    } catch (error) {
      setSwitchError(apiErrorDetail(error, "Unable to change operational role."));
    } finally {
      setSwitching(false);
    }
  }
  const attendance = useHomeAttendance("staff");
  const [selected, setSelected] = useState<string>("");
  const allowed = collections.filter(c=>me.adaptive_workspace?.modules.includes(c.key));
  const current = allowed.find(c=>c.kind===selected) ?? allowed[0];
  const { data: grants, loading: grantsLoading, error: grantsError, reload: reloadGrants } =
    useGet<{ plant_id: string; role: string; permissions: StaffModuleGrant[] }>("/staff/module-permissions");
  useFocusEffect(useCallback(() => { void reloadGrants(); }, [reloadGrants]));
  const standardModules = current && !grantsLoading && !grantsError
    && canOpenStandardModule(me.role, me.adaptive_workspace, grants, current.key)
    ? staffModulesForScope(me.role, "all").filter(module => STAFF_MODULE_PERMISSIONS[module.key] === current.key)
    : [];
  return <ScrollView testID="adaptive-staff-home" style={{flex:1,backgroundColor:colors.surface}}
    contentContainerStyle={{padding:spacing.lg,paddingTop:Math.max(insets.top,spacing.lg),paddingBottom:insets.bottom+spacing.lg,gap:spacing.md,width:"100%",maxWidth:980,alignSelf:"center"}}>
    <Card style={{gap:spacing.sm}}>
      <AppText variant="caption">Staff workspace</AppText>
      <AppText variant="title">{me.adaptive_workspace?.label || "My workspace"}</AppText>
      <AppText variant="body">{me.name}</AppText>
      <AppText variant="caption">Assigned collections show explicitly approved actions when available. Other cross-role modules remain read-only. Open standard modules for your existing duties.</AppText>
      {!!workspace?.operational_roles?.length && <View style={{gap:spacing.sm}}>
        <AppText variant="body">Active role: {workspace.active_operational_role?.replaceAll("_"," ")}</AppText>
        <View style={{flexDirection:"row",flexWrap:"wrap",gap:spacing.sm}}>
          {workspace.operational_roles.map(role=><Button key={role} fullWidth={false}
            label={role.replaceAll("_"," ")} disabled={switching || role===workspace.active_operational_role}
            onPress={()=>void selectRole(role)}/>)}
        </View>
        {switchError ? <AppText accessibilityRole="alert">{switchError}</AppText> : null}
      </View>}
      {!grantsLoading && !grantsError && canOpenStandardModule(me.role, workspace, grants, "quotations")
        && canAddCustomer(me.role, grants) ? (
        <Button label="Add Customer" onPress={() => router.push(addCustomerPath(grants?.plant_id))} />
      ) : null}
      <Button label="Standard duties" variant="outline" onPress={()=>router.push(roleRouteFor(me.role) as Href)}/>
    </Card>
    <HomeAttendanceCard attendance={attendance}/>
    <View style={{flexDirection:"row",flexWrap:"wrap",gap:spacing.sm}}>
      {allowed.map(c=><Button key={c.kind} testID={"adaptive-module-"+c.kind} fullWidth={false}
        label={c.title} variant={current?.kind===c.kind?"primary":"outline"} onPress={()=>setSelected(c.kind)}/>)}
    </View>
    {current && (grantsLoading || grantsError || standardModules.length > 0) ? (
      <Card style={{gap: spacing.sm}}>
        <AppText variant="heading">Standard module access</AppText>
        {grantsLoading ? <AppText variant="caption">Checking permissions…</AppText> : grantsError ? (
          <>
            <AppText variant="caption">Unable to verify standard permissions. Operational shortcuts are hidden.</AppText>
            <Button label="Retry permissions" variant="outline" onPress={() => { void reloadGrants(); }}/>
          </>
        ) : standardModules.map(module => (
          <Button key={module.key} testID={"adaptive-standard-" + module.key}
            label={"Open " + module.label} variant="outline" onPress={() => router.push(module.route)}/>
        ))}
      </Card>
    ) : null}
    {current ? <StaffCollection key={current.kind+":"+(workspace?.active_operational_role??"")} kind={current.kind} adaptive embedded/> : <AppText>No modules assigned.</AppText>}
    <Button label="Sign out" variant="outline" onPress={()=>void signOut().finally(()=>router.replace("/login"))}/>
  </ScrollView>;
}

export default function AdaptiveStaff() {
  const { hydrating, token, user } = useAuth();
  const { colors } = useTheme();
  const { data, loading, error, reload } = useGet<Me>(token ? "/me" : null);
  useFocusEffect(useCallback(()=>{void reload();},[reload]));
  if (hydrating) return null;
  if (!token || !user) return <Redirect href="/login"/>;
  if (loading || (!data && !error)) return <View style={{flex:1,alignItems:"center",justifyContent:"center"}}><ActivityIndicator color={colors.brand}/></View>;
  if (error || !data) return <ErrorView message={error || "Unable to verify staff workspace"} onRetry={reload}/>;
  if (data.id!==user.id || roleRouteFor(data.role,data.adaptive_workspace)!=="/adaptive-staff") {
    return <Redirect href={roleRouteFor(user.role) as Href}/>;
  }
  return <Workspace key={data.adaptive_workspace?.version} me={data} reload={reload}/>;
}
