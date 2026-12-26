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
type Preflight = 'provider_unavailable' | 'token_unverified' | 'grant_unverified' | 'phone_unverified' | 'verified';
type TestStatus = { enabled: boolean; diagnostics_enabled: boolean; configured: boolean };
const preflightLabels: Record<Preflight, string> = {
  provider_unavailable: 'Meta could not return a verifiable response. Check the dedicated app credentials or provider availability.',
  token_unverified: 'The token is invalid, expired, or does not match TrackMyRMC Connect.',
  grant_unverified: 'Exclusive permission for the dedicated test account is unverified. Both WhatsApp permissions must be limited to that account. Resolve this with Meta before enabling test actions.',
  phone_unverified: 'Meta did not verify exactly the dedicated test phone on a complete account result.',
  verified: 'Dedicated test app, exact account permissions and single test phone verified. This is not delivery or App Review approval.',
};

export function MetaConnectReviewTest() {
  const [enabled, setEnabled] = useState(false);
  const [configured, setConfigured] = useState(false);
  const [diagnosticsEnabled, setDiagnosticsEnabled] = useState(false);
  const [preflight, setPreflight] = useState<Preflight | null>(null);
  const [checking, setChecking] = useState(false);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [result, setResult] = useState<Result | null>(null);
  const [receipt, setReceipt] = useState<Receipt | null>(null);
  const [receiptBusy, setReceiptBusy] = useState(false);

  const refresh = useCallback(async () => {
    setLoading(true);
    setError('');
    setPreflight(null);
    try {
      const { data } = await apiClient.get<TestStatus>(base);
      setEnabled(data.enabled === true);
      setConfigured(data.configured === true);
      setDiagnosticsEnabled(data.diagnostics_enabled === true);
    } catch {
      setEnabled(false);
      setConfigured(false);
      setDiagnosticsEnabled(false);
      setError('Could not verify test console status.');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => { void refresh(); }, [refresh]);

  async function checkAuthorization() {
    if (!diagnosticsEnabled || checking || busy || loading || receiptBusy) return;
    setChecking(true);
    setError('');
    setPreflight(null);
    try {
      const { data } = await apiClient.post<{ status: Preflight }>(base + '/preflight', {});
      if (!Object.prototype.hasOwnProperty.call(preflightLabels, data.status)) {
        throw new Error('Unrecognized authorization result');
      }
      setPreflight(data.status);
    } catch {
      setError('Could not verify Meta authorization. Complete authenticator verification if prompted, then wait at least 60 seconds before retrying.');
    } finally {
      setChecking(false);
    }
  }

  const locked = loading || busy || receiptBusy || checking;
  const canExecute = enabled && preflight === 'verified' && !locked;

  async function execute(action: Action) {
    if (!canExecute) return;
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
      setPreflight(null);
      setError('Test action did not return a verified result. Check Meta and wait at least 60 seconds before retrying.');
    } finally {
      setBusy(false);
    }
  }

  async function refreshReceipt() {
    const attempt = result?.attempt_id;
    if (!enabled || !attempt || locked) return;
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

  return <section className="tm-clean-panel" aria-label="Meta App Review test console">
    <h3>App Review test account (global)</h3>
    <p>Dedicated Connect test account only. No selected-plant or platform OTP activity.</p>
    <p role="status">{loading ? 'Checking test configuration…' : configured ? 'Dedicated test configuration present.' : 'Dedicated test configuration unavailable.'}</p>
    <p>Test actions: {enabled ? 'Configured; authorization required' : 'Disabled'} · Client messaging: Disabled</p>
    <div className="tm-workspace-actions">
      <button className="tm-workspace-button" type="button" disabled={locked} onClick={() => void refresh()}>Refresh test status</button>
      <button className="tm-workspace-button" type="button" disabled={!diagnosticsEnabled || locked} onClick={() => void checkAuthorization()}>{checking ? 'Checking Meta…' : 'Verify Meta authorization'}</button>
    </div>
    {!loading && !diagnosticsEnabled && <p>Read-only Meta checks are disabled or not configured in this environment.</p>}
    {preflight && <p className={preflight === 'verified' ? 'tm-feedback tm-feedback-success' : 'tm-feedback tm-feedback-error'} role="status">{preflightLabels[preflight]}</p>}
    <div className="tm-workspace-actions">
      <button className="tm-workspace-button" type="button" disabled={!canExecute} onClick={() => void execute('send_test')}>Send test WhatsApp message</button>
      <button className="tm-workspace-button" type="button" disabled={!canExecute} onClick={() => void execute('create_template')}>Create demo order template</button>
    </div>
    {error && <p className="tm-feedback tm-feedback-error" role="alert">{error}</p>}
    {result && <div role="status">
      <p>Meta status: {result.status}</p>
      {result.message_id && <p>Message ID: {result.message_id}. Confirm arrival on the test device; API acceptance is not proof of delivery.</p>}
      {result.attempt_id && <button className="tm-workspace-button" type="button" disabled={!enabled || locked} onClick={() => void refreshReceipt()}>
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
