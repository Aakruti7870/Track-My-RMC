import React, { useEffect, useRef, useState } from 'react';
import { MessageCircle, Factory } from 'lucide-react';
import apiClient from './api';
import { CommercialPayments } from './CommercialPayments';

type InviteRecord = { key:string; name:string; status:'prepared'|'confirmed'; at:string };
type Target = { key:string; name:string };
const normalizePhone=(input:string)=>{
  const value=input.trim();
  return /^\d{10}$/.test(value)?'91'+value:/^\+[1-9]\d{7,14}$/.test(value)?value.slice(1):null;
};
const messageFor=(name:string)=>'Hello '+name+',\n\nWe invite your RMC plant to explore TrackMyRMC for concrete enquiries, orders, dispatch and plant operations.\n\nhttps://trackmyrmc.com\n\nTeam TrackMyRMC\nIf you do not wish to receive further invitations, please let us know.';
const inviteApi='/api/control-center/plant-acquisition/invites';
type InviteTotals={total:number;confirmed:number;prepared:number};
function message(e:unknown){return typeof e==='object'&&e!==null&&'message' in e?String(e.message):'Unable to complete the invitation request.';}
export function ManualPlantInvite({plant,children}:{plant:Target;children?:React.ReactNode}) {
  const [open,setOpen]=useState(false),[phone,setPhone]=useState(''),[consent,setConsent]=useState(false);
  const [record,setRecord]=useState<InviteRecord|null>(null),[loading,setLoading]=useState(false),[busy,setBusy]=useState(false),[error,setError]=useState(''),[fallback,setFallback]=useState('');
  const recipient=normalizePhone(phone);
  useEffect(()=>{
    if(!open)return;
    let active=true;setLoading(true);setError('');setRecord(null);setFallback('');
    apiClient.get(inviteApi,{params:{key:plant.key}}).then(({data})=>{if(active)setRecord(data.items?.[0]||null);})
      .catch(e=>{if(active)setError(message(e));}).finally(()=>{if(active)setLoading(false);});
    return()=>{active=false;};
  },[open,plant.key]);
  async function prepare(){
    if(!recipient||!consent||busy||loading||record?.status==='confirmed')return;
    if(record?.status==='prepared'&&!window.confirm('Reopen only if the previous invitation was not sent. Otherwise mark it sent.'))return;
    const tab=window.open('about:blank','_blank');
    if(tab)tab.opener=null;
    setBusy(true);setError('');setFallback('');
    try{
      const {data}=await apiClient.post(inviteApi,{key:plant.key,name:plant.name,phone:'+'+recipient,consent_confirmed:true,resume:record?.status==='prepared'});
      if(data.status!=='prepared'||typeof data.key!=='string')throw new Error('Invitation preparation was not confirmed.');
      setRecord({key:data.key,name:plant.name,status:'prepared',at:new Date().toISOString()});
      const href='https://wa.me/'+recipient+'?text='+encodeURIComponent(messageFor(plant.name));
      if(tab&&!tab.closed)tab.location.replace(href);else setFallback(href);
      setPhone('');setConsent(false);
    }catch(e){tab?.close();setError(message(e));}finally{setBusy(false);}
  }
  async function confirm(){
    if(busy||record?.status!=='prepared'||!window.confirm('Confirm only if you actually sent the message in WhatsApp.'))return;
    setBusy(true);setError('');setFallback('');
    try{
      await apiClient.post(inviteApi+'/'+encodeURIComponent(record.key)+'/confirm');
      setRecord({...record,status:'confirmed',at:new Date().toISOString()});
    }catch(e){setError(message(e));}finally{setBusy(false);}
  }
  return <div>
    <div className="tm-clean-card-actions"><button type="button" disabled={busy} onClick={()=>setOpen(v=>!v)} aria-expanded={open}><MessageCircle size={16}/> {record?.status==='confirmed'?'Invitation confirmed':'Invite Plant'}</button>{children}</div>
    {open&&<div className="tm-clean-action-panel">
      {loading&&<p role="status">Checking invitation record…</p>}
      {!loading&&record?.status==='confirmed'?<p role="status">Invitation manually confirmed. No repeat invitation needed.</p>:!loading&&<>
        {record?.status==='prepared'&&<><p role="status">An invitation was prepared, but sending is not confirmed.</p><button type="button" disabled={busy} onClick={()=>void confirm()}>Mark invitation sent</button></>}
        {fallback&&<a className="tm-clean-whatsapp-link" href={fallback} target="_blank" rel="noopener noreferrer">Open WhatsApp (prepared invitation)</a>}
        <label>Recipient WhatsApp number<input type="tel" value={phone} maxLength={16} onChange={e=>{setPhone(e.target.value);setConsent(false);setFallback('');}} placeholder="+91… or 10-digit mobile"/></label>
        <label><input type="checkbox" checked={consent} onChange={e=>{setConsent(e.target.checked);if(!e.target.checked)setFallback('');}}/> Recipient agreed to this invitation; I checked that they have not opted out.</label>
        <button type="button" disabled={busy||!recipient||!consent} onClick={()=>void prepare()}>{busy?'Working…':record?.status==='prepared'?'Reopen WhatsApp':'Open WhatsApp'}</button>
        <small>Choose your regular WhatsApp Business account and press Send. Known opt-outs are checked before handoff. Return to confirm the send; no Meta delivery/read receipts.</small>
      </>}
      {error&&<p role="alert">{error} Close and reopen the record to refresh.</p>}
    </div>}
  </div>;
}
export function PersistentInvitationReport() {
  const [records,setRecords]=useState<InviteRecord[]>([]),[totals,setTotals]=useState<InviteTotals|null>(null),[offset,setOffset]=useState(0),[more,setMore]=useState(false),[busy,setBusy]=useState(false),[error,setError]=useState('');
  const generation=useRef(0);
  async function load(page=0){
    const id=++generation.current;setBusy(true);setError('');
    try{const {data}=await apiClient.get(inviteApi,{params:{offset:page}});if(id===generation.current){setRecords(data.items||[]);setTotals(data.totals);setOffset(page);setMore(Boolean(data.has_more));}}
    catch(e){if(id===generation.current){setRecords([]);setTotals(null);setError(message(e));}}
    finally{if(id===generation.current)setBusy(false);}
  }
  useEffect(()=>{void load();return()=>{generation.current++;};},[]);
  return <section aria-label="Invitation report" className="tm-clean-panel">
    <h3>Invitation Report</h3><p>Saved across admin sign-ins and devices. One record per plant identity; sent counts are operator-confirmed, not provider-verified.</p>
    <button type="button" disabled={busy} onClick={()=>void load(offset)}>Refresh report</button>
    {busy&&<p role="status">Loading invitations…</p>}{error&&<p role="alert">{error}</p>}
    {totals&&<div className="tm-kpi-row">{[['Plants recorded',totals.total],['Manually confirmed',totals.confirmed],['Not confirmed',totals.prepared]].map(([label,value])=><div className="tm-kpi-card" key={label}><small>{label}</small><strong>{value}</strong></div>)}</div>}
    {!records.length&&!busy&&!error?<p>No invitations recorded yet.</p>:<div style={{overflowX:'auto'}}><table style={{width:'100%',textAlign:'left'}}><thead><tr><th>Plant</th><th>Status</th><th>Updated (IST)</th></tr></thead><tbody>{records.map(row=><tr key={row.key}><td>{row.name}</td><td>{row.status==='confirmed'?'Manually confirmed':'Prepared — not confirmed'}</td><td>{new Date(row.at).toLocaleString('en-IN',{timeZone:'Asia/Kolkata'})}</td></tr>)}</tbody></table></div>}
    <button type="button" disabled={busy||offset===0} onClick={()=>void load(Math.max(0,offset-50))}>Previous report page</button> <button type="button" disabled={busy||!more} onClick={()=>void load(offset+50)}>Next report page</button>
  </section>;
}
function ExpiryCountdown({endsAt,serverNow,anchor}:{endsAt:string;serverNow:string;anchor:number}){
  const [now,setNow]=useState(()=>performance.now());
  useEffect(()=>{setNow(performance.now());const timer=window.setInterval(()=>setNow(performance.now()),1000);return()=>window.clearInterval(timer);},[endsAt,serverNow,anchor]);
  const end=Date.parse(endsAt),server=Date.parse(serverNow);
  if(!Number.isFinite(end)||!Number.isFinite(server))return <span>Expiry unavailable</span>;
  const remaining=Math.max(0,Math.floor((end-server-Math.max(0,now-anchor))/1000));
  return <span>{remaining===0?'Period ended — refresh status':Math.floor(remaining/86400)+'d '+Math.floor(remaining%86400/3600)+'h '+Math.floor(remaining%3600/60)+'m remaining'}</span>;
}
type PaymentPlant={id:string;owner_id:string;direct_plan?:{id:string;name:string;amount_minor:number;owner_id:string;collected_at:string|null}|null;name:string;city:string;owner_name:string|null;owner_email:string|null;owner_active?:boolean;onboarding_approved:boolean;server_now?:string|null;subscription?:{name:string;status:string;ends_at:string;starts_at:string}|null;promotion?:{status:string;radius_km:number;ends_at:string|null}|null};
const PLAN_LABELS:Record<string,string>={ESSENTIAL_1M:'Monthly',PROFESSIONAL_3M:'Professional Quarterly',BUSINESS_6M:'Business Plus · 6 months',ENTERPRISE_12M:'Enterprise 360 Annual'};
type PublishedPlan={sku:string;amount_minor:number};
const rupees=(minor:number)=>'₹'+(minor/100).toLocaleString('en-IN',{maximumFractionDigits:2});

function DirectPlanAction({plant,choice,version,refresh}:{plant:PaymentPlant;choice?:PublishedPlan;version?:number|null;refresh:()=>void}){
  const [note,setNote]=useState(''),[saving,setSaving]=useState(false),[error,setError]=useState('');
  const due=plant.direct_plan&&!plant.direct_plan.collected_at?plant.direct_plan:null;
  const value=note.trim();
  if(!due&&(!choice||!version||!plant.owner_id||!plant.owner_email))return null;
  if(!due&&['ACTIVE','SCHEDULED'].includes(plant.subscription?.status||''))return <p>An active or scheduled package already exists.</p>;
  async function submit(){
    if(saving)return;
    const summary=due
      ?'Confirm full payment received outside TrackMyRMC for '+due.name+' · '+rupees(due.amount_minor)+' · receipt '+value+'. No funds will be transferred.'
      :'Activate '+PLAN_LABELS[choice!.sku]+' immediately for '+plant.owner_email+'? '+rupees(choice!.amount_minor)+' will remain due. No payment will be taken.';
    if(!window.confirm(plant.name+' · '+plant.city+'\n'+summary))return;
    setSaving(true);setError('');
    try{
      await apiClient.post('/api/control-center/plants/'+encodeURIComponent(plant.id)+'/direct-plan',
        due?{action:'collect',subscription_id:due.id,receipt:value}:
          {action:'grant',owner_id:plant.owner_id,sku:choice!.sku,catalog_version:version,reason:value});
      refresh();
    }catch{
      setError('Could not confirm the change. Refresh and check pricing, existing subscriptions, receipt and payment records.');
      setSaving(false);
    }
  }
  return <div style={{display:'grid',gap:8}}>
    <p>{due?'Record only after receiving the full balance outside the app. This does not renew the plan.':'Start now and collect later. The full catalog price will remain due.'}</p>
    <label>{due?'Receipt reference':'Reason for granting credit'}
      <input value={note} disabled={saving} maxLength={due?100:500} placeholder={due?'At least 6 characters':'At least 10 characters'} onChange={event=>setNote(event.target.value)}/>
    </label>
    <button type="button" disabled={saving||value.length<(due?6:10)} onClick={()=>void submit()}>{saving?'Saving…':due?'Record full collection':'Direct Add Plan'}</button>
    {error&&<p role="alert">{error}</p>}
  </div>;
}

function SelectPlantPlan({plant,refresh}:{plant:PaymentPlant;refresh:()=>void}){
  const [plans,setPlans]=useState<PublishedPlan[]>([]),[version,setVersion]=useState<number|null>(null),[selected,setSelected]=useState(''),[error,setError]=useState(''),[busy,setBusy]=useState(false),[message,setMessage]=useState('');
  const [attempt,setAttempt]=useState(0),[open,setOpen]=useState(false);
  useEffect(()=>{
    if(!open)return;
    let active=true;setBusy(true);setError('');setPlans([]);setVersion(null);setSelected('');setMessage('');
    apiClient.get('/api/plant-plans/launch-catalog').then(({data})=>{
      if(!active)return;
      const options:PublishedPlan[]=(Array.isArray(data.plans)?data.plans:[]).filter((p:PublishedPlan)=>Object.prototype.hasOwnProperty.call(PLAN_LABELS,p.sku)&&Number.isSafeInteger(p.amount_minor)&&p.amount_minor>0);
      if(options.length!==4||new Set(options.map(p=>p.sku)).size!==4||!Number.isSafeInteger(data.catalog_version))throw Error('Pricing unavailable');
      setPlans(options);setVersion(data.catalog_version);
    }).catch(()=>{if(active)setError('Published pricing unavailable. Refresh before selecting a plan.');}).finally(()=>{if(active)setBusy(false);});
    return()=>{active=false;};
  },[plant.id,attempt,open]);
  const choice=plans.find(p=>p.sku===selected);
  const price=(minor:number)=>'₹'+(minor/100).toLocaleString('en-IN',{maximumFractionDigits:2});
  async function copyPlan(){
    if(!choice||version===null)return;
    const text='TrackMyRMC plan information for '+plant.name+'\n'+PLAN_LABELS[choice.sku]+' — '+price(choice.amount_minor)+' (published catalog v'+version+').\nFinal billing, eligibility and taxes are confirmed through the official owner account. No payment has been collected or access activated.\nOfficial sign-in: https://trackmyrmc.com/login';
    try{await navigator.clipboard.writeText(text);setMessage('Plan information copied. No payment link or payment order was created.');}catch{setMessage('Clipboard unavailable. Copy the selected plan details manually.');}
  }
  return <details className="tm-clean-panel" onToggle={event=>setOpen(event.currentTarget.open)}><summary>Select plan</summary>
    <p>Choose a plan to copy its price or activate it with payment due later.</p>
    {busy&&<p role="status">Loading pricing…</p>}{error&&<p role="alert">{error}</p>}
    <div className="tm-app-module-grid" role="group" aria-label="Published subscription plans">{plans.map(plan=><button type="button" key={plan.sku} aria-pressed={selected===plan.sku} className="tm-app-module" onClick={()=>{setSelected(plan.sku);setMessage('');}}><span>{PLAN_LABELS[plan.sku]}</span><strong>{price(plan.amount_minor)}</strong></button>)}</div>
    <button type="button" onClick={()=>setAttempt(n=>n+1)} disabled={busy}>Refresh published plans</button>
    <button type="button" disabled={!choice||busy} onClick={()=>void copyPlan()}>Copy selected plan information</button>
    {choice&&!busy&&<DirectPlanAction key={choice.sku} plant={plant} choice={choice} version={version} refresh={refresh}/>}
    {message&&<p role="status">{message}</p>}
  </details>;
}
export function PlantPaymentsWorkspace({canReconcile,initialPlantId}:{canReconcile:boolean;initialPlantId:string|null}) {
  const [rows,setRows]=useState<PaymentPlant[]>([]),[selected,setSelected]=useState<string|null>(initialPlantId),[q,setQ]=useState(''),[busy,setBusy]=useState(false),[error,setError]=useState(''),[offset,setOffset]=useState(0),[total,setTotal]=useState(0);
  const generation=useRef(0);
  const [directoryAnchor,setDirectoryAnchor]=useState(()=>performance.now());
  async function load(page=0){
    const request=++generation.current;
    setBusy(true);setError('');setRows([]);
    try{const {data}=await apiClient.get('/api/control-center/plants/master',{params:{q:q.trim(),owner:'assigned',status:'approved',include_commercial:true,limit:20,offset:page}});if(request===generation.current){setDirectoryAnchor(performance.now());setRows(data.items||[]);setTotal(Number(data.total||0));setOffset(page);}}
    catch{if(request===generation.current)setError('Plant payment directory unavailable.');}
    finally{if(request===generation.current)setBusy(false);}
  }
  useEffect(()=>{void load();return()=>{generation.current++;};},[]);
  return <section aria-label="Plans and payments" className="tm-clean-panel">
    <h3>Plans &amp; Payments</h3><p>Select a plan to grant immediate access on credit. Record later collections separately from provider payments.</p>
    {selected?<><button type="button" onClick={()=>setSelected(null)}>Back to payment plants</button><CommercialPayments key={selected} plantId={selected} canReconcile={canReconcile}/></>:<>
      <form className="tm-clean-search" onSubmit={event=>{event.preventDefault();void load();}}><label>Search onboarded plants<input value={q} maxLength={100} onChange={e=>setQ(e.target.value)}/></label><button type="submit" disabled={busy}>Find payment records</button></form>
      {error&&<p role="alert">{error}</p>}{busy&&<p role="status">Loading…</p>}
      {rows.map(plant=><article className="tm-clean-plant-card" key={plant.id}><div className="tm-clean-plant-heading"><Factory size={24}/><div><strong>{plant.name}</strong><p>{plant.city} · {plant.owner_name||'Owner not assigned'}</p><small>{plant.owner_email||'No owner email'}</small></div></div><p>{plant.subscription?plant.subscription.name+' · '+plant.subscription.status:plant.subscription===null?'No subscription recorded':'Subscription status unavailable'}</p>{plant.subscription?.status==='ACTIVE'&&plant.server_now&&<p><ExpiryCountdown endsAt={plant.subscription.ends_at} serverNow={plant.server_now} anchor={directoryAnchor}/></p>}{plant.promotion&&<p>Promotion: {plant.promotion.status} · {plant.promotion.radius_km} km {plant.promotion.status==='ACTIVE'&&plant.promotion.ends_at&&plant.server_now&&<ExpiryCountdown endsAt={plant.promotion.ends_at} serverNow={plant.server_now} anchor={directoryAnchor}/>}</p>}{plant.direct_plan&&<p><strong>{plant.direct_plan.name} · {rupees(plant.direct_plan.amount_minor)}</strong> · {plant.direct_plan.collected_at?'Collected offline on '+new Date(plant.direct_plan.collected_at).toLocaleDateString('en-IN',{timeZone:'Asia/Kolkata'}):'Payment due'}</p>}
        {canReconcile&&(plant.direct_plan&&!plant.direct_plan.collected_at
          ?<DirectPlanAction plant={plant} refresh={()=>void load(offset)}/>
          :plant.owner_active!==false&&<SelectPlantPlan key={plant.id} plant={plant} refresh={()=>void load(offset)}/>)} <button type="button" onClick={()=>setSelected(plant.id)}>View plant payments</button></article>)}
      {!busy&&!error&&!rows.length&&<p>No approved plants with assigned owners match this search.</p>}
      <div><button type="button" disabled={busy||offset===0} onClick={()=>void load(Math.max(0,offset-20))}>Previous payment page</button> <button type="button" disabled={busy||offset+20>=total} onClick={()=>void load(offset+20)}>Next payment page</button></div>
    </>}
  </section>;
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
  return <details style={{padding:12,border:'1px solid var(--tm-border)',borderRadius:10,marginTop:12}}>
    <summary style={{fontWeight:700,cursor:'pointer'}}>Register Driver</summary>
    <form onSubmit={register} style={{display:'grid',gap:8,marginTop:10}}>
      <label>Driver name<input required maxLength={120} style={{display:'block',width:'100%',padding:10,boxSizing:'border-box'}} value={form.name} onChange={e=>setForm(old=>({...old,name:e.target.value}))}/></label>
      <label>Driver WhatsApp number<input required type="tel" maxLength={20} placeholder="+91…" style={{display:'block',width:'100%',padding:10,boxSizing:'border-box'}} value={form.phone} onChange={e=>setForm(old=>({...old,phone:e.target.value}))}/></label>
      <label>Registration reason<input required minLength={10} maxLength={500} style={{display:'block',width:'100%',padding:10,boxSizing:'border-box'}} value={form.reason} onChange={e=>setForm(old=>({...old,reason:e.target.value}))}/></label>
      <p style={{fontSize:12,margin:0}}>New and eligible released Driver identities only. A number already used by a Customer, Owner, Staff or Admin is not silently reassigned.</p>
      <button type="submit" className="tm-workspace-button" disabled={busy}>{busy?'Registering…':'Register Driver'}</button>
      {notice&&<p role="status">{notice}</p>}{error&&<p role="alert">{error}</p>}
    </form>
  </details>;
}
