import { useCallback, useEffect, useState } from 'react';
import apiClient from './api';

type Action = 'send_test' | 'create_template';
type Result = {
  action: Action;
  status: string;
  message_id?: string;
  attempt_id?: string;
  template_id?: string;
  template_name?: string;
  template_readback_verified?: boolean;
  template_readback_status?: string | null;
};
type Receipt = {
  attempt_id: string;
  message_id: string;
  signed_statuses: string[];
  delivery_verified: boolean;
};
const base = '/api/meta/connect/admin/review-test';

export function MetaConnectReviewTest() {
  const [enabled, setEnabled] = useState(false);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [result, setResult] = useState<Result | null>(null);
  const [receipt, setReceipt] = useState<Receipt | null>(null);
  const [receiptBusy, setReceiptBusy] = useState(false);

  const refresh = useCallback(async () => {
    setLoading(true);
    setError('');
    try {
      const { data } = await apiClient.get<{ enabled: boolean }>(base);
      setEnabled(data.enabled);
    } catch {
      setEnabled(false);
      setError('Could not verify test console status.');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => { void refresh(); }, [refresh]);

  async function execute(action: Action) {
    if (!enabled || busy || loading || receiptBusy) return;
    const question = action === 'send_test'
      ? 'Send one hello_world message to the preconfigured, opted-in test recipient?'
      : 'Submit the fixed demo order-confirmation template to the dedicated Meta test account?';
    if (!window.confirm(question)) return;
    setBusy(true);
    setError('');
    setResult(null);
    setReceipt(null);
    try {
      const { data } = await apiClient.post<Result>(base + '/execute', { action, confirmed: true });
      setResult(data);
    } catch {
      setError('Test action did not return a verified result. Check Meta and wait at least 60 seconds before retrying.');
    } finally {
      setBusy(false);
    }
  }

  async function refreshReceipt() {
    const attempt = result?.attempt_id;
    if (!enabled || !attempt || receiptBusy || busy || loading) return;
    setReceiptBusy(true);
    setError('');
    try {
      const { data } = await apiClient.get<Receipt>(base + '/receipt/' + encodeURIComponent(attempt));
      if (data.attempt_id !== attempt || data.message_id !== result?.message_id) {
        throw new Error('Mismatched receipt');
      }
      setReceipt(data);
    } catch {
      setReceipt(null);
      setError('Could not verify the signed test-message receipt.');
    } finally {
      setReceiptBusy(false);
    }
  }

  return <section aria-label="Meta App Review test console">
    <h4>App Review test account (global)</h4>
    <p>This is the dedicated TrackMyRMC Connect test account, not the selected plant or the existing OTP account.</p>
    <p>Test sending is {loading ? 'checking…' : enabled ? 'configured' : 'disabled'}. Client messaging remains disabled.</p>
    <button type="button" disabled={loading || busy || receiptBusy} onClick={() => void refresh()}>Refresh test status</button>
    <button type="button" disabled={!enabled || loading || busy || receiptBusy} onClick={() => void execute('send_test')}>Send test WhatsApp message</button>
    <button type="button" disabled={!enabled || loading || busy || receiptBusy} onClick={() => void execute('create_template')}>Create demo order template</button>
    {error && <p role="alert">{error}</p>}
    {result && <div role="status">
      <p>Meta status: {result.status}</p>
      {result.message_id && <p>Message ID: {result.message_id}. Confirm arrival on the test device; API acceptance is not proof of delivery.</p>}
      {result.attempt_id && <button type="button" disabled={!enabled || loading || busy || receiptBusy} onClick={() => void refreshReceipt()}>
        {receiptBusy ? 'Checking receipt…' : 'Check signed delivery receipt'}
      </button>}
      {receipt && <p>Signed Meta receipt: {receipt.signed_statuses.length ? receipt.signed_statuses.join(', ') : 'none yet'}.
        {receipt.delivery_verified ? ' Delivery confirmed by a signed status for this test message.' : ' Delivery not verified.'}
      </p>}
      {result.template_id && <div>
        <p>Template: {result.template_name} · ID {result.template_id}. Submission is not approval.</p>
        {result.template_readback_verified
          ? <p>Exact template found in the dedicated test account. Observed template status: {result.template_readback_status}. This does not verify App Review approval.</p>
          : <p>Template read-back unverified. Check the dedicated Meta dashboard before retrying creation.</p>}
      </div>}
    </div>}
  </section>;
}
