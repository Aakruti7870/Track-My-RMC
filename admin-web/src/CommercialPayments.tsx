import React, { useEffect, useRef, useState } from 'react';
import apiClient from './api';

type Refund = {
  id: string;
  amount_minor: number;
  status: string;
  last_checked_at: string;
};

type Payment = {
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

function money(amount: number) {
  return (amount / 100).toLocaleString('en-IN', { style: 'currency', currency: 'INR' });
}

function date(value: string | null) {
  return value ? new Date(value).toLocaleString('en-IN', { timeZone: 'Asia/Kolkata' }) + ' IST' : 'Not verified';
}

// The selected plant is the scope, never a user-entered payer identifier.
// Loading is explicit because the existing endpoint requires fresh MFA.
export function CommercialPayments({ plantId }: { plantId: string }) {
  const [orders, setOrders] = useState<Payment[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const generation = useRef(0);
  useEffect(() => {
    const current = ++generation.current;
    setOrders(null);
    setBusy(false);
    setError('');
    return () => { if (generation.current === current) generation.current++; };
  }, [plantId]);

  const load = async () => {
    if (busy) return;
    const current = ++generation.current;
    setBusy(true);
    setOrders(null);
    setError('');
    try {
      const { data } = await apiClient.get<{orders: Payment[]}>(
        '/api/control-center/plants/' + encodeURIComponent(plantId) + '/commercial-payments'
      );
      if (current === generation.current) setOrders(data.orders);
    } catch {
      if (current === generation.current) setError('Payment records unavailable. Verify your permission and authenticator, then retry.');
    } finally {
      if (current === generation.current) setBusy(false);
    }
  };

  return <section aria-label="Plant commercial payments" style={{marginTop:14,padding:14,border:'1px solid var(--tm-border)',borderRadius:10}}>
    <h3 style={{margin:'0 0 8px'}}>Commercial payments</h3>
    <p style={{fontSize:13,color:'var(--tm-muted)'}}>Plant-specific subscriptions, promotions, invoices, delivery status and reconciled refunds. Read-only financial review; no manual payment approval or refund execution.</p>
    <button type="button" onClick={()=>void load()} disabled={busy} aria-busy={busy}>{busy ? 'Loading…' : 'Load or refresh payments'}</button>
    {error && <p role="alert">{error}</p>}
    {orders !== null && <p role="status">{orders.length === 0 ? 'No commercial payment records.' : orders.length + ' most recent commercial orders.'}</p>}
    {orders?.map(order=><article key={order.id} style={{marginTop:10,padding:12,border:'1px solid var(--tm-border)',borderRadius:8,overflowWrap:'anywhere'}}>
      <strong>{order.sku} · {money(order.amount_minor)}</strong>
      <p style={{fontSize:13,margin:'6px 0'}}>Payment: {order.status} · Invoice: {order.invoice_number ?? 'Not issued'} · Email: {order.email_status ?? 'Not queued'}</p>
      <p style={{fontSize:12,margin:'4px 0'}}>Order: {order.id}</p>
      <p style={{fontSize:12,margin:'4px 0'}}>Created: {date(order.created_at)} · Verified: {date(order.verified_at)}</p>
      {(order.refund_review || order.status === 'REVIEW') && <p role="status" style={{fontWeight:600}}>Financial review required. Reconcile with the provider before taking any action.</p>}
      {order.refunds.map(refund=><div key={refund.id} style={{borderTop:'1px solid var(--tm-border)',paddingTop:8,marginTop:8,fontSize:12}}>
        <strong>Refund · {money(refund.amount_minor)} · {refund.status}</strong>
        <p>Provider reference: {refund.id} · Last checked: {date(refund.last_checked_at)}</p>
      </div>)}
    </article>)}
  </section>;
}
