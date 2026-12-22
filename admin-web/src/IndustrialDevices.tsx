import { useEffect, useRef, useState } from 'react';
import apiClient from './api';

type Device = { id:string; category:string; model:string; firmware:string; interface_name:string;
  source_mode:string; expires_at:string; revoked_at:string|null; eligible:boolean };

export function IndustrialDevices({plantId}:{plantId:string}) {
  const [devices,setDevices]=useState<Device[]>([]);
  const [enabled,setEnabled]=useState(false);
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState('');
  const [credential,setCredential]=useState<{device_id:string;credential:string}|null>(null);
  const [category,setCategory]=useState('batch');
  const [pilotOnly,setPilotOnly]=useState(true);
  const [mode,setMode]=useState('SIMULATED');
  const [model,setModel]=useState('');
  const [firmware,setFirmware]=useState('');
  const [iface,setIface]=useState('');
  const [reason,setReason]=useState('');
  const generation=useRef(0);
  const base='/api/integrations/v1/admin/plants/'+encodeURIComponent(plantId)+'/devices';
  useEffect(()=>()=>{generation.current++;},[]);
  async function run(action:'list'|'enroll'|'revoke',device?:string) {
    if(busy)return;
    const current=++generation.current;
    setBusy(true);setError('');setCredential(null);setDevices([]);
    try {
      if(action==='enroll'){
        const {data}=await apiClient.post<{device_id:string;credential:string}>(base,
          {category,source_mode:mode,model:model.trim(),firmware:firmware.trim(),interface_name:iface.trim(),reason:reason.trim()});
        if(current!==generation.current)return;
        setCredential(data);
      }else if(action==='revoke'){
        await apiClient.post(base+'/'+encodeURIComponent(device!)+ '/revoke',{reason:reason.trim()});
      }
      if(current!==generation.current)return;
      const {data}=await apiClient.get<{devices:Device[];pilot_runtime:boolean;pilot_only?:boolean}>(base);
      if(current===generation.current){setDevices(data.devices);setEnabled(data.pilot_runtime);setPilotOnly(data.pilot_only!==false);if(data.pilot_only!==false)setMode("PILOT");}
    }catch{
      if(current===generation.current)setError('Device operation unavailable. Verify commissioning approval, recent MFA and runtime.');
    }finally{
      if(current===generation.current)setBusy(false);
    }
  }
  return <section aria-label="Gateway device profiles" style={{marginTop:12,padding:12,border:'1px solid var(--tm-border)',borderRadius:8}}>
    <h4>Gateway device profiles</h4>
    <p>Only approved read-only devices can enroll. Equipment control and accounting posting are unavailable. Credentials expire after 30 days; revoke and enroll again to rotate.</p>
    <button type="button" disabled={busy} onClick={()=>void run('list')}>Load or refresh devices</button>
    {error&&<p role="alert">{error}</p>}
    <label>Enrollment or revocation reason <input value={reason} minLength={10} maxLength={500} onChange={e=>setReason(e.target.value)} disabled={busy}/></label>
    {enabled&&<form onSubmit={e=>{e.preventDefault();void run('enroll');}} style={{display:'grid',gap:6}}>
      <label>Category <select value={category} onChange={e=>setCategory(e.target.value)} disabled={busy}>
        <option value="batch">Batching</option><option value="weighbridge">Weighbridge</option><option value="accounting">Accounting preview</option>
      </select></label>
      <label>Source <select value={mode} onChange={e=>setMode(e.target.value)} disabled={busy}>
        {!pilotOnly&&<option value="SIMULATED">Synthetic simulator</option>}<option value="PILOT">Approved pilot device</option>
      </select></label>
      <label>Equipment model <input value={model} required maxLength={100} onChange={e=>setModel(e.target.value)} disabled={busy}/></label>
      <label>Firmware/version <input value={firmware} required maxLength={100} onChange={e=>setFirmware(e.target.value)} disabled={busy}/></label>
      <label>Approved read-only interface <input value={iface} required maxLength={100} onChange={e=>setIface(e.target.value)} disabled={busy}/></label>
      <button type="submit" disabled={busy||reason.trim().length<10}>Enroll device</button>
    </form>}
    {credential&&<div role="status">
      <p>One-time credential. Store securely on the approved gateway. It cannot be retrieved again.</p>
      <p>Device: {credential.device_id}</p>
      <code style={{overflowWrap:'anywhere'}}>{credential.credential}</code>
      <button type="button" onClick={()=>setCredential(null)}>Hide credential</button>
    </div>}
    {devices.map(d=><div key={d.id} style={{borderTop:'1px solid var(--tm-border)',padding:'8px 0'}}>
      <strong>{d.category} · {d.model} · {d.source_mode}</strong>
      <p>{d.id} · {d.firmware} · {d.interface_name} · {enabled&&d.eligible&&(!pilotOnly||d.source_mode==='PILOT')?'Eligible':'Inactive'} · expires {new Date(d.expires_at).toLocaleDateString()}</p>
      {!d.revoked_at&&<button type="button" disabled={busy||reason.trim().length<10} onClick={()=>void run('revoke',d.id)}>Revoke</button>}
    </div>)}
  </section>;
}
