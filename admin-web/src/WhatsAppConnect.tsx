import { useCallback, useEffect, useState } from 'react';
import apiClient from './api';
import { MetaConnectReviewTest } from './MetaConnectReviewTest';

type Status = 'NOT_REQUESTED' | 'REQUESTED' | 'APPROVED' | 'CONNECTED' | 'SUSPENDED' | 'WITHDRAWN' | 'REAUTH_REQUIRED';
type Overview = {
  pilot_enabled: boolean;
  authorization_enabled: boolean;
  messaging_enabled: boolean;
  connection: {
    status: Status;
    revision: number | null;
    waba_id: string | null;
    phone_number_id: string | null;
    token_expires_at: string | null;
  };
};
const labels: Record<Status, string> = {
  NOT_REQUESTED: 'Not requested',
  REQUESTED: 'Awaiting pilot review',
  APPROVED: 'Approved for signup',
  CONNECTED: 'Authorized (messaging disabled)',
  SUSPENDED: 'Suspended',
  WITHDRAWN: 'Withdrawn',
  REAUTH_REQUIRED: 'Authorization expired — new owner request required',
};

export function WhatsAppConnect({ plantId }: { plantId: string }) {
  const [open, setOpen] = useState(false);
  const [data, setData] = useState<Overview | null>(null);
  const [reason, setReason] = useState('');
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const base = '/api/meta/connect/admin/plants/' + encodeURIComponent(plantId);

  const load = useCallback(async () => {
    setLoading(true);
    setError('');
    try {
      const response = await apiClient.get<Overview>(base);
      setData(response.data);
    } catch {
      setData(null);
      setError('Could not load connection. Refresh before taking action.');
    } finally {
      setLoading(false);
    }
  }, [base]);

  useEffect(() => { if (open) void load(); }, [open, load]);

  async function review(action: 'approve' | 'suspend') {
    if (busy || loading || !data?.connection.revision || reason.trim().length < 10) return;
    if (action === 'suspend' && !window.confirm('Suspend the pilot and remove locally stored Meta credentials? This does not revoke Meta-side access.')) return;
    setBusy(true);
    setError('');
    try {
      await apiClient.post(base + '/review', { action, reason: reason.trim(), revision: data.connection.revision });
      setReason('');
      await load();
    } catch {
      setData(null);
      setError('Review was not completed. Refresh before retrying.');
    } finally {
      setBusy(false);
    }
  }

  const status = data?.connection.status;
  const approve = data?.pilot_enabled && status === 'REQUESTED';
  const suspend = status === 'REQUESTED' || status === 'APPROVED' || status === 'CONNECTED';
  return <section aria-label="WhatsApp Connect">
    <button className="tm-workspace-button" type="button" aria-expanded={open} disabled={busy} onClick={() => setOpen(!open)}>WhatsApp Connect</button>
    {open && <div className="tm-clean-action-panel">
      <h4>Independent Tech Provider pilot</h4>
      <p>Plant-owned account · separate from platform OTP. Messaging is disabled.</p>
      <button className="tm-workspace-button" type="button" disabled={busy || loading} onClick={() => void load()}>Refresh</button>
      {loading && <p role="status">Loading connection…</p>}
      {error && <p role="alert">{error}</p>}
      <MetaConnectReviewTest key={plantId} />
      {data && <>
        <p><strong>{labels[data.connection.status]}</strong></p>
        <p>Pilot: {data.pilot_enabled ? 'Enabled' : 'Disabled'} · Authorization API: {data.authorization_enabled ? 'Enabled' : 'Disabled'}</p>
        {data.connection.waba_id && <p>WABA ID: {data.connection.waba_id}</p>}
        {data.connection.phone_number_id && <p>Phone number ID: {data.connection.phone_number_id}</p>}
        {data.connection.token_expires_at && <p>Authorization expiry: {new Date(data.connection.token_expires_at).toLocaleString()}</p>}
        {(approve || suspend) && <label>Review reason
          <input value={reason} maxLength={500} disabled={busy} onChange={e => setReason(e.target.value)} />
        </label>}
        {approve && <button className="tm-workspace-button" type="button" disabled={busy || loading || reason.trim().length < 10}
          onClick={() => void review('approve')}>Approve pilot access</button>}
        {suspend && <button className="tm-workspace-button" type="button" disabled={busy || loading || reason.trim().length < 10}
          onClick={() => void review('suspend')}>Suspend pilot</button>}
      </>}
    </div>}
  </section>;
}
