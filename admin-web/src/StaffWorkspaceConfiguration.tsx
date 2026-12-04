import { useState } from 'react';
import apiClient from './api';

type Staff = { user_id:string; name:string; email:string|null; role:string; active:boolean; employment_status:string };
type Module = {key:string;label:string};
type Assignment = {staff_user_id:string|null;label:string;planned_email:string;modules:string[]};
type Draft = {version:number;requested_mode:'STANDARD'|'MULTI_ROLE';assignments:Assignment[];effective_mode:'STANDARD';activation_available:false;modules:Module[]};
const roles = ['dispatcher','operator','supervisor','accountant','quality_engineer','fleet_manager','store_manager'];
const groups = [
  ['production_queue','quality_register','mix_designs','workforce','incidents','plant_reports'],
  ['dispatch_queue','fleet_availability','challan_gate_pass','diesel_ledger','driver_roster','material_inventory','suppliers'],
  ['billing_ledger','payroll','purchases','quotations','expenses','rate_cards','employee_master'],
];
const titles = ['Production & Quality','Dispatch & Resources','Accounts & Commercial'];
function message(error:unknown) {
  return typeof error==='object' && error!==null && 'message' in error ? String(error.message) : 'Unable to save or load configuration.';
}

function template(count:number, modules:Module[]):Assignment[] {
  const known = new Set(modules.map(m=>m.key));
  const ordered = [...groups.flat().filter(k=>known.has(k)), ...modules.map(m=>m.key).filter(k=>!groups.flat().includes(k))];
  return Array.from({length:count},(_,i)=>({
    staff_user_id:null, label:count===3?titles[i]:`Staff ${i+1}`, planned_email:'',
    modules:count===3?groups[i].filter(k=>known.has(k)).concat(i===2?ordered.filter(k=>!groups.flat().includes(k)):[]):ordered.filter((_,index)=>Math.floor(index*count/ordered.length)===i)
  }));
}

export function StaffWorkspaceConfiguration({plantId,staff}:{plantId:string;staff:Staff[]}) {
  const [draft,setDraft]=useState<Draft|null>(null);
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState('');
  const [notice,setNotice]=useState('');
  const [reason,setReason]=useState('');
  const [count,setCount]=useState(3);
  const path='/api/control-center/plants/'+encodeURIComponent(plantId)+'/staff-workspace-draft';
  const eligible=staff.filter(s=>roles.includes(s.role)&&(s.active&&s.employment_status==='ACTIVE'||s.employment_status==='PENDING'));
  async function load() {
    setBusy(true);setError('');setNotice('');
    try {
      const {data}=await apiClient.get<Draft>(path);
      setDraft(data);setCount(data.assignments.length||3);setReason('');
    } catch(e){setError(message(e));} finally{setBusy(false);}
  }
  function changeAssignment(index:number, patch:Partial<Assignment>) {
    setDraft(old=>old&&({...old,assignments:old.assignments.map((a,i)=>i===index?{...a,...patch}:a)}));
  }
  function allocate(key:string,value:string) {
    setDraft(old=>old&&({...old,assignments:old.assignments.map((a,i)=>({...a,modules:[...a.modules.filter(k=>k!==key),...(value===String(i)?[key]:[])]}))}));
  }
  async function save() {
    if(!draft)return;
    setBusy(true);setError('');setNotice('');
    try {
      const {data}=await apiClient.put<Draft>(path,{version:draft.version,requested_mode:draft.requested_mode,assignments:draft.assignments,reason:reason.trim()});
      setDraft(data);setReason('');setNotice('Configuration draft saved and audited. Existing logins are unchanged.');
    }catch(e){setError(message(e));}finally{setBusy(false);}
  }
  const allocated=new Set(draft?.assignments.flatMap(a=>a.modules)||[]);
  return <section aria-label="Staff configuration" className="staff-workspace-config">
    <div className="swc-heading"><div><h4>Staff Configuration</h4><p>Plan one or more compact staff workspaces per plant.</p></div><span className="swc-status">Standard live</span></div>
    {!draft&&<button type="button" disabled={busy} onClick={()=>void load()}>{busy?'Loading…':'Configure Staff & Modules'}</button>}
    {error&&<p role="alert" className="swc-error">{error}</p>}
    {notice&&<p role="status" className="swc-success">{notice}</p>}
    {draft&&<>
      <p className="swc-warning">Planning only. Activation is locked until combined API authorization and login routing are verified. Saving never changes employee access.</p>
      <label>Requested staff model<select disabled={busy} value={draft.requested_mode} onChange={e=>{
        const mode=e.target.value as Draft['requested_mode'];
        setDraft({...draft,requested_mode:mode,assignments:mode==='MULTI_ROLE'?template(count,draft.modules):[]});
      }}><option value="STANDARD">Standard dedicated roles</option><option value="MULTI_ROLE">Multi-role staff</option></select></label>
      {draft.requested_mode==='MULTI_ROLE'&&<>
        <div className="swc-row"><label>Number of staff workspaces<select disabled={busy} value={count} onChange={e=>setCount(Number(e.target.value))}>{Array.from({length:20},(_,i)=><option key={i+1} value={i+1}>{i+1}</option>)}</select></label>
          <button type="button" disabled={busy} onClick={()=>{if(draft.assignments.some(a=>a.staff_user_id||a.planned_email)&&!window.confirm('Replace the current draft assignments with a new template?'))return;setDraft({...draft,assignments:template(count,draft.modules)});}}>Generate allocation</button></div>
        <div className="swc-stats"><span>{allocated.size}/{draft.modules.length} allocated</span><span>{draft.modules.length-allocated.size} unassigned</span><span>{draft.assignments.length} workspaces</span></div>
        <div className="swc-grid">{draft.assignments.map((a,i)=><article key={i} className="swc-employee">
          <strong>Staff {i+1} · {a.modules.length} modules</strong>
          <label>Workspace name<input disabled={busy} value={a.label} maxLength={80} onChange={e=>changeAssignment(i,{label:e.target.value})}/></label>
          <label>Employee<select disabled={busy} value={a.staff_user_id||''} onChange={e=>changeAssignment(i,{staff_user_id:e.target.value||null,planned_email:''})}>
            <option value="">New / planned employee</option>
            {a.staff_user_id&&!eligible.some(s=>s.user_id===a.staff_user_id)&&<option value={a.staff_user_id}>Unavailable employee — reassign</option>}
            {eligible.map(s=><option key={s.user_id} value={s.user_id} disabled={draft.assignments.some((other,j)=>j!==i&&other.staff_user_id===s.user_id)}>{s.name} · {s.role.replace(/_/g,' ')}</option>)}
          </select></label>
          {!a.staff_user_id&&<label>Planned email (optional)<input type="email" disabled={busy} maxLength={254} value={a.planned_email} onChange={e=>changeAssignment(i,{planned_email:e.target.value})}/></label>}
          <p>{draft.modules.filter(m=>a.modules.includes(m.key)).map(m=>m.label).join(' · ')||'No assigned modules'}</p>
        </article>)}</div>
        <h5>Module allocation</h5>
        <div className="swc-grid">{draft.modules.map(m=><label key={m.key}>{m.label}<select disabled={busy} value={String(draft.assignments.findIndex(a=>a.modules.includes(m.key)))} onChange={e=>allocate(m.key,e.target.value)}>
          <option value="-1">Unassigned</option>{draft.assignments.map((a,i)=><option key={i} value={i}>{a.label||`Staff ${i+1}`}</option>)}</select></label>)}</div>
      </>}
      <label>Audit reason<input disabled={busy} value={reason} maxLength={500} placeholder="Plant owner requested staffing changes" onChange={e=>setReason(e.target.value)}/></label>
      <div className="swc-row"><button type="button" className="swc-primary" disabled={busy||reason.trim().length<10} onClick={()=>void save()}>Save configuration draft</button>
      <button type="button" disabled={busy} onClick={()=>{if(window.confirm('Reload saved configuration and discard unsaved edits?'))void load();}}>Reload</button></div>
      <p>Draft version {draft.version}. Planned emails do not create accounts or send invitations.</p>
    </>}
  </section>;
}
