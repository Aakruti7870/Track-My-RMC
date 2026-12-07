import { useState } from 'react';
import apiClient from './api';
import { parseCsvRows } from './csvRows';

const endpoint = '/api/control-center/plants/onboarding-imports';
const plantFields = ['plant_name', 'address', 'lat', 'lng', 'confirm_location', 'owner_name', 'email', 'mobile', 'city', 'state', 'pincode', 'reason'];
const staffFields = ['plant_id', 'email', 'full_name', 'role', 'reason'];

type Result = {
  id: string;
  status: 'PREVIEWED' | 'COMPLETED' | 'CANCELLED';
  rows: {row: number; status: 'READY' | 'REJECTED' | 'COMMITTED'; message?: string}[];
};
type Upload = { rows: Record<string, string | boolean | number | null>[] };

function downloadTemplate(kind: 'plant' | 'staff') {
  const fields = kind === 'plant' ? plantFields : staffFields;
  const url = URL.createObjectURL(new Blob([fields.join(',') + '\r\n'], {type: 'text/csv;charset=utf-8'}));
  const link = document.createElement('a');
  link.href = url;
  link.download = kind + '-onboarding-template.csv';
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function prepareUpload(raw: string): Upload {
  const [headers, ...records] = parseCsvRows(raw);
  if (!headers || !records.length || records.length > 20) {
    throw new Error('Include the template header and 1–20 rows.');
  }
  const kind = headers.join(',') === plantFields.join(',') ? 'plant'
    : headers.join(',') === staffFields.join(',') ? 'staff' : '';
  if (!kind) throw new Error('Keep the column names and order from one of the templates.');
  return {rows: records.map((record, index) => {
    if (record.length !== headers.length) throw new Error('Invalid column count on row ' + (index + 2) + '.');
    const row: Upload['rows'][number] = {kind, ...Object.fromEntries(headers.map((header, i) => [header, record[i]]))};
    if (kind === 'plant') {
      row.lat = record[2] ? Number(record[2]) : null;
      row.lng = record[3] ? Number(record[3]) : null;
      row.confirm_location = record[4].toLowerCase() === 'true';
    }
    return row;
  })};
}

export function BulkOnboarding() {
  const [file, setFile] = useState<File>();
  const [upload, setUpload] = useState<Upload>();
  const [result, setResult] = useState<Result>();
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const ready = result?.rows.filter(row => row.status === 'READY').length ?? 0;

  async function submit(mode: 'preview' | 'commit' | 'refresh' | 'cancel') {
    if (busy || !file) return;
    setBusy(true);
    setError('');
    try {
      if (mode === 'preview') {
        if (file.size > 32768) throw new Error('Choose a CSV file up to 32 KiB.');
        const data = prepareUpload(await file.text());
        const response = await apiClient.post<Result>(endpoint, data);
        setUpload(data);
        setResult(response.data);
        setConfirmed(false);
      } else if (mode === 'commit' && upload && result && confirmed) {
        const response = await apiClient.post<Result>(endpoint + '/' + result.id, upload);
        setResult(response.data);
        setConfirmed(false);
      } else if (mode === 'cancel' && result?.status === 'PREVIEWED') {
        const response = await apiClient.post<Result>(endpoint + '/' + result.id + '/cancel');
        setResult(response.data);
        setConfirmed(false);
      } else if (mode === 'refresh' && result) {
        setResult((await apiClient.get<Result>(endpoint + '/' + result.id)).data);
      }
    } catch (err) {
      const failure = err as {message?: string; response?: {data?: {message?: string}}};
      setError(failure.response?.data?.message || failure.message || 'The import could not be processed.');
    } finally {
      setBusy(false);
    }
  }

  return <details className="tm-surface">
    <summary>Bulk onboarding</summary>
    <p>Upload up to 20 manually located plants with their owners, or 20 staff invitations for existing plants.</p>
    <p>Use a confirmed location for each plant. Staff imports require a registered plant ID and a dedicated staff role.</p>
    <div className="tm-workspace-actions">
      <button type="button" onClick={() => downloadTemplate('plant')}>Plant and owner template</button>
      <button type="button" onClick={() => downloadTemplate('staff')}>Staff invitation template</button>
    </div>
    <label>Onboarding CSV <input type="file" accept=".csv,text/csv" disabled={busy}
      onChange={event => {setFile(event.target.files?.[0]); setUpload(undefined); setResult(undefined); setConfirmed(false); setError('');}} /></label>
    <button type="button" disabled={busy || !file} onClick={() => void submit('preview')}>Preview import</button>
    {busy && <p role="status">Processing import…</p>}
    {error && <p role="alert">{error}</p>}
    {result && <div>
      <p role="status">{result.status === 'PREVIEWED' ? ready + ' rows ready for approval' : result.status === 'CANCELLED' ? 'Import cancelled' : 'Import completed'}</p>
      <ul>{result.rows.map(row => <li key={row.row}>Row {row.row} · {row.status.toLowerCase()}{row.message && ' · ' + row.message}</li>)}</ul>
      {result.status === 'PREVIEWED' && ready > 0 && <>
        <label><input type="checkbox" checked={confirmed} onChange={event => setConfirmed(event.target.checked)} /> I authorize onboarding for the ready rows.</label>
        <button type="button" disabled={busy || !confirmed} onClick={() => void submit('commit')}>Commit ready rows</button>
      </>}
      {result.status === 'PREVIEWED' && <button type="button" disabled={busy}
        onClick={() => void submit('cancel')}>Cancel preview</button>}
      <button type="button" disabled={busy} onClick={() => void submit('refresh')}>Refresh status</button>
    </div>}
  </details>;
}
