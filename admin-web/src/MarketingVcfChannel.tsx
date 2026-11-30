import React, { useMemo, useState } from 'react';
import apiClient from './api';

export type ParsedVcfLead = {
  phone: string;
  name: string;
  organization?: string;
  segment: 'rmc_plant' | 'infra_contractor' | 'general';
};

export type VcfParseSummary = {
  contacts: ParsedVcfLead[];
  totalCards: number;
  duplicatesSkipped: number;
  invalidSkipped: number;
  rmcMatches: number;
};

type SegmentImportFilter = 'all' | 'rmc_plant' | 'infra_contractor';

const panel: React.CSSProperties = {
  background: 'var(--tm-panel)',
  border: '1px solid var(--tm-border)',
  borderRadius: 14,
  padding: 16,
  display: 'grid',
  gap: 12,
};

const field: React.CSSProperties = {
  background: 'var(--tm-raised)',
  color: 'var(--tm-text)',
  border: '1px solid var(--tm-control-outline)',
  borderRadius: 9,
  padding: '10px 12px',
  width: '100%',
  boxSizing: 'border-box',
  fontSize: 14,
};

const button: React.CSSProperties = {
  background: 'var(--tm-orange-action)',
  color: 'var(--tm-on-action)',
  border: 0,
  borderRadius: 9,
  padding: '11px 16px',
  fontWeight: 700,
  cursor: 'pointer',
  fontSize: 14,
};

/** Normalize Indian (+91) mobile numbers and preserve valid international E.164 numbers. */
export function normalizeIndianPhone(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const hasPlus = trimmed.startsWith('+');
  const digits = trimmed.replace(/\D/g, '');
  if (digits.length < 10 || digits.length > 15) return null;

  const stripped = digits.startsWith('00') ? digits.slice(2) : digits;
  if (stripped.length === 10 && /^[6-9]/.test(stripped)) {
    return '+91' + stripped;
  }
  if (stripped.length === 11 && stripped.startsWith('0') && /^[6-9]/.test(stripped.slice(1))) {
    return '+91' + stripped.slice(1);
  }
  if (stripped.length === 12 && stripped.startsWith('91') && /^[6-9]/.test(stripped.slice(2))) {
    return '+91' + stripped.slice(2);
  }
  if ((hasPlus || digits.startsWith('00')) && stripped.length >= 10 && stripped.length <= 15) {
    return '+' + stripped;
  }
  return null;
}

function decodeQuotedPrintableUtf8(input: string): string {
  const cleaned = input.replace(/=\r?\n/g, '');
  const bytes: number[] = [];
  for (let i = 0; i < cleaned.length; i++) {
    if (cleaned[i] === '=' && i + 2 < cleaned.length && /^[0-9A-Fa-f]{2}$/.test(cleaned.slice(i + 1, i + 3))) {
      bytes.push(parseInt(cleaned.slice(i + 1, i + 3), 16));
      i += 2;
    } else {
      bytes.push(cleaned.charCodeAt(i) & 0xff);
    }
  }
  try {
    return new TextDecoder('utf-8').decode(new Uint8Array(bytes)).trim();
  } catch {
    return cleaned.trim();
  }
}

function classifyRmcLead(name: string, org?: string): 'rmc_plant' | 'infra_contractor' | 'general' {
  const hay = `${name} ${org || ''}`.toLowerCase();
  if (/(rmc|concrete|ready\s?mix|batching|transit|mixer|crusher)/.test(hay)) return 'rmc_plant';
  if (/(infra|buildcon|developers|construction|builders|projects)/.test(hay)) return 'infra_contractor';
  return 'general';
}

/** Parse vCard (.vcf) 2.1 / 3.0 / 4.0 with RFC 6350 unfolding, QUOTED-PRINTABLE, +91 normalization & dedup. */
export function parseVcardFile(rawText: string): VcfParseSummary {
  const rawLines = rawText.replace(/\r\n/g, '\n').split('\n');
  const lines: string[] = [];
  for (const line of rawLines) {
    if ((line.startsWith(' ') || line.startsWith('\t')) && lines.length > 0) {
      lines[lines.length - 1] += line.slice(1);
    } else {
      lines.push(line);
    }
  }

  const contacts: ParsedVcfLead[] = [];
  const seen = new Set<string>();
  let inCard = false;
  let totalCards = 0;
  let duplicatesSkipped = 0;
  let invalidSkipped = 0;
  let rmcMatches = 0;

  let fn = '';
  let nFallback = '';
  let org = '';
  let phones: string[] = [];

  for (const line of lines) {
    const upper = line.trim().toUpperCase();
    if (upper === 'BEGIN:VCARD') {
      inCard = true;
      totalCards += 1;
      fn = '';
      nFallback = '';
      org = '';
      phones = [];
      continue;
    }
    if (upper === 'END:VCARD' && inCard) {
      inCard = false;
      const resolvedName = (fn || nFallback || org || 'RMC Contact').slice(0, 120);
      for (const rawTel of phones) {
        const e164 = normalizeIndianPhone(rawTel);
        if (!e164) {
          invalidSkipped += 1;
          continue;
        }
        if (seen.has(e164)) {
          duplicatesSkipped += 1;
          continue;
        }
        seen.add(e164);
        const segment = classifyRmcLead(resolvedName, org || undefined);
        if (segment === 'rmc_plant') rmcMatches += 1;
        contacts.push({
          phone: e164,
          name: org ? `${resolvedName} (${org.slice(0, 48)})` : resolvedName,
          organization: org || undefined,
          segment,
        });
      }
      continue;
    }
    if (!inCard) continue;

    const colon = line.indexOf(':');
    if (colon < 1) continue;
    const propPart = line.slice(0, colon).toUpperCase();
    const valPart = line.slice(colon + 1);
    const propClean = propPart.split('.').pop() || propPart;
    const propKey = propClean.split(';')[0];
    const isQp = propPart.includes('ENCODING=QUOTED-PRINTABLE');
    const value = isQp
      ? decodeQuotedPrintableUtf8(valPart)
      : valPart.replace(/\\,/g, ',').replace(/\\;/g, ';').trim();
    if (!value) continue;

    if (propKey === 'FN') fn = value;
    else if (propKey === 'N') {
      const parts = value
        .split(';')
        .map((p) => p.trim())
        .filter(Boolean);
      nFallback = parts.length >= 2 ? `${parts[1]} ${parts[0]}` : parts[0] || '';
    } else if (propKey === 'ORG') {
      org = value.split(';')[0].trim();
    } else if (propKey === 'TEL') {
      phones.push(value);
    }
  }

  return {
    contacts: contacts.slice(0, 1000),
    totalCards,
    duplicatesSkipped,
    invalidSkipped,
    rmcMatches,
  };
}

export function MarketingVcfChannel({
  onChannelCreated,
}: {
  onChannelCreated?: (channelId: string) => void;
}) {
  const [channelName, setChannelName] = useState('');
  const defaultReason = 'RMC owner outreach channel created from phone vCard export';
  const [summary, setSummary] = useState<VcfParseSummary | null>(null);
  const [segmentFilter, setSegmentFilter] = useState<SegmentImportFilter>('all');
  const [fileName, setFileName] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [showPlaybook, setShowPlaybook] = useState(false);

  const selectedContacts = useMemo(() => {
    if (!summary) return [];
    if (segmentFilter === 'all') return summary.contacts;
    return summary.contacts.filter((c) => c.segment === segmentFilter);
  }, [summary, segmentFilter]);

  const infraCount = useMemo(
    () => (summary ? summary.contacts.filter((c) => c.segment === 'infra_contractor').length : 0),
    [summary],
  );

  async function handleVcfPick(file: File | null) {
    setError('');
    setNotice('');
    setSegmentFilter('all');
    if (!file) {
      setSummary(null);
      setFileName('');
      return;
    }
    const lower = file.name.toLowerCase();
    const text = await file.text();
    let parsed: VcfParseSummary;
    if (lower.endsWith('.vcf') || lower.endsWith('.vcard')) {
      parsed = parseVcardFile(text);
    } else if (lower.endsWith('.csv')) {
      const lines = text.replace(/\r\n/g, '\n').split('\n').filter((l) => l.trim());
      const contacts: ParsedVcfLead[] = [];
      const seen = new Set<string>();
      let duplicatesSkipped = 0;
      let invalidSkipped = 0;
      let rmcMatches = 0;
      for (let i = 0; i < lines.length; i++) {
        const parts = lines[i].split(',').map((s) => s.replace(/^"|"$/g, '').trim());
        if (i === 0 && parts[0]?.toLowerCase() === 'phone') continue;
        const e164 = normalizeIndianPhone(parts[0] || '');
        if (!e164) { invalidSkipped += 1; continue; }
        if (seen.has(e164)) { duplicatesSkipped += 1; continue; }
        seen.add(e164);
        const resolvedName = (parts[1] || 'RMC Contact').slice(0, 120);
        const segment = classifyRmcLead(resolvedName);
        if (segment === 'rmc_plant') rmcMatches += 1;
        contacts.push({ phone: e164, name: resolvedName, segment });
      }
      parsed = { contacts: contacts.slice(0, 1000), totalCards: Math.max(0, lines.length - 1), duplicatesSkipped, invalidSkipped, rmcMatches };
    } else {
      setError('Please select a valid vCard (.vcf) or CSV (.csv) file.');
      return;
    }
    setFileName(file.name);
    setSummary(parsed);
    if (parsed.contacts.length === 0) {
      setError('No valid mobile numbers were found in this .vcf file.');
    }
  }

  async function createAndImport(e: React.FormEvent) {
    e.preventDefault();
    if (!channelName.trim() || channelName.trim().length < 3) {
      setError('Enter a channel name (at least 3 characters).');
      return;
    }
    if (selectedContacts.length === 0) {
      setError('Choose a .vcf file (or filter) containing at least one valid contact.');
      return;
    }
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const created = await apiClient.post('/api/control-center/marketing/segments', {
        name: channelName.trim(),
        reason: defaultReason,
      });
      const segmentId = String(created.data.id);
      await apiClient.post('/api/control-center/marketing/contacts/import', {
        segment_id: segmentId,
        contacts: selectedContacts.map((c) => ({ phone: c.phone, name: c.name })),
        reason: defaultReason,
      });
      setNotice(
        `Channel "${channelName.trim()}" created with ${selectedContacts.length} contacts ready to message (${summary?.duplicatesSkipped || 0} duplicates removed).`,
      );
      setChannelName('');
      setSummary(null);
      setFileName('');
      setSegmentFilter('all');
      onChannelCreated?.(segmentId);
    } catch (e: unknown) {
      const msg =
        e && typeof e === 'object' && 'message' in e && typeof e.message === 'string'
          ? e.message
          : 'Unable to create channel and import vCard contacts.';
      setError(msg);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-label="One-Step Create Channel and vCard Import" style={panel}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 10, flexWrap: 'wrap' }}>
        <div>
          <h3 style={{ margin: 0, fontSize: 17 }}>Step 1 — Create Channel + Import vCard (.vcf)</h3>
          <p style={{ margin: '4px 0 0', fontSize: 12, color: 'var(--tm-muted)' }}>
            Enter a channel name and upload your phone/Google Contacts <code>.vcf</code> file.
            Imported contacts are ready to message immediately; anyone replying <code>STOP</code> is auto-blocked.
          </p>
        </div>
        <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
          <span
            style={{
              fontSize: 11,
              fontWeight: 700,
              padding: '4px 10px',
              borderRadius: 999,
              border: '1px solid var(--tm-border)',
              color: 'var(--tm-success-text)',
            }}
          >
            Private 1-to-1 Cloud API
          </span>
          <span
            style={{
              fontSize: 11,
              fontWeight: 700,
              padding: '4px 10px',
              borderRadius: 999,
              border: '1px solid var(--tm-border)',
              color: 'var(--tm-warning-text)',
            }}
          >
            Auto-Pause Guardrail (&gt;25% Fail)
          </span>
        </div>
      </div>

      <p style={{ margin: 0, fontSize: 12, color: 'var(--tm-muted)' }}>
        Every campaign message is delivered as an individual 1-to-1 WhatsApp Cloud API message per
        contact (never a shared group). If delivery failures exceed 25% after 10 attempts, the
        quality guardrail automatically halts remaining sends to protect your Meta number rating.
      </p>

      {error && (
        <p role="alert" style={{ color: 'var(--tm-error-text)', margin: 0, fontSize: 13 }}>
          {error}
        </p>
      )}
      {notice && (
        <p role="status" style={{ color: 'var(--tm-success-text)', margin: 0, fontSize: 13 }}>
          {notice}
        </p>
      )}

      <form onSubmit={(e) => void createAndImport(e)} style={{ display: 'grid', gap: 10 }}>
        <label style={{ fontSize: 12 }}>
          Channel Name
          <input
            style={{ ...field, marginTop: 4 }}
            value={channelName}
            onChange={(e) => setChannelName(e.target.value)}
            placeholder="e.g. Navi Mumbai & Panvel RMC Plant Owners"
            maxLength={120}
            disabled={busy}
          />
        </label>

        <label style={{ fontSize: 12 }}>
          Upload vCard Contacts (.vcf — max 1,000 unique contacts)
          <input
            aria-label="Channel contact file"
            type="file"
            accept=".vcf,.vcard,text/vcard,text/x-vcard,.csv,text/csv"
            style={{ ...field, marginTop: 4 }}
            onChange={(e) => void handleVcfPick(e.target.files?.[0] || null)}
            disabled={busy}
          />
        </label>

        {summary && (
          <div style={{ display: 'grid', gap: 8 }}>
            <div
              style={{
                display: 'grid',
                gridTemplateColumns: 'repeat(auto-fit, minmax(115px, 1fr))',
                gap: 8,
                padding: 10,
                borderRadius: 10,
                background: 'var(--tm-raised)',
                border: '1px solid var(--tm-border)',
                fontSize: 12,
              }}
            >
              <div>
                <div style={{ color: 'var(--tm-muted)' }}>File</div>
                <strong>{fileName}</strong>
              </div>
              <div>
                <div style={{ color: 'var(--tm-muted)' }}>Selected to Import</div>
                <strong style={{ color: 'var(--tm-success-text)' }}>{selectedContacts.length}</strong>
              </div>
              <div>
                <div style={{ color: 'var(--tm-muted)' }}>RMC Plants</div>
                <strong style={{ color: 'var(--tm-focus)' }}>{summary.rmcMatches}</strong>
              </div>
              <div>
                <div style={{ color: 'var(--tm-muted)' }}>Infra Contractors</div>
                <strong>{infraCount}</strong>
              </div>
              <div>
                <div style={{ color: 'var(--tm-muted)' }}>Duplicates Skipped</div>
                <strong>{summary.duplicatesSkipped}</strong>
              </div>
            </div>

            <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
              {(
                [
                  ['all', `Import All (${summary.contacts.length})`],
                  ['rmc_plant', `RMC Plants Only (${summary.rmcMatches})`],
                  ['infra_contractor', `Infra Contractors Only (${infraCount})`],
                ] as [SegmentImportFilter, string][]
              ).map(([key, label]) => (
                <button
                  key={key}
                  type="button"
                  onClick={() => setSegmentFilter(key)}
                  style={{
                    background:
                      segmentFilter === key ? 'var(--tm-orange-action)' : 'var(--tm-raised)',
                    color: segmentFilter === key ? 'var(--tm-on-action)' : 'var(--tm-text)',
                    border: '1px solid var(--tm-border)',
                    borderRadius: 999,
                    padding: '5px 10px',
                    fontSize: 11,
                    fontWeight: 700,
                    cursor: 'pointer',
                  }}
                >
                  {label}
                </button>
              ))}
            </div>

            {selectedContacts.length > 0 && (
              <div
                style={{
                  padding: 8,
                  borderRadius: 8,
                  background: 'var(--tm-raised)',
                  border: '1px solid var(--tm-border)',
                  fontSize: 11,
                  color: 'var(--tm-muted)',
                }}
              >
                Preview:{' '}
                {selectedContacts
                  .slice(0, 4)
                  .map((c) => `${c.name} (${c.phone})`)
                  .join(' · ')}
                {selectedContacts.length > 4 ? ` … +${selectedContacts.length - 4} more` : ''}
              </div>
            )}
          </div>
        )}

        <button
          type="submit"
          style={button}
          disabled={busy || !channelName.trim() || selectedContacts.length === 0}
        >
          {busy
            ? 'Creating Channel & Importing…'
            : `Create Channel & Import ${selectedContacts.length || ''} Contacts`}
        </button>
      </form>

      <div style={{ borderTop: '1px solid var(--tm-border)', paddingTop: 10 }}>
        <button
          type="button"
          onClick={() => setShowPlaybook((v) => !v)}
          style={{
            background: 'transparent',
            color: 'var(--tm-focus)',
            border: 0,
            padding: 0,
            fontWeight: 700,
            fontSize: 12,
            cursor: 'pointer',
          }}
        >
          {showPlaybook
            ? 'Hide RMC Owner Growth Hook (1-Tap Profit-Leakage Audit)'
            : 'Show RMC Owner Growth Hook (1-Tap Profit-Leakage Audit)'}
        </button>
        {showPlaybook && (
          <div
            style={{
              marginTop: 8,
              padding: 12,
              borderRadius: 10,
              background: 'var(--tm-raised)',
              border: '1px solid var(--tm-border)',
              fontSize: 12,
              lineHeight: 1.55,
            }}
          >
            <strong>High-Conversion Template Hook (Opens Free 24h Reply Window):</strong>
            <p style={{ margin: '6px 0', color: 'var(--tm-muted)' }}>
              Send a short, peer-to-peer Meta Template with 3 quick-reply buttons (<code>1–5 TMs</code>,{' '}
              <code>6–15 TMs</code>, <code>15+ TMs</code>) during RMC owner lull hours (1:30–3:30 PM
              or 8:00–9:15 PM IST). The instant an owner taps their fleet size, Meta opens a{' '}
              <strong>free 24-hour customer service window</strong> for live demo follow-up.
            </p>
            <pre
              style={{
                margin: 0,
                padding: 10,
                borderRadius: 8,
                background: 'var(--tm-panel)',
                whiteSpace: 'pre-wrap',
                fontSize: 12,
              }}
            >
              {`Namaskar {{1}} ji — I run an RMC plant in Panvel and built TrackMyRMC to stop diesel idling, late-pour slump complaints, and manual weighbridge/POD follow-ups.\n\nHow many Transit Mixers do you operate? Tap below to see a 10-min live plant walkthrough:`}
            </pre>
          </div>
        )}
      </div>
    </section>
  );
}
