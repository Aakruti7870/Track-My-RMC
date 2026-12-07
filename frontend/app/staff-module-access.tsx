import React, { useCallback, useEffect, useState } from "react";
import { Pressable, Switch, TextInput, View } from "react-native";
import { Redirect, useRouter } from "expo-router";
import { Ionicons } from "@expo/vector-icons";
import { VectorSymbol } from "@/src/components/VectorSymbol";
import type { VectorSymbolName } from "@/src/components/VectorSymbol";
import { apiGet, apiPost, apiPut } from "@/src/api/client";
import { useAuth } from "@/src/auth/AuthContext";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { useToast } from "@/src/components/ui/Toast";
import { OwnerFrame, OwnerGlass, OwnerList, useOwnerPalette } from "@/src/owner/OwnerUI";

type Plant = { id: string; name: string };
type Staff = { id: string; name: string; role: string; active: boolean };
type Flags = { view: boolean; create:boolean; edit: boolean; approve: boolean; export:boolean };
type Grant = Flags & { key: string; label: string; ceiling: Flags; overridden: boolean };
type GrantsResponse = { permissions: Grant[] };
type GrantEdit = Flags & { key: string };
type AdaptiveReview = {version:number;requested_mode:string;active_workspaces:number;approved_workspaces:number;assignments:{staff_user_id:string|null;label:string;planned_email:string;modules:string[];actions?:string[];operational_roles?:string[];default_operational_role?:string|null}[];employees:{id:string;name:string;role:string}[]};
const MODULE_SYMBOLS: Record<string, VectorSymbolName> = {
  dispatch_queue: "dispatch-queue",
  fleet_availability: "fleet-availability",
  challan_gate_pass: "delivery-challan",
  material_inventory: "material-inventory",
  billing_ledger: "billing",
  payroll: "payroll",
  production_queue: "production-queue",
  quality_register: "quality-register",
  mix_designs: "mix-designs",
  diesel_ledger: "diesel-ledger",
  suppliers: "suppliers",
  purchases: "purchases",
  quotations: "quotations",
  expenses: "expenses",
  rate_cards: "rate-cards",
  workforce: "attendance",
  incidents: "incident-register",
  plant_reports: "plant-reports",
  driver_roster: "drivers",
  employee_master: "employee-master-salary",
};

export default function StaffModuleAccess() {
  const { hydrating, token, user } = useAuth();
  const router = useRouter();
  const p = useOwnerPalette();
  const toast = useToast();
  const isOwner = user?.role === "owner" || user?.role === "plant_owner";
  const [managerAllowed,setManagerAllowed]=useState(false);
  const [checkingManager,setCheckingManager]=useState(true);
  useEffect(()=>{
    if (!token || isOwner) {setCheckingManager(false);return;}
    let active=true;
    apiGet<{enabled:boolean;can_manage_permissions?:boolean}>("/staff/manager-access",token)
      .then(r=>{if(active)setManagerAllowed(r.enabled && r.can_manage_permissions===true);})
      .catch(()=>{if(active)setManagerAllowed(false);})
      .finally(()=>{if(active)setCheckingManager(false);});
    return ()=>{active=false;};
  },[token,isOwner]);
  const [plants, setPlants] = useState<Plant[]>([]);
  const [plant, setPlant] = useState("");
  const [staff, setStaff] = useState<Staff[]>([]);
  const [staffId, setStaffId] = useState("");
  const [grants, setGrants] = useState<Grant[]>([]);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [dirty, setDirty] = useState(false);
  const [error, setError] = useState("");
  const [adaptive,setAdaptive] = useState<AdaptiveReview|null>(null);
  const [adaptiveReason,setAdaptiveReason] = useState("");
  const [adaptiveBusy,setAdaptiveBusy] = useState(false);
  const [adaptiveError,setAdaptiveError] = useState("");
  const [adaptivePlant,setAdaptivePlant] = useState("");
  const reviewAdaptive = async () => {
    if (!token || !plant || !isOwner) return;
    const requestedPlant=plant;
    setAdaptiveBusy(true);setAdaptiveError("");setAdaptive(null);setAdaptiveReason("");
    try {
      const review=await apiGet<AdaptiveReview>("/owner/plants/"+requestedPlant+"/adaptive-workspace",token);
      setAdaptive(review);setAdaptivePlant(requestedPlant);
    } catch(e:any) {setAdaptiveError(e.detail||"Unable to load adaptive allocation");}
    finally {setAdaptiveBusy(false);}
  };
  const decideAdaptive = async (approve:boolean) => {
    if(!token||!adaptive||adaptivePlant!==plant||adaptiveReason.trim().length<10||adaptiveBusy)return;
    setAdaptiveBusy(true);setAdaptiveError("");
    try {
      await apiPost("/owner/plants/"+plant+"/adaptive-workspace",token,{version:adaptive.version,approve,reason:adaptiveReason.trim()});
      toast(approve?"Allocation approved; Central Admin may activate":"Adaptive approvals and access revoked","success");
      await reviewAdaptive();
    } catch(e:any) {setAdaptiveError(e.detail||"Unable to update adaptive approval");}
    finally {setAdaptiveBusy(false);}
  };

  useEffect(() => {
    if (!token || (!isOwner && !managerAllowed)) return;
    let active = true;
    apiGet<{ plants: Plant[] }>("/master/my-plants", token).then(r => {
      if (!active) return;
      setPlants(r.plants || []);
      setPlant(r.plants?.[0]?.id || "");
    }).catch((e: any) => { if (active) { setLoading(false); setError(e.detail || "Could not load plants"); } });
    return () => { active = false; };
  }, [token, isOwner,managerAllowed]);

  useEffect(() => {
    if (!token || !plant) return;
    let active = true;
    setStaffId(""); setStaff([]); setGrants([]); setError(""); setLoading(true);
    apiGet<{ people: Staff[] }>("/master/plants/" + plant + "/people", token).then(r => {
      if (!active) return;
      const team = (r.people || []).filter(s => s.active && [
        "admin","dispatcher","operator","supervisor","accountant",
        "quality_engineer","fleet_manager","store_manager",
      ].includes(s.role));
      setStaff(team);
      setStaffId(team[0]?.id || "");
      if (!team.length) setLoading(false);
    }).catch((e: any) => { if (active) { setLoading(false); setError(e.detail || "Could not load staff"); } });
    return () => { active = false; };
  }, [token, plant]);

  const refresh = useCallback(async () => {
    if (!token || !plant || !staffId) return;
    setLoading(true); setError("");
    try {
      const response = await apiGet<GrantsResponse>(
        "/owner/plants/" + plant + "/staff/" + staffId + "/module-permissions", token
      );
      setGrants(response.permissions);
      setDirty(false);
    } catch (e: any) {
      setGrants([]);
      setError(e.detail || "Unable to load staff permissions");
    } finally { setLoading(false); }
  }, [token, plant, staffId]);
  useEffect(() => { void refresh(); }, [refresh]);

  const update = (key: string, action: keyof Flags, enabled: boolean) => {
    setDirty(true);
    setGrants(old => old.map(g => {
      if (g.key !== key || (enabled && !g.ceiling[action])) return g;
      if (action === "view" && !enabled) return { ...g, view: false,create:false, edit: false, approve: false,export:false };
      if (action === "edit" && enabled) return { ...g, view: true, edit: true };
      if (action === "approve" && enabled) return { ...g, view: true, approve: true };
      return { ...g, [action]: enabled };
    }));
  };
  const save = async () => {
    if (!token || !plant || !staffId || grants.length === 0 || !dirty) return;
    setSaving(true);
    try {
      const permissions: GrantEdit[] = grants.map(g => ({
        key: g.key, view: g.view,create:g.create, edit: g.edit, approve: g.approve,export:g.export,
      }));
      const result = await apiPut<GrantsResponse>(
        "/owner/plants/" + plant + "/staff/" + staffId + "/module-permissions",
        token, { permissions }
      );
      setGrants(result.permissions); setDirty(false);
      toast("Staff permissions saved and audited", "success");
    } catch (e: any) { toast(e.detail || "Permission update failed", "error"); }
    finally { setSaving(false); }
  };

  if (hydrating || checkingManager) return null;
  if (!token || !user) return <Redirect href="/login" />;
  if (!isOwner && !managerAllowed) return <Redirect href="/role-home" />;

  return (
    <OwnerFrame title="Staff Module Access" subtitle="Seven employee roles · plant-scoped audited restrictions">
      <OwnerList>
        <Button label="Back to Workforce" variant="ghost" size="sm" fullWidth={false} onPress={() => router.back()} />
        <OwnerGlass style={{ padding: 14, gap: 10 }}>
          <AppText style={{ color: p.text, fontWeight: "700" }}>Select plant</AppText>
          <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 8 }}>
            {plants.map(item => (
              <Pressable key={item.id} testID={"permission-plant-" + item.id}
                onPress={() => { if (dirty) { toast("Save or discard current changes first", "info"); return; } setPlant(item.id); }}
                style={{ backgroundColor: plant === item.id ? p.accent : p.panel, padding: 12, borderRadius: 12, borderWidth: 1, borderColor: p.border }}>
                <AppText style={{ color: plant === item.id ? p.onAccent : p.text }}>{item.name}</AppText>
              </Pressable>
            ))}
          </View>
          <AppText style={{ color: p.text, fontWeight: "700" }}>Active Plant Staff</AppText>
          <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 8 }}>
            {staff.map(member => (
              <Pressable key={member.id} testID={"permission-staff-" + member.id}
                onPress={() => { if (dirty) { toast("Save or discard current changes first", "info"); return; } setStaffId(member.id); }}
                style={{ backgroundColor: staffId === member.id ? p.accent : p.panel, padding: 11, borderRadius: 12, borderWidth: 1, borderColor: p.border }}>
                <AppText style={{ color: staffId === member.id ? p.onAccent : p.text }}>{member.name} · {member.role.replace(/_/g, " ")}</AppText>
              </Pressable>
            ))}
          </View>
          {!staff.length && !loading ? <AppText style={{ color: p.muted }}>No active staff with an eligible plant role is linked to this plant.</AppText> : null}
        </OwnerGlass>
        {isOwner && plant ? <OwnerGlass style={{padding:14,gap:10}}>
          <AppText style={{color:p.text,fontWeight:"700"}}>Adaptive staff workspace approval</AppText>
          <AppText style={{color:p.muted}}>Review the exact saved allocation, including any requested actions. Approval permits only the listed collections and explicit actions after Central Admin activation. Existing module denials take precedence. Revocation removes adaptive access.</AppText>
          <Button label="Review saved allocation" loading={adaptiveBusy} onPress={()=>void reviewAdaptive()}/>
          {adaptiveError ? <AppText style={{color:"#CF342A"}}>{adaptiveError}</AppText>:null}
          {adaptive && adaptivePlant===plant ? <>
            <AppText style={{color:p.text}}>Draft version {adaptive.version} · {adaptive.requested_mode} · {adaptive.active_workspaces} active · {adaptive.approved_workspaces} approved</AppText>
            {adaptive.assignments.map((a,i)=><View key={i} style={{gap:4}}>
              <AppText style={{color:p.text,fontWeight:"700"}}>{a.label} · {adaptive.employees.find(e=>e.id===a.staff_user_id)?.name||a.planned_email||"Unlinked employee"}</AppText>
              <AppText style={{color:p.muted}}>{a.modules.map(m=>m.replace(/_/g," ")).join(" · ")}</AppText>
              {!!a.operational_roles?.length && <AppText style={{color:p.text}}>Operational roles: {a.operational_roles.map(role=>role.replaceAll("_"," ")).join(" · ")}. Default: {a.default_operational_role?.replaceAll("_"," ")}.</AppText>}
              <AppText style={{color:p.text}}>Requested actions: {a.actions?.length ? a.actions.map(action=>action==="incidents.acknowledge"?"Acknowledge incident (not resolve)":action==="production.start"?"Start production":action==="production.batch"?"Record batch and consume materials":action==="production.complete"?"Complete production":action==="inventory.adjust"?"Adjust inventory stock":action==="fleet.status"?"Update vehicle availability":action==="dispatch.advance"?"Dispatch order load":action).join(" · ") : "None (read-only)"}</AppText>
            </View>)}
            <TextInput value={adaptiveReason} onChangeText={setAdaptiveReason} maxLength={500} placeholder="Audit reason (10–500 characters)" placeholderTextColor={p.muted} style={{color:p.text,borderWidth:1,borderColor:p.border,padding:10,borderRadius:8}}/>
            <Button label="Approve exact saved allocation" disabled={adaptiveBusy||adaptiveReason.trim().length<10||adaptive.requested_mode!=="MULTI_ROLE"||!adaptive.assignments.length||adaptive.assignments.some(a=>!a.staff_user_id||!a.modules.length)} onPress={()=>void decideAdaptive(true)}/>
            <Button label="Revoke all adaptive access" variant="outline" disabled={adaptiveBusy||adaptiveReason.trim().length<10} onPress={()=>void decideAdaptive(false)}/>
          </>:null}
        </OwnerGlass>:null}
        {error ? <OwnerGlass style={{ padding: 14, gap: 8 }}><AppText style={{ color: "#CF342A" }}>{error}</AppText><Button label="Retry" onPress={() => void refresh()} /></OwnerGlass> : null}
        {loading ? <AppText style={{ color: p.muted }}>Loading staff permissions…</AppText> : null}
        {!loading && grants.length > 0 ? (
          <>
            <OwnerGlass style={{ padding: 14, gap: 7 }}>
              <AppText style={{ color: p.text, fontWeight: "700" }}>Permission matrix</AppText>
              <AppText style={{ color: p.muted, fontSize: 12 }}>
                Permissions are restricted to each staff role’s server-side ceiling; this screen never grants Plant Owner or Central Admin privileges. Changes affect subsequent authorized API requests.
              </AppText>
            </OwnerGlass>
            {grants.map(g => (
              <OwnerGlass key={g.key} style={{ padding: 14, gap: 12 }}>
                <View style={{ flexDirection: "row", alignItems: "center", gap: 8 }}>
                  <VectorSymbol name={MODULE_SYMBOLS[g.key] || "settings"} size={49} />
                  <AppText style={{ color: p.text, fontSize: 15, fontWeight: "700", flex: 1 }}>{g.label}</AppText>
                  {g.overridden ? <AppText style={{ color: p.accent, fontSize: 11 }}>Customized</AppText> : null}
                </View>
                <View style={{ flexDirection: "row", justifyContent: "space-between" }}>
                  {(["view","create", "edit", "approve","export"] as const).map(action => {
                    const disabled = !g.ceiling[action] || (action !== "view" && !g.view);
                    return (
                      <View key={action} style={{ alignItems: "center", gap: 5 }}>
                        <AppText style={{ color: disabled ? p.muted : p.text, fontSize: 12 }}>{action[0].toUpperCase() + action.slice(1)}</AppText>
                        <Switch testID={"permission-" + g.key + "-" + action} disabled={saving || disabled}
                          accessibilityLabel={g.label + " " + action}
                          value={g[action]} onValueChange={v => update(g.key, action, v)}
                          trackColor={{ true: p.accent, false: p.border }} />
                      </View>
                    );
                  })}
                </View>
              </OwnerGlass>
            ))}
            <Button testID="save-staff-permissions" label="Save permissions" loading={saving}
              disabled={!dirty} onPress={() => void save()} />
            <Button label="Discard changes" variant="outline" disabled={!dirty || saving}
              onPress={() => void refresh()} />
          </>
        ) : null}
      </OwnerList>
    </OwnerFrame>
  );
}
