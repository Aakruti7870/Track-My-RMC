import React, { useEffect, useRef, useState } from 'react';
import apiClient from './api';

const items = [
  ['ESSENTIAL_1M', 'Essential Monthly'],
  ['PROFESSIONAL_3M', 'Professional Quarterly'],
  ['BUSINESS_6M', 'Business Plus · 6 months'],
  ['ENTERPRISE_12M', 'Enterprise 360 Annual'],
  ['PROMOTION_7D', 'Promotion · 7 days'],
  ['PROMOTION_15D', 'Promotion · 15 days'],
  ['PROMOTION_30D', 'Promotion · 30 days'],
] as const;

type PriceItem = { sku: string; amount_minor: number };
type Catalog = { catalog_version: number; plans: PriceItem[]; promotions: PriceItem[]; checkout_available: boolean };

function minor(value: string): number | null {
  if (!/^\d{1,7}(\.\d{1,2})?$/.test(value.trim())) return null;
  const [whole, fraction = ''] = value.trim().split('.');
  const result = Number(whole) * 100 + Number(fraction.padEnd(2, '0'));
  return Number.isSafeInteger(result) && result >= 100 && result <= 100000000 ? result : null;
}

export function CommercialCatalog() {
  const [version, setVersion] = useState<number | null>(null);
  const [values, setValues] = useState<string[]>([]);
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState('');
  const [refresh, setRefresh] = useState(0);
  const inFlight = useRef(false);

  useEffect(() => {
    let active = true;
    setVersion(null);
    setValues([]);
    apiClient.get<Catalog>('/api/plant-plans/launch-catalog').then(({ data }) => {
      if (!active) return;
      const prices = items.map(([sku]) => [...data.plans, ...data.promotions].find(p => p.sku === sku)?.amount_minor);
      if (data.checkout_available || !Number.isSafeInteger(data.catalog_version) || prices.some(p => typeof p !== 'number' || !Number.isSafeInteger(p))) {
        throw new Error('Invalid catalog');
      }
      setVersion(data.catalog_version);
      setValues(prices.map(p => ((p ?? 0) / 100).toFixed(2)));
    }).catch(() => { if (active) setMessage('Could not load commercial catalog. Refresh before editing.'); });
    return () => { active = false; };
  }, [refresh]);

  const prices = values.map(minor);
  const valid = version !== null && prices.length === 7 && prices.every(p => p !== null)
    && reason.trim().length >= 10 && reason.trim().length <= 500;
  const publish = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!valid || inFlight.current || version === null) return;
    inFlight.current = true;
    setBusy(true);
    setMessage('');
    try {
      const { data } = await apiClient.post('/api/control-center/commercial-catalog', {
        expected_version: version, prices, reason: reason.trim(),
      });
      setMessage('Published catalog version ' + data.catalog_version + '. Live checkout remains disabled.');
      setReason('');
      setRefresh(n => n + 1);
    } catch {
      setMessage('Publication failed or version changed. Refresh the catalog before retrying.');
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  };
  return <section aria-label="Commercial plan pricing" style={{margin:'14px 0',padding:14,border:'1px solid var(--tm-border)',borderRadius:12}}>
    <h3 style={{margin:'0 0 8px'}}>Commercial pricing</h3>
    <p style={{fontSize:13,color:'var(--tm-muted)'}}>Platform-wide prices, per plant. Published versions are immutable; existing test orders retain their original price. This does not enable live payments.</p>
    {version !== null ? <form onSubmit={publish}>
      <p><strong>Catalog version {version}</strong></p>
      <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,200px),1fr))',gap:10}}>
        {items.map(([sku,label],i) => <label key={sku} style={{display:'grid',gap:4,fontSize:13}}>
          {label} (INR)
          <input value={values[i] ?? ''} inputMode="decimal" maxLength={10} disabled={busy}
            onChange={e => setValues(current => current.map((v,index) => index === i ? e.target.value : v))}
            style={{padding:8,border:'1px solid var(--tm-border)',borderRadius:6,background:'var(--tm-surface)',color:'var(--tm-ink)'}} />
        </label>)}
      </div>
      <label style={{display:'grid',gap:4,marginTop:10,fontSize:13}}>Reason for revision (10–500 characters)
        <textarea value={reason} onChange={e => setReason(e.target.value)} maxLength={500} disabled={busy} rows={2}
          style={{padding:8,border:'1px solid var(--tm-border)',borderRadius:6,background:'var(--tm-surface)',color:'var(--tm-ink)'}} />
      </label>
      <button type="submit" disabled={!valid || busy} style={{marginTop:10,padding:'8px 12px',borderRadius:8}}>
        {busy ? 'Publishing…' : 'Publish price version'}
      </button>
    </form> : <p>Catalog unavailable or loading.</p>}
    <button type="button" disabled={busy} onClick={() => { setMessage(''); setRefresh(n => n + 1); }} style={{marginTop:10,marginRight:8}}>Refresh pricing</button>
    {message ? <p role="status" style={{fontSize:13}}>{message}</p> : null}
  </section>;
}
