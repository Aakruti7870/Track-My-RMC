import { useEffect, useRef, useState } from 'react';
import apiClient from './api';

type RefundRequest = {
  id: string; amount_minor: number; status: string; reason: string;
  decision_reason: string | null; merchant_refund_id: string;
  provider_refund_id: string | null; provider_status: string | null;
  refund_arn: string | null; can_decide: boolean;
};
type Records = {
  provider?: 'razorpay'|'cashfree';
  verified: boolean; paid_minor: number; remaining_minor: number;
  execution_enabled: boolean; payment_status: string; requests: RefundRequest[];
};
const openStatuses = ['REQUESTED','SUBMITTING','UNCERTAIN','PENDING'];
function money(minor: number) {
  return (minor/100).toLocaleString('en-IN',{style:'currency',currency:'INR'});
}
function paise(input: string) {
  if(!/^\d{1,7}(\.\d{1,2})?$/.test(input)) return 0;
  const [whole,fraction='']=input.split('.');
  return Number(whole)*100+Number(fraction.padEnd(2,'0'));
}

export function CommercialRefunds({kind,scope,orderId,canManage}:{
  kind:'plant'|'registration'; scope:string; orderId:string; canManage:boolean;
}) {
  const base='/api/control-center/commercial-refunds/'+kind+'/'+encodeURIComponent(scope)+'/'+encodeURIComponent(orderId);
  const [records,setRecords]=useState<Records|null>(null);
  const [busy,setBusy]=useState(false),[error,setError]=useState(''),[notice,setNotice]=useState('');
  const [showRequest,setShowRequest]=useState(false),[amount,setAmount]=useState(''),[reason,setReason]=useState('');
  const [decision,setDecision]=useState<{id:string;approve:boolean}|null>(null),[decisionReason,setDecisionReason]=useState('');
  const generation=useRef(0);
  const inFlight=useRef(false);
  useEffect(()=>{
    generation.current++; inFlight.current=false;setRecords(null);setBusy(false);setError('');setNotice('');
    setShowRequest(false);setAmount('');setReason('');setDecision(null);setDecisionReason('');
    return ()=>{generation.current++;};
  },[base]);
  const perform=async(action:()=>Promise<unknown>,message:string)=>{
    if(inFlight.current)return;
    inFlight.current=true;
    const current=++generation.current;
    setBusy(true);setError('');setNotice('');
    try{
      await action();
      if(generation.current!==current)return;
      const {data}=await apiClient.get<Records>(base);
      if(generation.current===current){
        setRecords(data);setNotice(message);setShowRequest(false);setDecision(null);
        setAmount('');setReason('');setDecisionReason('');
      }
    }catch{
      if(generation.current===current){
        setError('Request or provider status could not be confirmed. Refresh the existing records; do not create another refund. Check permission, MFA and merchant configuration.');
      }
    }finally{
      if(generation.current===current){inFlight.current=false;setBusy(false);}
    }
  };
  const amountMinor=paise(amount);
  const open=records?.requests.some(r=>openStatuses.includes(r.status));
  const canRequest=canManage&&records?.verified&&!open&&(records.remaining_minor>0);
  const selected=records?.requests.find(r=>r.id===decision?.id);
  return <section aria-label="Commercial refund controls" style={{borderTop:'1px solid var(--tm-border)',marginTop:12,paddingTop:10,display:'grid',gap:8}}>
    <strong>Refund management</strong>
    <button type="button" disabled={busy} onClick={()=>void perform(async()=>{},'Refund records refreshed.')}>
      {busy?'Working…':'Load refund controls'}
    </button>
    {error&&<p role="alert">{error}</p>}
    {notice&&<p role="status">{notice}</p>}
    {records&&<>
      <p style={{fontSize:12,margin:0}}>Payment: {records.payment_status} · Original amount: {money(records.paid_minor)} · Estimated remaining: {money(Math.max(0,records.remaining_minor))}</p>
      <p style={{fontSize:12,margin:0}}>Actual amount is rechecked with the original payment provider at approval. Refunds return only to the original payment method. Separate authorized administrators must request and approve.</p>
      {!records.execution_enabled&&<p role="status">Live refund execution is disabled. No money will be transferred until the production refund gate is enabled.</p>}
      {canRequest&&!showRequest&&<button type="button" disabled={busy} onClick={()=>{setShowRequest(true);setDecision(null);}}>Request full or partial refund</button>}
      {showRequest&&canRequest&&<form style={{display:'grid',gap:8}} onSubmit={e=>{
        e.preventDefault();
        if(amountMinor<=0||amountMinor>records.remaining_minor||reason.trim().length<10)return;
        void perform(()=>apiClient.post(base,{amount_minor:amountMinor,reason:reason.trim()}),'Refund requested. A different administrator must review and approve it.');
      }}>
        <label>Refund amount (INR)<input required inputMode="decimal" value={amount} onChange={e=>setAmount(e.target.value)} disabled={busy}/></label>
        <button type="button" disabled={busy} onClick={()=>setAmount((records.remaining_minor/100).toFixed(2))}>Use remaining amount</button>
        <label>Reason for refund<textarea required minLength={10} maxLength={500} value={reason} onChange={e=>setReason(e.target.value)} disabled={busy}/></label>
        <button type="submit" disabled={busy||amountMinor<=0||amountMinor>records.remaining_minor||reason.trim().length<10}>Submit refund request</button>
        <button type="button" disabled={busy} onClick={()=>setShowRequest(false)}>Cancel</button>
      </form>}
      {records.requests.map(r=><article key={r.id} style={{border:'1px solid var(--tm-border)',borderRadius:8,padding:10,overflowWrap:'anywhere'}}>
        <strong>{money(r.amount_minor)} · {r.status}</strong>
        <p style={{fontSize:12}}>Request: {r.merchant_refund_id} · {records.provider==='razorpay'?'Razorpay':'Cashfree'}: {r.provider_refund_id??'Not confirmed'} · Provider status: {r.provider_status??'Not available'}</p>
        <p style={{fontSize:12}}>Reason: {r.reason}{r.decision_reason?' · Decision: '+r.decision_reason:''}</p>
        {r.refund_arn&&<p style={{fontSize:12}}>Bank reference (ARN): {r.refund_arn}</p>}
        {r.status==='SUCCESS'&&<p role="status">Refund confirmed by the payment provider; bank credit may take additional time.</p>}
        {r.status==='UNCERTAIN'&&<p role="status">Submission outcome uncertain. Refresh or reconcile in the original provider dashboard. Do not submit a new refund.</p>}
        {canManage&&r.can_decide&&<div style={{display:'flex',gap:8,flexWrap:'wrap'}}>
          <button type="button" disabled={busy||!records.execution_enabled} onClick={()=>{setDecision({id:r.id,approve:true});setDecisionReason('');setShowRequest(false);}}>Approve actual refund</button>
          <button type="button" disabled={busy} onClick={()=>{setDecision({id:r.id,approve:false});setDecisionReason('');setShowRequest(false);}}>Decline request</button>
        </div>}
        {['SUBMITTING','UNCERTAIN','PENDING'].includes(r.status)&&<button type="button" disabled={busy}
          onClick={()=>void perform(()=>apiClient.post(base+'/'+encodeURIComponent(r.id)+'/refresh',{}),'Provider refund status refreshed.')}>Verify refund status</button>}
      </article>)}
      {decision&&selected&&canManage&&selected.can_decide&&<form style={{display:'grid',gap:8}} onSubmit={e=>{
        e.preventDefault();
        if(decisionReason.trim().length<10||decision.approve&&!records.execution_enabled)return;
        void perform(()=>apiClient.post(base+'/'+encodeURIComponent(decision.id)+'/decide',{approve:decision.approve,reason:decisionReason.trim()}),
          'Decision recorded. Read the provider status before treating a refund as complete.');
      }}>
        <strong>{decision.approve?'Send real refund to '+(records.provider==='razorpay'?'Razorpay':'Cashfree'):'Decline refund request'} · {money(selected.amount_minor)}</strong>
        <label>Decision reason<textarea required minLength={10} maxLength={500} value={decisionReason} onChange={e=>setDecisionReason(e.target.value)} disabled={busy}/></label>
        <button type="submit" disabled={busy||decisionReason.trim().length<10||(decision.approve&&!records.execution_enabled)}>
          {decision.approve?'Confirm and send actual refund':'Confirm decline'}
        </button>
        <button type="button" disabled={busy} onClick={()=>setDecision(null)}>Cancel</button>
      </form>}
    </>}
  </section>;
}
