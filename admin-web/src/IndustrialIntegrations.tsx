import { useCallback, useEffect, useState } from 'react';
import apiClient from './api';
import { IndustrialDevices } from './IndustrialDevices';

type Category = { category: string; name: string; status: string | null; revision: number | null };
type Action = 'approve' | 'suspend';

export function IndustrialIntegrations({ plantId }: { plantId: string }) {
  const [open, setOpen] = useState(false);
  const [rows, setRows] = useState<Category[]>([]);
  const [reason, setReason] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(false);
  const base = '/api/integrations/v1/admin/plants/' + encodeURIComponent(plantId);

  const load = useCallback(async () => {
    setLoading(true);
    setError('');
    try {
      const { data } = await apiClient.get<{ categories: Category[] }>(base);
      setRows(data.categories);
    } catch (err) {
      setRows([]);
      setError(err instanceof Error ? err.message : 'Could not load integration requests.');
    } finally {
      setLoading(false);
    }
  }, [base]);

  useEffect(() => { if (open) void load(); }, [open, load]);

  async function review(row: Category, action: Action) {
    if (busy || reason.trim().length < 10) return;
    setBusy(true);
    try {
      await apiClient.post(base + '/' + encodeURIComponent(row.category) + '/review',
        { action, reason: reason.trim(), revision: row.revision });
      setReason('');
      await load();
    } catch (err) {
      setRows([]);
      setError(err instanceof Error ? err.message : 'Review failed. Refresh before retrying.');
    } finally {
      setBusy(false);
    }
  }

  return <section aria-label="Industrial integrations">
    <button type="button" aria-expanded={open} disabled={busy || loading} onClick={() => setOpen(!open)}>Integrations</button>
    {open && <div>
      <h4>Equipment commissioning</h4>
      {loading && <p role="status">Loading…</p>}
      {error && <p role="alert">{error}</p>}
      <button type="button" disabled={busy || loading} onClick={() => void load()}>Refresh</button>
      {rows.some(row => row.status) && <label>Review reason
        <input value={reason} maxLength={500} disabled={busy} onChange={e => setReason(e.target.value)} />
      </label>}
      <ul>{rows.map(row => <li key={row.category}>
        <strong>{row.name}</strong> · {row.status || 'Setup required'}
        {row.status && <span>
          {row.status !== 'APPROVED' && <button type="button" disabled={loading || busy || reason.trim().length < 10}
            onClick={() => void review(row, 'approve')}>Approve commissioning</button>}
          {row.status !== 'SUSPENDED' && <button type="button" disabled={loading || busy || reason.trim().length < 10}
            onClick={() => void review(row, 'suspend')}>Suspend</button>}
        </span>}
      </li>)}</ul>
      <IndustrialDevices key={plantId} plantId={plantId} />
    </div>}
  </section>;
}
