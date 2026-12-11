import { useState } from 'react';
import apiClient from './api';

type Staff = { user_id:string; name:string; email:string|null; role:string; active:boolean; employment_status:string };
type Module = {key:string;label:string};
type Assignment = {staff_user_id:string|null;label:string;planned_email:string;modules:string[];actions?:string[];operational_roles?:string[];default_operational_role?:string|null};
type Allocation = {user_id:string;label:string;version:number;modules:string[];actions:string[];operational_roles:string[];default_role:string|null;canonical_role:string};
type Denial = {user_id:string;module:string;view:boolean;edit:boolean};
type Change = {id:number;action:string;at:string;actor:string|null;version:number;approved:boolean|null;enabled:boolean|null};
type Draft = {live_allocations?:Allocation[];explicit_denials?:Denial[];history?:Change[];version:number;requested_mode:'STANDARD'|'MULTI_ROLE';assignments:Assignment[];effective_mode:'STANDARD'|'MULTI_ROLE_READ_ONLY'|'MULTI_ROLE_ACTIONS';activation_available:boolean;owner_approved:boolean;activation_modules:string[];activation_actions?:string[];active_workspaces:number;modules:Module[]};
const actionOptions = [
  { id:'production.start', module:'production_queue', role:'operator', label:'Start production' },
  { id:'production.batch', module:'production_queue', role:'operator', label:'Record batch and consume materials' },
  { id:'production.complete', module:'production_queue', role:'operator', label:'Complete production' },
  { id:'incidents.acknowledge', module:'incidents', role:'supervisor', label:'Acknowledge incident' },
  { id:'inventory.adjust', module:'material_inventory', role:'store_manager', label:'Adjust inventory stock' },
  { id:'fleet.status', module:'fleet_availability', role:'fleet_manager', label:'Update vehicle availability' },
  { id:'dispatch.advance', module:'dispatch_queue', role:'dispatcher', label:'Dispatch order load' },
];
const canAssignAction = (id:string, assigned:string[]) => actionOptions.some(option=>
  option.id===id && (assigned.includes(option.role) || (assigned.length===0 && id==='incidents.acknowledge')));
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

export function StaffWorkspaceConfiguration({plantId,staff,onStaffChanged}:{plantId:string;staff:Staff[];onStaffChanged:(staff:Staff[])=>void}) {
  const [draft,setDraft]=useState<Draft|null>(null);
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState('');
  const [notice,setNotice]=useState('');
  const [reason,setReason]=useState('');
  const [count,setCount]=useState(3);
  const [dirty,setDirty]=useState(false);
  const [refreshFailed,setRefreshFailed]=useState(false);
  const [registration,setRegistration]=useState<{index:number;full_name:string;role:string}|null>(null);
  const path='/api/control-center/plants/'+encodeURIComponent(plantId)+'/staff-workspace-draft';
  const eligible=staff.filter(s=>roles.includes(s.role)&&(s.active&&s.employment_status==='ACTIVE'||s.employment_status==='PENDING'));
  async function load() {
    setBusy(true);setError('');setNotice('');
    try {
      const [{data},{data:record}]=await Promise.all([apiClient.get<Draft>(path),apiClient.get<{staff:Staff[]}>('/api/control-center/plants/'+encodeURIComponent(plantId)+'/master')]);
      onStaffChanged(record.staff);setDraft(data);setCount(data.assignments.length||3);setReason('');setDirty(false);setRegistration(null);setRefreshFailed(false);
      return true;
    } catch(e){setRefreshFailed(true);setError(message(e));return false;} finally{setBusy(false);}
  }
  function changeAssignment(index:number, patch:Partial<Assignment>) {
    setDirty(true);
    setDraft(old=>old&&({...old,assignments:old.assignments.map((a,i)=>i===index?{...a,...patch}:a)}));
  }
  function allocate(key:string,value:string) {
    setDirty(true);
    setDraft(old=>old&&({...old,assignments:old.assignments.map((a,i)=>({...a,modules:[...a.modules.filter(k=>k!==key),...(value===String(i)?[key]:[])],actions:value===String(i)?a.actions:a.actions?.filter(action=>
      !actionOptions.some(option=>option.module===key && option.id===action))}))}));
  }
  async function save() {
    if(!draft||busy||refreshFailed)return;
    setBusy(true);setError('');setNotice('');
    try {
      const {data}=await apiClient.put<Draft>(path,{version:draft.version,requested_mode:draft.requested_mode,assignments:draft.assignments,reason:reason.trim()});
      setDraft(data);setReason('');setDirty(false);setRegistration(null);setNotice('Configuration saved. Active access changes only through activation.');
    }catch(e){setError(message(e));}finally{setBusy(false);}
  }
  async function register() {
    if(!draft||!registration||dirty||busy||refreshFailed)return;
    setBusy(true);setError('');setNotice('');
    try {
      await apiClient.post(path+'/register',{version:draft.version,index:registration.index,full_name:registration.full_name.trim(),role:registration.role,reason:reason.trim()});
      if(await load()) setNotice('Work email registered and linked. Employee must verify email and complete existing MFA to become active.');
      else setError('Registration request succeeded, but current configuration could not be refreshed. Reload before continuing.');
    }catch(e){setError(message(e));}finally{setBusy(false);}
  }
  async function activate(enabled:boolean) {
    if(!draft||dirty||busy||refreshFailed||reason.trim().length<10||enabled&&(!draft.owner_approved||!draft.activation_available))return;
    if(!window.confirm(enabled?'Activate the exact owner-approved allocation and any explicitly approved actions? Affected staff must sign in again.':'Deactivate adaptive access? Affected staff must sign in again.'))return;
    setBusy(true);setError('');setNotice('');
    try {
      await apiClient.post(path+'/activation',{version:draft.version,enabled,reason:reason.trim(),owner_authorized:draft.owner_approved});
      if(await load()) setNotice(enabled?'Approved multi-role workspace activated. Standard duties remain unchanged.':'Adaptive access deactivated. Existing standard role permissions are unchanged.');
      else setError('Activation request succeeded, but current access could not be refreshed. Reload before continuing.');
    }catch(e){setError(message(e));}finally{setBusy(false);}
  }
  const allocated=new Set(draft?.assignments.flatMap(a=>a.modules)||[]);
  const supported=new Set(draft?.activation_modules||[]);
  const moduleName=(key:string)=>draft?.modules.find(module=>module.key===key)?.label??key;
  const conflicts=(draft?.assignments??[]).flatMap(assignment=>(draft?.explicit_denials??[])
    .filter(denial=>denial.user_id===assignment.staff_user_id && assignment.modules.includes(denial.module) &&
      (!denial.view || (!denial.edit && assignment.actions?.some(id=>actionOptions.some(action=>action.id===id && action.module===denial.module)))))
    .map(denial=>`${assignment.label} · ${moduleName(denial.module)} · ${denial.view?'Editing':'Viewing'} denied by Plant Owner`));
  const ready=!!draft&&draft.activation_available&&!refreshFailed&&!conflicts.length&&draft.requested_mode==='MULTI_ROLE'&&draft.assignments.length>0&&draft.assignments.every(a=>a.staff_user_id&&a.modules.length>0&&a.modules.every(k=>supported.has(k))&&staff.some(s=>s.user_id===a.staff_user_id&&s.active&&s.employment_status==='ACTIVE'));

  return <section aria-label="Staff configuration" className="staff-workspace-config">
    <div className="swc-heading"><div><h4>Staff Configuration</h4><p>Plan one or more compact staff workspaces per plant.</p></div><span className="swc-status">{refreshFailed?'Refresh required':!draft?'Not checked':draft.active_workspaces?`Adaptive configured (${draft.active_workspaces} staff)`:'Standard live'}</span></div>
    {!draft&&<button type="button" disabled={busy} onClick={()=>void load()}>{busy?'Loading…':'Configure Staff & Modules'}</button>}
    {error&&<p role="alert" className="swc-error">{error}</p>}
    {notice&&<p role="status" className="swc-success">{notice}</p>}
    {draft&&<>
      {refreshFailed&&<p role="alert" className="swc-warning">Displayed configuration may be stale. Reload before saving, registering or changing access.</p>}
      <div className="swc-stats" aria-label="Configuration progress"><span>1. Configure &amp; save</span><span>2. Owner approval: {draft.owner_approved&&!dirty?'Approved':'Pending'}</span><span>3. Live access: {draft.active_workspaces} staff</span></div>
      <p className="swc-warning">All 20 modules have collection contracts. Only explicitly approved actions are enabled. The Plant Owner must approve the exact saved allocation and action grants. Existing role-specific duties and login remain unchanged.</p>
      <label>Requested staff model<select disabled={busy} value={draft.requested_mode} onChange={e=>{
        const mode=e.target.value as Draft['requested_mode'];
        setDirty(true);setRegistration(null);
        setDraft({...draft,requested_mode:mode,assignments:mode==='MULTI_ROLE'?template(count,draft.modules.filter(m=>supported.has(m.key))):[]});
      }}><option value="STANDARD">Standard dedicated roles</option><option value="MULTI_ROLE">Multi-role staff</option></select></label>
      {draft.requested_mode==='MULTI_ROLE'&&<>
        <div className="swc-row"><label>Number of staff workspaces<select disabled={busy} value={count} onChange={e=>setCount(Number(e.target.value))}>{Array.from({length:20},(_,i)=><option key={i+1} value={i+1}>{i+1}</option>)}</select></label>
          <button type="button" disabled={busy} onClick={()=>{if(draft.assignments.some(a=>a.staff_user_id||a.planned_email)&&!window.confirm('Replace the current draft assignments with a new template?'))return;setDirty(true);setRegistration(null);setDraft({...draft,assignments:template(count,draft.modules)});}}>Generate full planning allocation</button>
          <button type="button" disabled={busy} onClick={()=>{if(draft.assignments.some(a=>a.staff_user_id||a.planned_email)&&!window.confirm('Replace the current draft assignments?'))return;setDirty(true);setRegistration(null);setDraft({...draft,assignments:template(count,draft.modules.filter(m=>supported.has(m.key)))});}}>Generate activatable allocation</button></div>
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
          {!a.staff_user_id&&a.planned_email&&<button type="button" disabled={busy||dirty||refreshFailed||draft.version<1} onClick={()=>setRegistration({index:i,full_name:'',role:''})}>Register saved work email</button>}
          {a.staff_user_id&&<p>{staff.find(s=>s.user_id===a.staff_user_id)?.employment_status||'Assignment unavailable'}</p>}
          <p>{draft.modules.filter(m=>a.modules.includes(m.key)).map(m=>m.label).join(' · ')||'No assigned modules'}</p>
          <fieldset disabled={busy}>
            <legend>Operational roles</legend>
            {roles.map(role=><label key={role} className="swc-check">
              <input type="checkbox" checked={a.operational_roles?.includes(role) ?? false} onChange={event=>{
                const current=a.operational_roles ?? [];
                const next=event.target.checked?[...current,role]:current.filter(item=>item!==role);
                const selected=a.default_operational_role ?? '';
                changeAssignment(i,{operational_roles:next,default_operational_role:next.includes(selected)?selected:next[0]??null,
                  actions:a.actions?.filter(action=>canAssignAction(action,next))});
              }}/> {role.replace(/_/g,' ')}
            </label>)}
            {!!a.operational_roles?.length && <label>Default operational role
              <select value={a.default_operational_role??''} onChange={event=>changeAssignment(i,{default_operational_role:event.target.value})}>
                {a.operational_roles.map(role=><option key={role} value={role}>{role.replace(/_/g,' ')}</option>)}
              </select>
            </label>}
          </fieldset>
          {actionOptions.filter(option=>a.modules.includes(option.module) && draft.activation_actions?.includes(option.id)).map(option=>
            <label key={option.id} className="swc-check">
              <input type="checkbox" disabled={busy || !canAssignAction(option.id,a.operational_roles??[])}
                checked={a.actions?.includes(option.id)??false}
                onChange={event=>changeAssignment(i,{actions:event.target.checked?[...(a.actions??[]),option.id]:a.actions?.filter(id=>id!==option.id)})}/>
              {option.label} ({option.role})
            </label>)}
        </article>)}</div>
        <h5>Module allocation</h5>
        <div className="swc-grid">{draft.modules.map(m=><label key={m.key}>{m.label}{supported.has(m.key)?' (approved collection)':' (planning only)'}<select disabled={busy} value={String(draft.assignments.findIndex(a=>a.modules.includes(m.key)))} onChange={e=>allocate(m.key,e.target.value)}>
          <option value="-1">Unassigned</option>{draft.assignments.map((a,i)=><option key={i} value={i}>{a.label||`Staff ${i+1}`}</option>)}</select></label>)}</div>
      </>}
      {registration&&<div className="swc-employee">
        <strong>Register {draft.assignments[registration.index]?.planned_email}</strong>
        <label>Employee full name<input value={registration.full_name} disabled={busy} maxLength={120} onChange={e=>setRegistration({...registration,full_name:e.target.value})}/></label>
        <label>Existing login role<select value={registration.role} disabled={busy} onChange={e=>setRegistration({...registration,role:e.target.value})}><option value="">Select role</option>{roles.map(role=><option key={role} value={role} disabled={staff.some(s=>s.role===role)}>{role.replace(/_/g,' ')}</option>)}</select></label>
        <div className="swc-row"><button type="button" disabled={busy||dirty||refreshFailed||!registration.full_name.trim()||!registration.role||reason.trim().length<10} onClick={()=>void register()}>Register employee</button><button type="button" disabled={busy} onClick={()=>setRegistration(null)}>Cancel</button></div>
      </div>}
      {!!conflicts.length && <div role="alert"><strong>Permission conflicts</strong><ul>
        {conflicts.map(conflict=><li key={conflict}>{conflict}</li>)}</ul></div>}
      <details><summary>Current adaptive access ({draft.live_allocations?.length??0})</summary>
        {!draft.live_allocations?.length ? <p>No active adaptive grants for this plant.</p> :
          draft.live_allocations.map(row=><article key={row.user_id}>
            <h5>{staff.find(employee=>employee.user_id===row.user_id)?.name??row.label} · version {row.version}</h5>
            <p>Employment role: {row.canonical_role.replace(/_/g,' ')}. Default workspace role: {(row.default_role??row.canonical_role).replace(/_/g,' ')}.</p>
            <p>Collections: {row.modules.map(moduleName).join(', ')}</p>
            <p>Approved actions: {row.actions.map(id=>actionOptions.find(option=>option.id===id)?.label??id).join(', ')||'Read only'}</p>
          </article>)}
      </details>
      {draft.history && <details><summary>Recent configuration history</summary>
        {draft.history.length===0 ? <p>No recorded changes.</p> : <ol>{draft.history.map(change=>{
          const label=change.action.endsWith('_activation')?(change.enabled?'Activated':'Deactivated'):
            change.action.endsWith('_decision')?(change.approved?'Owner approved':'Owner revoked'):
            change.action.endsWith('_register')?'Employee registered':'Draft saved';
          return <li key={change.id}>{label} · version {change.version} · {new Date(change.at).toLocaleString()}</li>;
        })}</ol>}
      </details>}
      <label>Audit reason<input disabled={busy} value={reason} maxLength={500} placeholder="Plant owner requested staffing changes" onChange={e=>setReason(e.target.value)}/></label>
      <div className="swc-row"><button type="button" className="swc-primary" disabled={busy||refreshFailed||reason.trim().length<10} onClick={()=>void save()}>Save configuration draft</button>
      <button type="button" disabled={busy} onClick={()=>{if(window.confirm('Reload saved configuration and discard unsaved edits?'))void load();}}>Reload</button></div>
      <div className="swc-employee">
        <h5>Activate or deactivate</h5>
        <p>Save first, link verified active employees and allocate supported modules only. Activation requires a recent admin MFA sign-in and approval of this version by the Plant Owner in Staff Module Access.</p>
        {draft.requested_mode==='MULTI_ROLE'&&<p role="status">{draft.owner_approved&&!dirty?'Plant Owner approved this saved version.':'Awaiting Plant Owner approval of the saved version. Reload after approval.'}</p>}
        <div className="swc-row">
          {draft.requested_mode==='MULTI_ROLE'&&<button type="button" className="swc-primary" disabled={busy||dirty||!ready||!draft.owner_approved||reason.trim().length<10||draft.version<1} onClick={()=>void activate(true)}>Activate approved multi-role</button>}
          {draft.active_workspaces>0&&<button type="button" disabled={busy||dirty||refreshFailed||reason.trim().length<10} onClick={()=>void activate(false)}>Deactivate multi-role</button>}
        </div>
      </div>
      <p>Draft version {draft.version}{dirty?' · unsaved changes':''}. Register planned emails explicitly; activation never bypasses existing role-specific checks; only listed dedicated actions can be delegated.</p>
    </>}
  </section>;
}
