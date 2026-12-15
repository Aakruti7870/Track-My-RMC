import React, { useEffect, useRef, useState } from 'react';
import { MessageCircle, Factory } from 'lucide-react';
import apiClient from './api';
import { CommercialPayments } from './CommercialPayments';

export type InviteRecord = { key:string; name:string; status:'prepared'|'confirmed'; at:string };
type Target = { key:string; name:string };
const normalizePhone=(input:string)=>{
  const value=input.trim();
  return /^\d{10}$/.test(value)?'91'+value:/^\+[1-9]\d{7,14}$/.test(value)?value.slice(1):null;
};
const messageFor=(name:string)=>'Hello '+name+',\n\nWe invite your RMC plant to explore TrackMyRMC for concrete enquiries, orders, dispatch and plant operations.\n\nhttps://trackmyrmc.com\n\nTeam TrackMyRMC\nIf you do not wish to receive further invitations, please let us know.';
export function ManualPlantInvite({plant,record,onRecord,children}:{plant:Target;record?:InviteRecord;onRecord:(record:InviteRecord)=>void;children?:React.ReactNode}) {
  const [open,setOpen]=useState(false),[phone,setPhone]=useState(''),[consent,setConsent]=useState(false);
  const recipient=normalizePhone(phone);
  const link=recipient&&consent?'https://wa.me/'+recipient+'?text='+encodeURIComponent(messageFor(plant.name)):null;
  return <div>
    <div className="tm-clean-card-actions"><button type="button" onClick={()=>setOpen(v=>!v)} aria-expanded={open}><MessageCircle size={16}/> {record?.status==='confirmed'?'Invitation confirmed':'Invite Plant'}</button>{children}</div>
    {open&&<div className="tm-clean-action-panel">
      {record?.status==='confirmed'?<p role="status">Manually confirmed in this sign-in session.</p>:<>
        <label>Recipient WhatsApp number<input type="tel" value={phone} maxLength={16} onChange={e=>{setPhone(e.target.value);setConsent(false);}} placeholder="+91… or 10-digit mobile"/></label>
        <label><input type="checkbox" checked={consent} onChange={e=>setConsent(e.target.checked)}/> Recipient agreed to this invitation; I checked that they have not opted out.</label>
        {link?<a className="tm-clean-whatsapp-link" href={link} target="_blank" rel="noopener noreferrer" onClick={()=>onRecord({key:plant.key,name:plant.name,status:'prepared',at:new Date().toISOString()})}>Open WhatsApp</a>:<button type="button" disabled>Open WhatsApp</button>}
        {record?.status==='prepared'&&<button type="button" onClick={()=>{if(window.confirm('Confirm only if you actually sent the message in WhatsApp.'))onRecord({...record,status:'confirmed',at:new Date().toISOString()});}}>Mark invitation sent</button>}
        <small>Manual handoff only. Choose your regular WhatsApp Business account and press Send. No server-side opt-out lookup or delivery verification is available in this web-only release. Counts reset when this session is reloaded or signed out.</small>
      </>}
    </div>}
  </div>;
}
export function SessionInvitationReport({records}:{records:InviteRecord[]}) {
  const confirmed=records.filter(row=>row.status==='confirmed').length;
  return <section aria-label="Invitation report" className="tm-clean-panel">
    <h3>Invitation Report</h3><p>Current browser sign-in session only. Not shared across devices or retained after reload. No Meta delivery/read receipts.</p>
    <div className="tm-kpi-row">{[['Plants recorded',records.length],['Manually confirmed',confirmed],['Not confirmed',records.length-confirmed]].map(([label,value])=><div className="tm-kpi-card" key={label}><small>{label}</small><strong>{value}</strong></div>)}</div>
    {!records.length?<p>No invitations recorded in this session.</p>:<div style={{overflowX:'auto'}}><table style={{width:'100%',textAlign:'left'}}><thead><tr><th>Plant</th><th>Status</th><th>Updated (IST)</th></tr></thead><tbody>{records.map(row=><tr key={row.key}><td>{row.name}</td><td>{row.status==='confirmed'?'Manually confirmed':'Prepared — not confirmed'}</td><td>{new Date(row.at).toLocaleString('en-IN',{timeZone:'Asia/Kolkata'})}</td></tr>)}</tbody></table></div>}
  </section>;
}
type PaymentPlant={id:string;name:string;city:string;owner_name:string|null;owner_email:string|null;onboarding_approved:boolean};
export function PlantPaymentsWorkspace({canReconcile,initialPlantId}:{canReconcile:boolean;initialPlantId:string|null}) {
  const [rows,setRows]=useState<PaymentPlant[]>([]),[selected,setSelected]=useState<string|null>(initialPlantId),[q,setQ]=useState(''),[busy,setBusy]=useState(false),[error,setError]=useState(''),[offset,setOffset]=useState(0),[total,setTotal]=useState(0);
  const generation=useRef(0);
  async function load(page=0){
    const request=++generation.current;
    setBusy(true);setError('');setRows([]);
    try{const {data}=await apiClient.get('/api/control-center/plants/master',{params:{q:q.trim(),owner:'assigned',status:'approved',limit:20,offset:page}});if(request===generation.current){setRows(data.items||[]);setTotal(Number(data.total||0));setOffset(page);}}
    catch{if(request===generation.current)setError('Plant payment directory unavailable.');}
    finally{if(request===generation.current)setBusy(false);}
  }
  useEffect(()=>{void load();return()=>{generation.current++;};},[]);
  return <section aria-label="Plans and payments" className="tm-clean-panel">
    <h3>Plans &amp; Payments</h3><p>Existing verified payment records, reconciliation and refund controls. No manual entitlement or expiry changes.</p>
    {selected?<><button type="button" onClick={()=>setSelected(null)}>Back to payment plants</button><CommercialPayments key={selected} plantId={selected} canReconcile={canReconcile}/></>:<>
      <form className="tm-clean-search" onSubmit={event=>{event.preventDefault();void load();}}><label>Search onboarded plants<input value={q} maxLength={100} onChange={e=>setQ(e.target.value)}/></label><button type="submit" disabled={busy}>Find payment records</button></form>
      {error&&<p role="alert">{error}</p>}{busy&&<p role="status">Loading…</p>}
      {rows.map(plant=><article className="tm-clean-plant-card" key={plant.id}><div className="tm-clean-plant-heading"><Factory size={24}/><div><strong>{plant.name}</strong><p>{plant.city} · {plant.owner_name||'Owner not assigned'}</p><small>{plant.owner_email||'No owner email'}</small></div></div><button type="button" onClick={()=>setSelected(plant.id)}>View plant payments</button></article>)}
      {!busy&&!error&&!rows.length&&<p>No approved plants with assigned owners match this search.</p>}
      <div><button type="button" disabled={busy||offset===0} onClick={()=>void load(Math.max(0,offset-20))}>Previous payment page</button> <button type="button" disabled={busy||offset+20>=total} onClick={()=>void load(offset+20)}>Next payment page</button></div>
    </>}
  </section>;
}
