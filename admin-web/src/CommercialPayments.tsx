import React, { useEffect, useRef, useState } from 'react';
import apiClient from './api';
import { CommercialRefunds } from './CommercialRefunds';
import { CommercialOperations } from './CommercialOperations';

type Refund = {
  id: string;
  amount_minor: number;
  status: string;
  last_checked_at: string;
};

type Payment = {
  provider?: 'cashfree'|'razorpay';
  id: string;
  sku: string;
  amount_minor: number;
  status: string;
  created_at: string;
  verified_at: string | null;
  invoice_number: string | null;
  refund_review: boolean;
  email_status: string | null;
  refunds: Refund[];
};

type RegistrationPayment = {
  provider?: 'cashfree'|'razorpay';
  id: string; request_number: string; sku: string; amount_minor: number;
  status: string; verified_at: string | null;
};
type BillingRecords = {orders: Payment[]; registrations?: RegistrationPayment[]};

function money(amount: number) {
  return (amount / 100).toLocaleString('en-IN', { style: 'currency', currency: 'INR' });
}

function date(value: string | null) {
  return value ? new Date(value).toLocaleString('en-IN', { timeZone: 'Asia/Kolkata' }) + ' IST' : 'Not verified';
}

// The selected plant is the scope, never a user-entered payer identifier.
// Loading is explicit because the existing endpoint requires fresh MFA.
export function CommercialPayments({ plantId, canReconcile }: { plantId: string; canReconcile: boolean }) {
  const [orders, setOrders] = useState<Payment[] | null>(null);
  const [registrations, setRegistrations] = useState<RegistrationPayment[]>([]);
  const [selectedRegistration, setSelectedRegistration] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [selectedOrder, setSelectedOrder] = useState<string | null>(null);
  const [reason, setReason] = useState('');
  const [notice, setNotice] = useState('');
  const generation = useRef(0);
  useEffect(() => {
    generation.current++;
    setOrders(null);
    setRegistrations([]);
    setSelectedRegistration(null);
    setBusy(false);
    setError('');
    setSelectedOrder(null);
    setReason('');
    setNotice('');
    return () => { generation.current++; };
  }, [plantId]);

  const load = async () => {
    if (busy) return;
    const current = ++generation.current;
    setBusy(true);
    setOrders(null);
    setRegistrations([]);
    setSelectedRegistration(null);
    setReason('');
    setError('');
    try {
      const { data } = await apiClient.get<BillingRecords>(
        '/api/control-center/plants/' + encodeURIComponent(plantId) + '/commercial-payments'
      );
      if (current === generation.current) { setOrders(data.orders); setRegistrations(data.registrations ?? []); }
    } catch {
      if (current === generation.current) setError('Payment records unavailable. Verify your permission and authenticator, then retry.');
    } finally {
      if (current === generation.current) setBusy(false);
    }
  };

  const reconcile = async (event: React.FormEvent) => {
    event.preventDefault();
    if (busy || !canReconcile || !selectedOrder || reason.trim().length < 10 || reason.trim().length > 500) return;
    const current = ++generation.current;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await apiClient.post('/api/control-center/plants/' + encodeURIComponent(plantId) + '/commercial-payments/' + encodeURIComponent(selectedOrder) + '/reconcile', {reason:reason.trim()});
      if (generation.current !== current) return;
      setNotice('Provider reconciliation completed. Review the returned payment and refund status; this is not a refund approval.');
      setSelectedOrder(null);
      setReason('');
      const { data } = await apiClient.get<BillingRecords>('/api/control-center/plants/' + encodeURIComponent(plantId) + '/commercial-payments');
      if (generation.current === current) setOrders(data.orders);
    } catch {
      if (generation.current === current) setError('Provider reconciliation or refresh unavailable. No manual payment or refund was approved.');
    } finally {
      if (generation.current === current) setBusy(false);
    }
  };

  const link = async (event: React.FormEvent) => {
    event.preventDefault();
    if (busy || !canReconcile || !selectedRegistration || reason.trim().length < 10 || reason.trim().length > 500) return;
    const current = ++generation.current;
    setBusy(true); setError(''); setNotice('');
    try {
      await apiClient.post('/api/control-center/plants/' + encodeURIComponent(plantId) + '/commercial-registration/link',
        {order_id:selectedRegistration,reason:reason.trim()});
      if (current !== generation.current) return;
      setNotice('Registration payment linked. Review the verified invoice and entitlement below. No new charge was created.');
      setSelectedRegistration(null); setReason('');
      const { data } = await apiClient.get<BillingRecords>('/api/control-center/plants/' + encodeURIComponent(plantId) + '/commercial-payments');
      if (current === generation.current) { setOrders(data.orders); setRegistrations(data.registrations ?? []); }
    } catch {
      if (current === generation.current) setError('Link or refresh unavailable. Refresh payment records before retrying. Never create a second payment.');
    } finally {
      if (current === generation.current) setBusy(false);
    }
  };

  return <section aria-label="Plant commercial payments" style={{marginTop:14,padding:14,border:'1px solid var(--tm-border)',borderRadius:10}}>
    <h3 style={{margin:'0 0 8px'}}>Commercial payments</h3>
    <p style={{fontSize:13,color:'var(--tm-muted)'}}>Plant-specific subscriptions, promotions, invoices, delivery status and reconciled refunds. Financial review, independent provider reconciliation and separately approved refunds to the original payment method.</p>
    <button type="button" onClick={()=>void load()} disabled={busy} aria-busy={busy}>{busy ? 'Loading…' : 'Load or refresh payments'}</button>
    {error && <p role="alert">{error}</p>}
    {notice && <p role="status">{notice}</p>}
    {orders !== null && <p role="status">{orders.length === 0 ? 'No commercial payment records.' : orders.length + ' most recent commercial orders.'}</p>}
    {registrations.map(item=><article key={item.id} style={{marginTop:10,padding:12,border:'1px solid var(--tm-border)',borderRadius:8}}>
      <strong>Registration {item.request_number} · {item.sku} · {money(item.amount_minor)}</strong>
      <p>Payment: {item.status} · Gateway: {item.provider==='razorpay'?'Razorpay':'Cashfree'} · Verified: {date(item.verified_at)}</p>
      <p>Link only after confirming this registration belongs to the selected, approved plant and owner. No new charge is created.</p>
      {canReconcile && item.status==='PAID_AWAITING_APPROVAL' && selectedRegistration!==item.id &&
        <button type="button" disabled={busy} onClick={()=>{setSelectedRegistration(item.id);setSelectedOrder(null);setReason('');}}>Link verified registration payment</button>}
      {canReconcile && selectedRegistration===item.id && <form onSubmit={link} style={{display:'grid',gap:8}}>
        <label>Reason for linking to this plant<textarea required minLength={10} maxLength={500} rows={2} disabled={busy} value={reason} onChange={e=>setReason(e.target.value)} /></label>
        <button type="submit" disabled={busy||reason.trim().length<10}>Confirm registration payment link</button>
        <button type="button" disabled={busy} onClick={()=>{setSelectedRegistration(null);setReason('');}}>Cancel</button>
      </form>}
    </article>)}
    {orders?.map(order=><article key={order.id} style={{marginTop:10,padding:12,border:'1px solid var(--tm-border)',borderRadius:8,overflowWrap:'anywhere'}}>
      <strong>{order.sku} · {money(order.amount_minor)}</strong>
      <p style={{fontSize:13,margin:'6px 0'}}>Payment: {order.status} · Gateway: {order.provider==='razorpay'?'Razorpay':'Cashfree'} · Invoice: {order.invoice_number ?? 'Not issued'} · Email: {order.email_status ?? 'Not queued'}</p>
      <p style={{fontSize:12,margin:'4px 0'}}>Order: {order.id}</p>
      <p style={{fontSize:12,margin:'4px 0'}}>Created: {date(order.created_at)} · Verified: {date(order.verified_at)}</p>
      {(order.refund_review || order.status === 'REVIEW') && <p role="status" style={{fontWeight:600}}>Financial review required. Reconcile with the provider before taking any action.</p>}
      {canReconcile && selectedOrder !== order.id && <button type="button" disabled={busy} onClick={()=>{setSelectedOrder(order.id);setSelectedRegistration(null);setReason('');setNotice('');}}>Reconcile with provider</button>}
      {canReconcile && selectedOrder === order.id && <form onSubmit={reconcile} style={{display:'grid',gap:8,marginTop:10}}>
        <label style={{display:'grid',gap:4}}>Reason for provider reconciliation
          <textarea required minLength={10} maxLength={500} rows={2} disabled={busy} value={reason} onChange={e=>setReason(e.target.value)} />
        </label>
        <button type="submit" disabled={busy||reason.trim().length<10}>Confirm provider reconciliation</button>
        <button type="button" disabled={busy} onClick={()=>{setSelectedOrder(null);setReason('');}}>Cancel</button>
      </form>}
      <CommercialRefunds kind="plant" scope={plantId} orderId={order.id} canManage={canReconcile}/>
      {order.refunds.map(refund=><div key={refund.id} style={{borderTop:'1px solid var(--tm-border)',paddingTop:8,marginTop:8,fontSize:12}}>
        <strong>Refund · {money(refund.amount_minor)} · {refund.status}</strong>
        <p>Provider reference: {refund.id} · Last checked: {date(refund.last_checked_at)}</p>
      </div>)}
    </article>)}
    <CommercialOperations plantId={plantId} canManage={canReconcile}/>
  </section>;
}
