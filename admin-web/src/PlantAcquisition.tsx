import React, { useEffect, useState } from 'react';
import apiClient from './api';

type InviteRow = { place_id:string; plant_name:string; campaign_id:string; template:string; status:string; created_at:string; updated_at:string };
type InviteTotals = { total:number; accepted:number; delivered:number; read:number; pending:number; uncertain:number; failed:number; cancelled:number };
type Template = { name:string; language?:string; category?:string; image_required?:boolean };
type Place = { place_id:string; name:string; address:string };
const endpoint='/api/control-center/plant-acquisition/invites';
const panel:React.CSSProperties={padding:12,border:'1px solid var(--tm-border)',borderRadius:10,background:'var(--tm-raised)'};
const field:React.CSSProperties={display:'block',width:'100%',boxSizing:'border-box',marginTop:4,padding:10,border:'1px solid var(--tm-control-outline)',borderRadius:8,background:'var(--tm-panel)',color:'var(--tm-text)'};
const action:React.CSSProperties={minHeight:44,padding:'8px 12px',border:'1px solid var(--tm-control-outline)',borderRadius:8,background:'var(--tm-orange-action)',color:'var(--tm-on-action)',fontWeight:700,cursor:'pointer'};
const secondary:React.CSSProperties={...action,background:'var(--tm-panel)',color:'var(--tm-text)'};
function message(e:unknown) { return typeof e==='object'&&e!==null&&'message' in e?String(e.message):'Unable to load invitation records.'; }
function status(value:string) {
  return ({pending:'Queued',uncertain:'Provider outcome unknown',accepted:'Provider accepted',sent:'Sent',delivered:'Delivered',read:'Read',failed:'Failed',cancelled:'Cancelled'} as Record<string,string>)[value]||'Unknown';
}
export function PlantInvitationReport({revision}:{revision:number}) {
  const [totals,setTotals]=useState<InviteTotals|null>(null);
  const [rows,setRows]=useState<InviteRow[]>([]);
  const [error,setError]=useState('');
  const [reload,setReload]=useState(0);
  const [loading,setLoading]=useState(true);
  useEffect(()=>{
    let active=true;
    setLoading(true);setError('');
    apiClient.get(endpoint).then(({data})=>{if(active){setTotals(data.totals);setRows(data.items||[]);}})
      .catch(e=>{if(active){setError(message(e));setTotals(null);setRows([]);}})
      .finally(()=>{if(active)setLoading(false);});
    return ()=>{active=false;};
  },[revision,reload]);
  return <section aria-label="Plant invitation report" style={{...panel,margin:'12px 0'}}>
    <div style={{display:'flex',justifyContent:'space-between',alignItems:'center',gap:8}}>
      <h3 style={{margin:0,fontSize:16}}>Plant invitation report</h3>
      <button type="button" style={secondary} disabled={loading} onClick={()=>setReload(v=>v+1)}>Refresh</button>
    </div>
    {loading&&<p role="status">Loading invitation records…</p>}
    {error&&<p role="alert">{error}</p>}
    {totals&&!error&&<>
      <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(110px,1fr))',gap:8,marginTop:10}}>
        {([['Unique plants queued',totals.total],['Invited (provider accepted)',totals.accepted],['Delivered',totals.delivered],['Read',totals.read],['Queued',totals.pending],['Failed / cancelled',totals.failed+totals.cancelled],['Outcome unknown',totals.uncertain]] as const).map(([label,value])=><div key={label} style={{...panel,padding:8}}><strong style={{display:'block',fontSize:20}}>{value}</strong><small>{label}</small></div>)}
      </div>
      <details style={{marginTop:12}}><summary>Recent invitation history ({rows.length})</summary>
        {!rows.length?<p>No plant invitations recorded through this workspace yet.</p>:<div style={{overflowX:'auto'}}><table style={{width:'100%',textAlign:'left',fontSize:13}}><thead><tr><th>Plant</th><th>Template</th><th>Status</th><th>Updated</th></tr></thead><tbody>
          {rows.map(row=><tr key={row.place_id}><td>{row.plant_name}</td><td>{row.template}</td><td>{status(row.status)}</td><td>{new Date(row.updated_at).toLocaleString('en-IN',{timeZone:'Asia/Kolkata'})}</td></tr>)}
        </tbody></table></div>}
        <p style={{fontSize:12,color:'var(--tm-muted)'}}>Totals include all recorded places; history shows the latest 100. Historical broadcasts are not inferred as plant invites. Meta acceptance is not delivery.</p>
      </details>
    </>}
  </section>;
}

export function PlantInviteAction({place,onQueued,onMarketing,children}:{place:Place;onQueued:()=>void;onMarketing:()=>void;children?:React.ReactNode}) {
  const [open,setOpen]=useState(false);
  const [loading,setLoading]=useState(false);
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState('');
  const [existing,setExisting]=useState<InviteRow|null>(null);
  const [templates,setTemplates]=useState<Template[]>([]);
  const [enabled,setEnabled]=useState(false);
  const [phone,setPhone]=useState('');
  const [template,setTemplate]=useState('');
  const [image,setImage]=useState('');
  const [reason,setReason]=useState('');
  useEffect(()=>{
    if(!open)return;
    let active=true;setLoading(true);setError('');setTemplates([]);setEnabled(false);
    (async()=>{
      const {data:report}=await apiClient.get(endpoint,{params:{place_id:place.place_id}});
      if(!active)return;
      const row=report.items?.[0]||null;setExisting(row);
      if(row)return;
      const {data:overview}=await apiClient.get('/api/control-center/marketing/overview');
      if(!active)return;
      setEnabled(overview.send_enabled===true);
      if(!overview.sender_role||!overview.sender_locale)throw new Error('Marketing sender is not configured.');
      const {data}=await apiClient.get('/api/control-center/whatsapp/templates',{params:{sender:overview.sender_role}});
      if(active)setTemplates((Array.isArray(data.templates)?data.templates:[]).filter((t:Template)=>t.category==='MARKETING'&&t.language===overview.sender_locale));
    })().catch(e=>{if(active)setError(message(e));}).finally(()=>{if(active)setLoading(false);});
    return ()=>{active=false;};
  },[open,place.place_id]);
  const selected=templates.find(t=>t.name===template);
  async function send(event:React.FormEvent) {
    event.preventDefault();
    if(busy||loading||!enabled||existing||!selected)return;
    if(!window.confirm('Queue one approved WhatsApp invitation for '+place.name+' to '+phone+'?'))return;
    setBusy(true);setError('');
    try{
      await apiClient.post(endpoint,{place_id:place.place_id,plant_label:place.name,phone,template,image_media_id:selected.image_required?image:undefined,reason});
      const {data}=await apiClient.get(endpoint,{params:{place_id:place.place_id}});
      setExisting(data.items?.[0]||null);onQueued();
    }catch(e){setError(message(e));}finally{setBusy(false);}
  }
  return <div style={{minWidth:0}}>
    <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(130px,1fr))',gap:8}}><button type="button" style={{...action,width:'100%'}} disabled={busy} onClick={()=>setOpen(v=>!v)} aria-expanded={open}>Invite Plant</button>{children}</div>
    {open&&<div style={{...panel,marginTop:8,display:'grid',gap:8}}>
      {loading&&<p role="status">Checking plant invitation…</p>}
      {existing?<p role="status">Invitation: <strong>{status(existing.status)}</strong>. Open the invitation report for history.</p>:!loading&&<form onSubmit={send} style={{display:'grid',gap:8}}>
        {!enabled&&<p role="alert">Live marketing sending is disabled or unavailable.</p>}
        <label>Consented recipient WhatsApp number<input type="tel" required value={phone} onChange={e=>setPhone(e.target.value)} placeholder="+91…" maxLength={16} style={field}/></label>
        <label>Approved marketing template<select required style={field} value={template} onChange={e=>{setTemplate(e.target.value);setImage('');}}><option value="">Choose template</option>{templates.map(t=><option key={t.name} value={t.name}>{t.name}</option>)}</select></label>
        {selected?.image_required&&<label>Meta image media ID<input required pattern="[0-9]{1,32}" maxLength={32} value={image} onChange={e=>setImage(e.target.value)} style={field}/></label>}
        <label>Audit reason<input required minLength={10} maxLength={500} value={reason} onChange={e=>setReason(e.target.value)} style={field}/></label>
        <p style={{fontSize:12,margin:0}}>Consent must already be recorded for the configured Meta sender. Google Maps listings do not establish consent. STOP is enforced. No separate Meta login.</p>
        <button type="button" style={secondary} onClick={onMarketing}>Open Marketing CRM to record consent</button>
        <button type="submit" style={action} disabled={busy||!enabled||!selected}>{busy?'Queuing…':'Queue invitation'}</button>
      </form>}
      {error&&<p role="alert">{error}</p>}
    </div>}
  </div>;
}

export function QuickDriverRegistration({plantId}:{plantId:string}) {
  const [form,setForm]=useState({name:'',phone:'',reason:''});
  const [busy,setBusy]=useState(false);
  const [notice,setNotice]=useState('');
  const [error,setError]=useState('');
  async function register(event:React.FormEvent) {
    event.preventDefault();
    if(busy)return;
    setBusy(true);setError('');setNotice('');
    try{
      const {data}=await apiClient.post('/api/control-center/plants/'+encodeURIComponent(plantId)+'/driver-invitations',form);
      if(data.status!=='PENDING'||!data.driver_id)throw new Error('Driver registration was not confirmed.');
      setNotice('Driver registered. WhatsApp OTP verification is required before activation and vehicle assignment.');
      setForm({name:'',phone:'',reason:''});
    }catch(e){setError(message(e));}finally{setBusy(false);}
  }
  return <details style={{...panel,marginTop:12}}>
    <summary style={{fontWeight:700,cursor:'pointer'}}>Register Driver</summary>
    <form onSubmit={register} style={{display:'grid',gap:8,marginTop:10}}>
      <label>Driver name<input required maxLength={120} style={field} value={form.name} onChange={e=>setForm(old=>({...old,name:e.target.value}))}/></label>
      <label>Driver WhatsApp number<input required type="tel" maxLength={20} placeholder="+91…" style={field} value={form.phone} onChange={e=>setForm(old=>({...old,phone:e.target.value}))}/></label>
      <label>Registration reason<input required minLength={10} maxLength={500} style={field} value={form.reason} onChange={e=>setForm(old=>({...old,reason:e.target.value}))}/></label>
      <p style={{fontSize:12,margin:0}}>New and eligible released Driver identities only. A number already used by a Customer, Owner, Staff or Admin is not silently reassigned.</p>
      <button type="submit" style={action} disabled={busy}>{busy?'Registering…':'Register Driver'}</button>
      {notice&&<p role="status">{notice}</p>}{error&&<p role="alert">{error}</p>}
    </form>
  </details>;
}
