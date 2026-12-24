import { useCallback, useEffect, useState } from 'react';
import apiClient from './api';

type Action = 'send_test' | 'create_template';
type Result = {
  action: Action;
  status: string;
  message_id?: string;
  template_id?: string;
  template_name?: string;
};
const base = '/api/meta/connect/admin/review-test';

export function MetaConnectReviewTest() {
  const [enabled, setEnabled] = useState(false);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [result, setResult] = useState<Result | null>(null);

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
    if (!enabled || busy || loading) return;
    const question = action === 'send_test'
      ? 'Send one hello_world message to the preconfigured, opted-in test recipient?'
      : 'Submit the fixed demo order-confirmation template to the dedicated Meta test account?';
    if (!window.confirm(question)) return;
    setBusy(true);
    setError('');
    setResult(null);
    try {
      const { data } = await apiClient.post<Result>(base + '/execute', { action, confirmed: true });
      setResult(data);
    } catch {
      setError('Test action did not return a verified result. Check Meta and wait at least 60 seconds before retrying.');
    } finally {
      setBusy(false);
    }
  }

  return <section aria-label="Meta App Review test console">
    <h4>App Review test account (global)</h4>
    <p>This is the dedicated TrackMyRMC Connect test account, not the selected plant or the existing OTP account.</p>
    <p>Test sending is {loading ? 'checking…' : enabled ? 'configured' : 'disabled'}. Client messaging remains disabled.</p>
    <button type="button" disabled={loading || busy} onClick={() => void refresh()}>Refresh test status</button>
    <button type="button" disabled={!enabled || loading || busy} onClick={() => void execute('send_test')}>Send test WhatsApp message</button>
    <button type="button" disabled={!enabled || loading || busy} onClick={() => void execute('create_template')}>Create demo order template</button>
    {error && <p role="alert">{error}</p>}
    {result && <div role="status">
      <p>Meta status: {result.status}</p>
      {result.message_id && <p>Message ID: {result.message_id}. Confirm arrival on the test device; API acceptance is not proof of delivery.</p>}
      {result.template_id && <p>Template: {result.template_name} · ID {result.template_id}. Submission is not approval.</p>}
    </div>}
  </section>;
}
