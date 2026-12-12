import { useState } from "react";
import { View } from "react-native";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Input } from "@/src/components/ui/Input";
import { useAuth } from "@/src/auth/AuthContext";
import { apiPost } from "@/src/api/client";
import { useGet } from "@/src/hooks/useApi";
import { nonnegativeNumber } from "./rmcCosting";
import { roiEstimate } from "./industrialRoi";

type Material = { code: string; unit: string; quantity: string };
type Target = { code: string; design_unit: string; design_quantity: number };
type Observation = { device_id: string; event_id: string; batch_id: string; batch_reference: string | null;
  quantity: number; observed_at: string; measured: Material[]; design_materials: Target[];
  outcome: string | null; evidence_reference: string | null };
type Comparison = { mix_design_id: string; mix_design_version: number; concrete_grade: string;
  code: string; material_id: string; unit: string; baseline_batches: number; baseline_reviewed: number;
  followup_batches: number; followup_reviewed: number; baseline_volume_m3: number; followup_volume_m3: number;
  baseline_excess_per_m3: number | null; followup_excess_per_m3: number | null; reduction_per_m3: number | null };
type Report = { baseline_start: string; followup_start: string; end_exclusive: string; eligible_batch_count: number;
  recent: Observation[]; comparisons: Comparison[]; method: string };

const money = new Intl.NumberFormat("en-IN", {style: "currency", currency: "INR"});
const format = (n: number | null) => n === null || !Number.isFinite(n) ? "Unavailable" : n.toFixed(3);

function ComparisonRow({ item }: { item: Comparison }) {
  const [rate,setRate] = useState("");
  const [cost,setCost] = useState("");
  const estimate = roiEstimate(item.reduction_per_m3,item.followup_volume_m3,
    nonnegativeNumber(rate),nonnegativeNumber(cost));
  return <View style={{gap:6}}>
    <AppText variant="label">{item.concrete_grade} · Mix V{item.mix_design_version} · {item.code}</AppText>
    <AppText variant="caption">Reviewed / expected: {item.baseline_reviewed}/{item.baseline_batches} baseline · {item.followup_reviewed}/{item.followup_batches} follow-up</AppText>
    <AppText>Excess baseline: {format(item.baseline_excess_per_m3)} · Follow-up: {format(item.followup_excess_per_m3)} {item.unit}/m³</AppText>
    <AppText>Observed reduction in excess: {format(item.reduction_per_m3)} {item.unit}/m³</AppText>
    {item.reduction_per_m3 !== null ? <>
      <Input label={`Common reference cost (₹/${item.unit})`} keyboardType="decimal-pad" value={rate} onChangeText={setRate} />
      <Input label="Allocated intervention cost for this material and period (₹)" keyboardType="decimal-pad" value={cost} onChangeText={setCost} />
      {estimate ? <AppText>Estimated gross impact {money.format(estimate.gross)} · Net {money.format(estimate.net)} · ROI {estimate.roi.toFixed(1)}%</AppText> : null}
      <AppText variant="caption">Planning estimate at entered price, not realized savings. Do not sum rows with overlapping costs; negative reductions are retained.</AppText>
    </> : <AppText variant="caption">Five or more fully reviewed batches in each period required.</AppText>}
  </View>;
}

export function IndustrialVariance({plantId}:{plantId:string}) {
  const [open,setOpen]=useState(false);
  const [selected,setSelected]=useState<string|null>(null);
  const [reference,setReference]=useState("");
  const [reason,setReason]=useState("");
  const [busy,setBusy]=useState(false);
  const [failure,setFailure]=useState("");
  const {token}=useAuth();
  const base="/integrations/v1/plants/"+encodeURIComponent(plantId)+"/material-variance";
  const {data,loading,error,reload}=useGet<Report>(open?base:null);
  async function submit(item:Observation,outcome:string) {
    if(!token||busy||reference.trim().length<5||reason.trim().length<10)return;
    setBusy(true);setFailure("");
    try {
      await apiPost(base+"/"+encodeURIComponent(item.device_id)+"/"+encodeURIComponent(item.event_id)+"/review",
        token,{outcome,evidence_reference:reference.trim(),reason:reason.trim()});
      setSelected(null);setReference("");setReason("");await reload();
    }catch{setFailure("Review unavailable. Refresh and verify the source record.");}
    finally{setBusy(false);}
  }
  return <View style={{gap:8}}>
    <Button label={open?"Hide material variance & ROI":"Material variance & customer ROI"} variant="outline" expanded={open}
      disabled={busy} onPress={()=>setOpen(v=>!v)} />
    {open ? <>
      <AppText variant="caption">Pilot measurements, never simulated data. Owner review is an attestation, not independent certification. Variance from design does not establish material waste.</AppText>
      <Button label="Refresh measurements" variant="ghost" disabled={loading||busy} onPress={()=>void reload()} />
      {loading?<AppText>Loading measurements…</AppText>:null}
      {error||failure?<AppText accessibilityRole="alert">{error||failure}</AppText>:null}
      {!loading&&!error&&data ? <>
        <AppText variant="label">Pilot review queue & recent reviews</AppText>
        <AppText variant="caption">Oldest pending reviews appear first. Completing a review reveals the next pending observation, with recent completed reviews filling any remaining space.</AppText>
        {!data.recent.length?<AppText variant="caption">No matched pilot measurements available.</AppText>:null}
        {data.recent.map(item=><View key={item.event_id} style={{gap:5}}>
          <AppText variant="label">{item.batch_reference||item.batch_id} · {item.quantity} m³</AppText>
          <AppText variant="caption">{item.outcome||"Owner review required"}</AppText>
          {item.design_materials.map((d,i)=>{
            const actual=item.measured.find(m=>m.code===d.code&&m.unit===d.design_unit);
            const observed=actual?nonnegativeNumber(actual.quantity):null;
            return <AppText key={d.code+":"+i}>{d.code}: target {d.design_quantity} · observed {observed??"Missing"} · delta {observed===null?"Unknown":format(observed-d.design_quantity)} {d.design_unit}</AppText>;
          })}
          {item.measured.filter(m=>!item.design_materials.some(d=>d.code===m.code&&d.design_unit===m.unit)).map(m=><AppText key={m.code}>Unmatched observation: {m.code} · {m.quantity} {m.unit} (excluded from matched comparison)</AppText>)}
          {!item.outcome?<Button label={selected===item.event_id?"Close review":"Review source batch report"} variant="outline" disabled={busy}
            onPress={()=>{setSelected(selected===item.event_id?null:item.event_id);setReference("");setReason("");}} />:null}
          {selected===item.event_id&&!item.outcome ? <>
            <Input label="Source batch report reference (no personal data)" value={reference} maxLength={150} onChangeText={setReference} editable={!busy} />
            <Input label="Review reason" value={reason} maxLength={500} onChangeText={setReason} editable={!busy} />
            <AppText variant="caption">Review is immutable. Confirm actual quantities against the original device report before accepting.</AppText>
            <Button label="Accept for analysis" disabled={busy||reference.trim().length<5||reason.trim().length<10}
              onPress={()=>void submit(item,"ACCEPTED_FOR_ANALYSIS")} />
            <Button label="Reject observation" variant="outline" disabled={busy||reference.trim().length<5||reason.trim().length<10}
              onPress={()=>void submit(item,"REJECTED")} />
          </>:null}
        </View>)}
        <AppText variant="label">Comparable material performance</AppText>
        <AppText variant="caption">Baseline {data.baseline_start} to {data.followup_start} (exclusive); follow-up to {data.end_exclusive} (exclusive). {data.eligible_batch_count} eligible ledger batches.</AppText>
        <AppText variant="caption">{data.method}</AppText>
        {!data.comparisons.length?<AppText variant="caption">No comparable periods yet.</AppText>:null}
        {data.comparisons.map(item=><ComparisonRow key={item.mix_design_id+":"+item.mix_design_version+":"+item.material_id+":"+item.code+":"+item.unit} item={item}/>)}
      </>:null}
    </>:null}
  </View>;
}
