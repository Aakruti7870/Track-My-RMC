import React, { useEffect, useRef, useState } from 'react';
import apiClient from './api';

type Event = {
  digest: string; event_type: string; order_id: string; attempts: number;
  received_at: string; next_attempt_at: string; completed_at: string|null; can_retry: boolean;
};
type Dispute = {
  id: string; order_id: string; amount_minor: number; status: string;
  respond_by: string|null; requires_review: boolean; last_checked_at: string;
  latest_review: { outcome: string; reviewed_status: string; reviewed_at: string }|null;
};
type Records = { events: Event[]; disputes: Dispute[] };
const outcomes = ['PROVIDER_ACTION_REQUIRED','FINANCE_ACTION_REQUIRED','RESOLVED_EXTERNALLY'] as const;
type Outcome = typeof outcomes[number];
type Action = {kind:'replay'; digest:string} | {kind:'dispute'; dispute:Dispute};

export function CommercialOperations({plantId, canManage}:{plantId:string;canManage:boolean}) {
  const [records,setRecords]=useState<Records|null>(null);
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState('');
  const [notice,setNotice]=useState('');
  const [action,setAction]=useState<Action|null>(null);
  const [reason,setReason]=useState('');
  const [outcome,setOutcome]=useState<Outcome>('PROVIDER_ACTION_REQUIRED');
  const generation=useRef(0);
  useEffect(()=>{
    generation.current++;
    setRecords(null);setBusy(false);setError('');setNotice('');setAction(null);setReason('');
    setOutcome('PROVIDER_ACTION_REQUIRED');
    return ()=>{generation.current++;};
  },[plantId]);
  const base='/api/control-center/plants/'+encodeURIComponent(plantId)+'/commercial-operations';
  const load=async()=>{
    if(busy)return;
    const current=++generation.current;
    setBusy(true);setError('');setNotice('');
    try {
      const {data}=await apiClient.get<Records>(base);
      if(current===generation.current)setRecords(data);
    } catch {
      if(current===generation.current)setError('Operations unavailable. Verify access and recent MFA.');
    } finally {
      if(current===generation.current)setBusy(false);
    }
  };
  const submit=async(e:React.FormEvent)=>{
    e.preventDefault();
    if(busy||!canManage||!action||reason.trim().length<10||reason.trim().length>500)return;
    const current=++generation.current;
    setBusy(true);setError('');setNotice('');
    try {
      if(action.kind==='replay'){
        await apiClient.post(base+'/webhooks/'+encodeURIComponent(action.digest)+'/replay',{reason:reason.trim()});
      }else{
        const d=action.dispute;
        await apiClient.post(base+'/orders/'+encodeURIComponent(d.order_id)+'/disputes/'+encodeURIComponent(d.id)+'/review',
          {expected_status:d.status,outcome,reason:reason.trim()});
      }
      if(current!==generation.current)return;
      setNotice(action.kind==='replay'?'Event queued for independent reconciliation.':'Review recorded. Provider status and entitlement are unchanged.');
      setAction(null);setReason('');
      const {data}=await apiClient.get<Records>(base);
      if(current===generation.current)setRecords(data);
    } catch {
      if(current===generation.current)setError('Action or refresh unavailable. Reload before retrying.');
    } finally {
      if(current===generation.current)setBusy(false);
    }
  };
  const open=(next:Action)=>{setAction(next);setReason('');setOutcome('PROVIDER_ACTION_REQUIRED');setNotice('');};
  return <section aria-label="Commercial operations" style={{marginTop:12,padding:12,border:'1px solid var(--tm-border)',borderRadius:8}}>
    <h4>Webhook and dispute operations</h4>
    <p>Plant-linked events only. Replay requests a provider check; it does not repeat a charge or refund. Unlinked provider events require separate operational review.</p>
    <button type="button" disabled={busy} onClick={()=>void load()}>Load or refresh operations</button>
    {error&&<p role="alert">{error}</p>}
    {notice&&<p role="status">{notice}</p>}
    {records&&<>
      <h5>Webhook events ({records.events.length})</h5>
      {records.events.map(event=><div key={event.digest} style={{borderTop:'1px solid var(--tm-border)',padding:'8px 0',overflowWrap:'anywhere'}}>
        <strong>{event.event_type}</strong>
        <p>Order: {event.order_id} · Attempts: {event.attempts}/20 · {event.completed_at?'Processed':event.can_retry?'Exhausted':'Queued or leased'}</p>
        <p>Received: {new Date(event.received_at).toLocaleString('en-IN',{timeZone:'Asia/Kolkata'})} IST</p>
        {canManage&&event.can_retry&&<button type="button" disabled={busy} onClick={()=>open({kind:'replay',digest:event.digest})}>Queue exhausted event for replay</button>}
      </div>)}
      <h5>Provider disputes ({records.disputes.length})</h5>
      {records.disputes.map(d=><div key={d.id} style={{borderTop:'1px solid var(--tm-border)',padding:'8px 0',overflowWrap:'anywhere'}}>
        <strong>{d.status} · {(d.amount_minor/100).toLocaleString('en-IN',{style:'currency',currency:'INR'})}</strong>
        <p>Reference: {d.id} · {d.requires_review?'Financial review required':'Provider reports no outstanding review'}</p>
        <p>Provider deadline: {d.respond_by??'Not supplied'}</p>
        {d.latest_review&&<p>Latest review: {d.latest_review.outcome} ({d.latest_review.reviewed_status})</p>}
        {canManage&&<button type="button" disabled={busy} onClick={()=>open({kind:'dispute',dispute:d})}>Record dispute review</button>}
      </div>)}
    </>}
    {action&&<form onSubmit={submit} style={{display:'grid',gap:8,marginTop:12}}>
      <strong>{action.kind==='replay'?'Replay event '+action.digest.slice(0,12):'Review dispute '+action.dispute.id}</strong>
      {action.kind==='dispute'&&<label>Review outcome
        <select value={outcome} disabled={busy} onChange={e=>setOutcome(e.target.value as Outcome)}>
          {outcomes.filter(v=>v!=='RESOLVED_EXTERNALLY'||!action.dispute.requires_review).map(v=><option key={v} value={v}>{v.replaceAll('_',' ')}</option>)}
        </select>
      </label>}
      <label>Required audit reason<textarea required minLength={10} maxLength={500} rows={3} value={reason} disabled={busy} onChange={e=>setReason(e.target.value)}/></label>
      <button type="submit" disabled={busy||!canManage||reason.trim().length<10}>Confirm {action.kind==='replay'?'replay':'review'}</button>
      <button type="button" disabled={busy} onClick={()=>{setAction(null);setReason('');}}>Cancel</button>
    </form>}
  </section>;
}
