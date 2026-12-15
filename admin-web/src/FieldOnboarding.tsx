import { useEffect, useState } from 'react';
import type { FormEvent } from 'react';
import { MessageCircle, Eye, Factory } from 'lucide-react';
import apiClient from './api';
import { CommercialPayments } from './CommercialPayments';

const invitationApi='/api/control-center/field-invitations';
type InviteTarget={plant_id?:string;place_id?:string;name:string;phone?:string|null};
function normalizePhone(value:string){let n=value.replace(/[^0-9]/g,'');if(n.length===10)n='91'+n;return /^[1-9][0-9]{9,14}$/.test(n)?n:null;}
function messageFor(name:string){return 'Hello, I am contacting you from TrackMyRMC regarding onboarding '+name+' to our ready-mix concrete network. May we share the registration details? https://trackmyrmc.com';}
export function InvitePlant({plant}:{plant:InviteTarget}) {
  const [open,setOpen]=useState(false),[phone,setPhone]=useState(plant.phone||''),[consent,setConsent]=useState(false),[busy,setBusy]=useState(false),[error,setError]=useState(''),[link,setLink]=useState('');
  async function invite(e:FormEvent){
    e.preventDefault();const normalized=normalizePhone(phone);if(!normalized||!consent||busy)return;
    setBusy(true);setError('');setLink('');
    // Reserve the tab during the user gesture; never navigate it before server acceptance.
    const popup=window.open('about:blank','_blank');
    if(popup)popup.opener=null;
    try{
      await apiClient.post(invitationApi,{plant_id:plant.plant_id,place_id:plant.place_id,phone:'+'+normalized,confirmed_consent:true});
      const href='https://wa.me/'+normalized+'?text='+encodeURIComponent(messageFor(plant.name));
      if(popup&&!popup.closed)popup.location.href=href;
      else setLink(href);
      setConsent(false);setOpen(false);
    }catch{popup?.close();setError('Invitation not recorded. Check access, opt-out status or the eight-attempt limit before retrying.');}
    finally{setBusy(false);}
  }
  return <div><button type="button" aria-expanded={open} onClick={()=>{setOpen(v=>!v);setError('');}}><MessageCircle size={16}/> Invite Plant</button>
    {open&&<form className="tm-field-action-panel" onSubmit={invite}>
      <label>Confirmed owner WhatsApp number<input type="tel" required value={phone} maxLength={24} onChange={e=>setPhone(e.target.value)}/></label>
      <label><input type="checkbox" checked={consent} onChange={e=>setConsent(e.target.checked)}/> Owner has agreed to this contact and has not opted out.</label>
      <small>Records an invitation attempt and opens normal WhatsApp. You must send the message yourself; delivery cannot be confirmed here.</small>
      <button type="submit" disabled={busy||!normalizePhone(phone)||!consent}>Record &amp; open WhatsApp</button>
    </form>}
    {error&&<p role="alert">{error}</p>}{link&&<a href={link} target="_blank" rel="noopener noreferrer">Open WhatsApp (attempt recorded)</a>}
  </div>;
}
export function FieldVisibility({plantId,placeId,visible,googleBlocked}:{plantId?:string;placeId?:string;visible?:boolean;googleBlocked?:boolean}) {
  const [open,setOpen]=useState(false),[current,setCurrent]=useState(visible),[blocked,setBlocked]=useState(googleBlocked),[reason,setReason]=useState(''),[busy,setBusy]=useState(false),[error,setError]=useState('');
  useEffect(()=>{setCurrent(visible);setBlocked(googleBlocked);},[visible,googleBlocked]);
  const effective=plantId?(current===undefined||(placeId&&blocked===undefined)?undefined:current&&!blocked):blocked===undefined?undefined:!blocked;
  async function show(){
    setOpen(v=>!v);setError('');
    if(!open&&!plantId&&placeId){setBusy(true);try{const {data}=await apiClient.get('/api/control-center/field-google-visibility/'+encodeURIComponent(placeId));if(typeof data.blocked!=='boolean')throw new Error('Visibility response unavailable');setBlocked(data.blocked);}catch{setError('Current visibility unavailable.');}finally{setBusy(false);}}
  }
  async function save(next:boolean){
    if(busy||reason.trim().length<10||reason.trim().length>500)return;
    setBusy(true);setError('');
    try{
      if(plantId){await apiClient.post('/api/control-center/plants/'+encodeURIComponent(plantId)+'/governance',{kind:'visibility',value:next?'VISIBLE':'HOLD',valid_until:null,reason:reason.trim()});setCurrent(next);}
      else if(placeId){await apiClient.post('/api/control-center/plants/google-visibility',{place_id:placeId,value:next?'VISIBLE':'HOLD',reason:reason.trim()});setBlocked(!next);}
      setReason('');setOpen(false);
    }catch{setError('Visibility change was not confirmed. Refresh before retrying.');}finally{setBusy(false);}
  }
  return <div><button type="button" aria-expanded={open} onClick={()=>void show()}><Eye size={16}/> Plant Visibility{effective===undefined?'':effective?' · ON':' · OFF'}</button>
    {open&&<div className="tm-field-action-panel"><small>Controls discovery only, not existing orders or staff login. Approval and other restrictions still apply.</small>
      {plantId&&blocked&&<small>A separate exact Google Place ID hold is active. Restore it in Plant Visibility before this listing can appear.</small>}
      <label>Audit reason<textarea value={reason} minLength={10} maxLength={500} onChange={e=>setReason(e.target.value)}/></label>
      <button type="button" disabled={busy||reason.trim().length<10||(!plantId&&!placeId)} onClick={()=>void save(true)}>Allow visibility</button>
      <button type="button" disabled={busy||reason.trim().length<10||(!plantId&&!placeId)} onClick={()=>void save(false)}>Hold visibility</button>
    </div>}{error&&<p role="alert">{error}</p>}
  </div>;
}
type ReportRow={key:string;plant_name:string|null;attempts:string[]};
export function FieldInvitationReport(){
  const [rows,setRows]=useState<ReportRow[]>([]),[busy,setBusy]=useState(false),[error,setError]=useState(''),[offset,setOffset]=useState(0),[more,setMore]=useState(false);
  async function load(page=0){setBusy(true);setError('');try{const {data}=await apiClient.get(invitationApi,{params:{offset:page}});setRows(data.items||[]);setMore(Boolean(data.has_more));setOffset(page);}catch{setRows([]);setError('Invitation report unavailable.');}finally{setBusy(false);}}
  useEffect(()=>{void load();},[]);
  return <section className="tm-field-invitation-report" aria-label="Invitation report"><h3>Invitation Report</h3><p>Invitation columns record WhatsApp handoff attempts, not confirmed messages or delivery. Unregistered Google plants are identified by exact Place ID until linked to a TrackMyRMC record.</p>
    <button type="button" disabled={busy} onClick={()=>void load(offset)}>Refresh report</button>{error&&<p role="alert">{error}</p>}
    <div className="tm-field-table-scroll"><table><thead><tr><th>Plant</th>{Array.from({length:8},(_,i)=><th key={i}>Invitation {i+1}</th>)}</tr></thead><tbody>{rows.map(row=><tr key={row.key}><th scope="row">{row.plant_name||row.key}</th>{Array.from({length:8},(_,i)=><td key={i}>{row.attempts[i]?new Date(row.attempts[i]).toLocaleString('en-IN',{timeZone:'Asia/Kolkata'}):'—'}</td>)}</tr>)}</tbody></table></div>
    {!busy&&!error&&!rows.length&&<p>No invitation attempts recorded.</p>}
    <div><button type="button" disabled={busy||offset===0} onClick={()=>void load(Math.max(0,offset-50))}>Previous report page</button> <button type="button" disabled={busy||!more} onClick={()=>void load(offset+50)}>Next report page</button></div>
  </section>;
}
type Subscription={plan_code:string;name:string;status:string;ends_at:string;starts_at:string};
type Promotion={status:string;radius_km:number;ends_at:string|null};
type PaymentPlant={id:string;name:string;city:string;owner_name:string|null;owner_email:string|null;owner_phone?:string|null;contact_phone?:string|null;active:boolean;server_now?:string;subscription?:Subscription|null;promotion?:Promotion|null};
function ExpiryCountdown({endsAt,serverNow}:{endsAt:string;serverNow:string}){
  const [anchor,setAnchor]=useState(()=>performance.now());
  const [now,setNow]=useState(()=>performance.now());
  useEffect(()=>{const t=performance.now();setAnchor(t);setNow(t);const timer=window.setInterval(()=>setNow(performance.now()),1000);return ()=>window.clearInterval(timer);},[endsAt,serverNow]);
  const end=Date.parse(endsAt),server=Date.parse(serverNow);
  if(!Number.isFinite(end)||!Number.isFinite(server))return <span>Expiry unavailable</span>;
  const remaining=Math.max(0,Math.floor((end-server-Math.max(0,now-anchor))/1000));
  const days=Math.floor(remaining/86400),hours=Math.floor(remaining%86400/3600),minutes=Math.floor(remaining%3600/60);
  return <span>{remaining===0?'Period ended — refresh status':days+'d '+hours+'h '+minutes+'m remaining'}</span>;
}
export function FieldPayments({canReconcile}:{canReconcile:boolean}){
  const [rows,setRows]=useState<PaymentPlant[]>([]),[selected,setSelected]=useState<PaymentPlant|null>(null),[q,setQ]=useState(''),[busy,setBusy]=useState(false),[error,setError]=useState(''),[offset,setOffset]=useState(0),[total,setTotal]=useState(0);
  async function load(page=0){setBusy(true);setError('');setSelected(null);try{const {data}=await apiClient.get('/api/control-center/plants/master',{params:{q,owner:'assigned',status:'approved',include_commercial:true,limit:20,offset:page}});setRows(data.items||[]);setTotal(data.total||0);setOffset(page);}catch{setRows([]);setError('Plant payment directory unavailable.');}finally{setBusy(false);}}
  useEffect(()=>{void load();},[]);
  return <section className="tm-field-payment-page" aria-label="Plans and payments"><h3>Plans &amp; Payments</h3>
    <p>Approved plants with assigned owners. Subscription and promotion records are read from the existing commercial payment system; payment reconciliation remains provider-verified.</p>
    <form className="tm-field-search" onSubmit={e=>{e.preventDefault();void load();}}><label>Search onboarded plants<input value={q} maxLength={100} onChange={e=>setQ(e.target.value)}/></label><button type="submit" disabled={busy}>Search payment plants</button></form>
    {error&&<p role="alert">{error}</p>}{busy&&<p role="status">Loading…</p>}
    {rows.map(plant=><article className="tm-field-plant-card" key={plant.id}><div className="tm-field-plant-heading"><Factory size={24}/><div><strong>{plant.name}</strong><p>{plant.city} · {plant.owner_name||'Owner name unavailable'}</p><p>{plant.owner_email||'No owner email'} · {plant.owner_phone||plant.contact_phone||'No contact number'}</p></div></div><p>{plant.subscription?`${plant.subscription.name} · ${plant.subscription.status}`:plant.subscription===null?'No subscription recorded':'Subscription status unavailable'}</p>{plant.subscription?.status==='ACTIVE'&&plant.server_now&&<p><ExpiryCountdown endsAt={plant.subscription.ends_at} serverNow={plant.server_now}/></p>}{plant.promotion&&<p>Promotion: {plant.promotion.status} · {plant.promotion.radius_km} km{plant.promotion.status==='ACTIVE'&&plant.promotion.ends_at&&plant.server_now&&<> · <ExpiryCountdown endsAt={plant.promotion.ends_at} serverNow={plant.server_now}/></>}</p>}<button type="button" onClick={()=>setSelected(plant)}>View subscription &amp; promotion payments</button></article>)}
    {!busy&&!error&&!rows.length&&<p>No approved plants with assigned owners match this search.</p>}
    <div><button type="button" disabled={busy||offset===0} onClick={()=>void load(Math.max(0,offset-20))}>Previous payment page</button> <button type="button" disabled={busy||offset+20>=total} onClick={()=>void load(offset+20)}>Next payment page</button></div>
    {selected&&<section><h4>{selected.name}</h4><CommercialPayments key={selected.id} plantId={selected.id} canReconcile={canReconcile}/><p className="tm-field-note">Admin-generated payment links, package activation and paid radius selection require additional server-side commercial integration. Do not activate a package solely from a shared payment link.</p></section>}
  </section>;
}
