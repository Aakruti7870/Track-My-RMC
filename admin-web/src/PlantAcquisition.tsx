import React, { useEffect, useState } from 'react';
import apiClient from './api';

type InviteRow = { place_id:string; plant_name:string; phone?:string; status:string; opted_out?:boolean; created_at:string; updated_at:string };
type InviteTotals = { total:number; confirmed:number; prepared:number };
type Place = { place_id:string; name:string; address:string };
const endpoint='/api/control-center/plant-acquisition/invites';
const panel:React.CSSProperties={padding:12,border:'1px solid var(--tm-border)',borderRadius:10,background:'var(--tm-raised)'};
const field:React.CSSProperties={display:'block',width:'100%',boxSizing:'border-box',marginTop:4,padding:10,border:'1px solid var(--tm-control-outline)',borderRadius:8,background:'var(--tm-panel)',color:'var(--tm-text)'};
const action:React.CSSProperties={minHeight:44,padding:'8px 12px',border:'1px solid var(--tm-control-outline)',borderRadius:8,background:'var(--tm-orange-action)',color:'var(--tm-on-action)',fontWeight:700,cursor:'pointer'};
const secondary:React.CSSProperties={...action,background:'var(--tm-panel)',color:'var(--tm-text)'};
function message(e:unknown) { return typeof e==='object'&&e!==null&&'message' in e?String(e.message):'Unable to load invitation records.'; }
function status(value:string) {
  return value==='confirmed'?'Manually confirmed':value==='prepared'?'Prepared — not confirmed':'Unknown';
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
        {([['Plants recorded',totals.total],['Invited (manually confirmed)',totals.confirmed],['Not confirmed',totals.prepared]] as const).map(([label,value])=><div key={label} style={{...panel,padding:8}}><strong style={{display:'block',fontSize:20}}>{value}</strong><small>{label}</small></div>)}
      </div>
      <details style={{marginTop:12}}><summary>Recent invitation history ({rows.length})</summary>
        {!rows.length?<p>No plant invitations recorded through this workspace yet.</p>:<div style={{overflowX:'auto'}}><table style={{width:'100%',textAlign:'left',fontSize:13}}><thead><tr><th>Plant</th><th>Status</th><th>Updated</th></tr></thead><tbody>
          {rows.map(row=><tr key={row.place_id}><td>{row.plant_name}</td><td>{status(row.status)}</td><td>{new Date(row.updated_at).toLocaleString('en-IN',{timeZone:'Asia/Kolkata'})}</td></tr>)}
        </tbody></table></div>}
        <p style={{fontSize:12,color:'var(--tm-muted)'}}>Manual WhatsApp sends are operator-confirmed, not provider-verified. Delivery and read receipts are unavailable. History shows the latest 100 records.</p>
      </details>
    </>}
  </section>;
}
function invitationText(name:string) {
  return 'Hello '+name+',\n\nWe invite your RMC plant to join TrackMyRMC, a digital platform for concrete enquiries, orders, dispatch and plant operations.\n\nExplore and register your plant: https://trackmyrmc.com/plant-onboarding\n\nRegards,\nTeam TrackMyRMC\nIf you do not wish to receive further invitations, please reply STOP.';
}
function normalizedRecipient(value:string) {
  const raw=value.trim();
  if(/^\d{10}$/.test(raw))return '+91'+raw;
  return /^\+[1-9]\d{7,14}$/.test(raw)?raw:null;
}
function whatsappLink(phone:string,name:string) {
  return 'https://wa.me/'+phone.slice(1)+'?text='+encodeURIComponent(invitationText(name));
}
export function PlantInviteAction({place,onQueued,children}:{place:Place;onQueued:()=>void;children?:React.ReactNode}) {
  const [open,setOpen]=useState(false);
  const [loading,setLoading]=useState(false);
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState('');
  const [existing,setExisting]=useState<InviteRow|null>(null);
  const [phone,setPhone]=useState('');
  const [consent,setConsent]=useState(false);
  useEffect(()=>{
    if(!open)return;
    let active=true;setLoading(true);setError('');
    apiClient.get(endpoint,{params:{place_id:place.place_id}})
      .then(({data})=>{if(active)setExisting(data.items?.[0]||null);})
      .catch(e=>{if(active)setError(message(e));})
      .finally(()=>{if(active)setLoading(false);});
    return ()=>{active=false;};
  },[open,place.place_id]);
  async function prepare(event:React.FormEvent) {
    event.preventDefault();
    const recipient=normalizedRecipient(phone);
    if(busy||loading||existing||!consent||!recipient)return;
    // Reserve the tab in the click gesture; only navigate after the server records consent.
    const tab=window.open('about:blank','_blank');
    if(tab)tab.opener=null;
    setBusy(true);setError('');
    try{
      await apiClient.post(endpoint,{place_id:place.place_id,plant_label:place.name,phone:recipient,consent_confirmed:true});
      setExisting({place_id:place.place_id,plant_name:place.name,phone:recipient,status:'prepared',created_at:new Date().toISOString(),updated_at:new Date().toISOString()});
      onQueued();
      if(tab&&!tab.closed)tab.location.replace(whatsappLink(recipient,place.name));
    }catch(e){tab?.close();setError(message(e));}finally{setBusy(false);}
  }
  async function confirm() {
    if(busy||existing?.status!=='prepared')return;
    if(!window.confirm('Confirm only if you actually sent the invitation in WhatsApp.'))return;
    setBusy(true);setError('');
    try{
      await apiClient.post(endpoint+'/'+encodeURIComponent(place.place_id)+'/confirm');
      setExisting(row=>row?{...row,status:'confirmed',updated_at:new Date().toISOString()}:row);
      onQueued();
    }catch(e){setError(message(e));}finally{setBusy(false);}
  }
  return <div style={{minWidth:0}}>
    <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(130px,1fr))',gap:8}}><button type="button" style={{...action,width:'100%'}} disabled={busy} onClick={()=>setOpen(v=>!v)} aria-expanded={open}>Invite Plant</button>{children}</div>
    {open&&<div style={{...panel,marginTop:8,display:'grid',gap:8}}>
      {loading&&<p role="status">Checking plant invitation…</p>}
      {!loading&&existing?.status==='confirmed'&&<p role="status">Invitation manually confirmed. No repeat invitation needed.</p>}
      {!loading&&existing?.status==='prepared'&&<>
        <p role="status">Invitation prepared. Send manually using your signed-in WhatsApp Business account.</p>
        {existing.opted_out?<p role="alert">Recipient opted out. Do not send.</p>:existing.phone&&<a href={whatsappLink(existing.phone,existing.plant_name)} target="_blank" rel="noopener noreferrer" style={{...action,textAlign:'center',textDecoration:'none'}}>Open WhatsApp</a>}
        <button type="button" style={secondary} disabled={busy} onClick={()=>void confirm()}>Mark invitation sent</button>
      </>}
      {!loading&&!existing&&<form onSubmit={prepare} style={{display:'grid',gap:8}}>
        <label>Recipient WhatsApp number<input type="tel" required value={phone} onChange={e=>setPhone(e.target.value)} placeholder="+91… or 10-digit mobile" maxLength={16} style={field}/></label>
        <label><input type="checkbox" checked={consent} onChange={e=>setConsent(e.target.checked)} required/> Recipient agreed to receive this invitation.</label>
        <details><summary>Preview invitation</summary><p style={{whiteSpace:'pre-wrap'}}>{invitationText(place.name)}</p></details>
        <button type="submit" style={action} disabled={busy||!consent||!normalizedRecipient(phone)}>{busy?'Preparing…':'Continue to WhatsApp'}</button>
        <p style={{fontSize:12,margin:0}}>No Meta Cloud API send or template approval step. Choose WhatsApp Business on your device, then press Send. Return here to confirm the invitation.</p>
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
