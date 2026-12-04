import React, { useCallback, useState } from "react";
import { ActivityIndicator, ScrollView, View } from "react-native";
import { Redirect, useFocusEffect, useRouter, type Href } from "expo-router";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { useAuth, type Me } from "@/src/auth/AuthContext";
import { roleRouteFor } from "@/src/auth/roleRoutes";
import { useGet } from "@/src/hooks/useApi";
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
] as const;

function Workspace({ me }: { me:Me }) {
  const { colors } = useTheme();
  const insets = useSafeAreaInsets();
  const router = useRouter();
  const { signOut } = useAuth();
  const attendance = useHomeAttendance("staff");
  const [selected, setSelected] = useState<string>("");
  const allowed = collections.filter(c=>me.adaptive_workspace?.modules.includes(c.key));
  const current = allowed.find(c=>c.kind===selected) ?? allowed[0];
  return <ScrollView testID="adaptive-staff-home" style={{flex:1,backgroundColor:colors.surface}}
    contentContainerStyle={{padding:spacing.lg,paddingTop:Math.max(insets.top,spacing.lg),paddingBottom:insets.bottom+spacing.lg,gap:spacing.md,width:"100%",maxWidth:980,alignSelf:"center"}}>
    <Card style={{gap:spacing.sm}}>
      <AppText variant="caption">Staff workspace</AppText>
      <AppText variant="title">{me.adaptive_workspace?.label || "My workspace"}</AppText>
      <AppText variant="body">{me.name}</AppText>
      <AppText variant="caption">Combined read-only collections. Your existing job duties and permissions are unchanged.</AppText>
      <Button label="Standard duties" variant="outline" onPress={()=>router.push(roleRouteFor(me.role) as Href)}/>
    </Card>
    <HomeAttendanceCard attendance={attendance}/>
    <View style={{flexDirection:"row",flexWrap:"wrap",gap:spacing.sm}}>
      {allowed.map(c=><Button key={c.kind} testID={"adaptive-module-"+c.kind} fullWidth={false}
        label={c.title} variant={current?.kind===c.kind?"primary":"outline"} onPress={()=>setSelected(c.kind)}/>)}
    </View>
    {current ? <StaffCollection key={current.kind} kind={current.kind} adaptive embedded/> : <AppText>No modules assigned.</AppText>}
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
  return <Workspace key={data.adaptive_workspace?.version} me={data}/>;
}
