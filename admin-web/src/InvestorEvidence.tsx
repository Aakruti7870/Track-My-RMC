import { useEffect, useRef, useState } from 'react';
import apiClient from './api';

type Evidence = {
  as_of: string; window_start: string; paid_plants: number; subscription_orders: number;
  subscription_gross_minor: string; promotion_gross_minor: string; known_cohort_refunds_minor: string;
  unlinked_registration_count: number; unlinked_registration_minor: string;
  production_batches: number; production_plants: number; production_m3: string; scope: string;
};
function rupees(paise: string) {
  if (!/^\d+$/.test(paise)) return 'Unavailable';
  const padded = paise.padStart(3, '0');
  const whole = padded.slice(0, -2);
  const grouped = whole.replace(/\B(?=(\d{2})*\d{3}$)/g, ',');
  return '₹' + grouped + '.' + padded.slice(-2);
}
export function InvestorEvidence() {
  const [data,setData] = useState<Evidence|null>(null);
  const [busy,setBusy] = useState(false);
  const [error,setError] = useState('');
  const active = useRef<AbortController|null>(null);
  useEffect(() => () => { active.current?.abort(); }, []);
  async function load() {
    active.current?.abort();
    const controller = new AbortController();
    active.current = controller;
    setData(null);setBusy(true);setError('');
    try {
      const response = await apiClient.get<Evidence>('/api/control-center/investor-evidence',{signal:controller.signal});
      if (!controller.signal.aborted) setData(response.data);
    } catch {
      if (!controller.signal.aborted) setError('Evidence unavailable. Verify permissions and recent MFA.');
    } finally {
      if (!controller.signal.aborted) setBusy(false);
    }
  }
  const items = data ? [
    ['Active paid plants (conservative)',String(data.paid_plants)],
    ['Invoiced subscription orders · 30 days',String(data.subscription_orders)],
    ['Verified invoiced subscription gross · 30 days',rupees(data.subscription_gross_minor)],
    ['Verified invoiced promotion gross · 30 days',rupees(data.promotion_gross_minor)],
    ['Known successful refunds for 30-day order cohort',rupees(data.known_cohort_refunds_minor)],
    ['Unlinked verified registration orders · current',String(data.unlinked_registration_count)],
    ['Unlinked verified registration gross · current',rupees(data.unlinked_registration_minor)],
    ['Production ledger batches · 30 days',String(data.production_batches)],
    ['Production ledger plants · 30 days',String(data.production_plants)],
    ['Production ledger quantity · 30 days',data.production_m3+' m³'],
  ] : [];
  return <section aria-label="Investor readiness evidence" style={{marginTop:14,padding:16,border:'1px solid var(--tm-border)',borderRadius:10}}>
    <h2>Investor readiness · internal evidence</h2>
    <p>Restricted to authorized Central Admin sessions with recent MFA. Not an external investor portal.</p>
    <button type="button" disabled={busy} onClick={()=>void load()}>{busy?'Loading…':'Load or refresh evidence'}</button>
    {error&&<p role="alert">{error}</p>}
    {data&&<>
      <p>Snapshot: {new Date(data.as_of).toLocaleString('en-IN',{timeZone:'Asia/Kolkata'})} IST</p>
      <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,210px),1fr))',gap:10}}>
        {items.map(([label,value])=><div key={label} style={{padding:12,border:'1px solid var(--tm-border)',borderRadius:8}}>
          <div>{label}</div><strong style={{fontSize:20}}>{value}</strong>
        </div>)}
      </div>
      <p>{data.scope} Known Play review fixtures excluded from commercial plant and production cohorts; other demo/test data requires independent exclusion. Registration collections are not fulfilled sales. Refunds are cohort evidence, not cash flow for the refund date. Reconcile with bank and accounting records before disclosure.</p>
    </>}
  </section>;
}
