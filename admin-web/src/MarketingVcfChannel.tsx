import React, { useRef, useState } from 'react';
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
  const trimmed = raw.trim().replace(/^tel:/i, '');
  if (!trimmed || !/^[+0-9 ()-]+$/.test(trimmed)) return null;
  const hasPlus = trimmed.startsWith('+');
  const digits = trimmed.replace(/\D/g, '');
  const explicitInternational = hasPlus || digits.startsWith('00');
  const stripped = digits.startsWith('00') ? digits.slice(2) : digits;
  if (explicitInternational) return /^[1-9][0-9]{7,14}$/.test(stripped) ? '+' + stripped : null;
  if (stripped.length < 10 || stripped.length > 12) return null;
  if (stripped.length === 10 && /^[6-9]/.test(stripped)) {
    return '+91' + stripped;
  }
  if (stripped.length === 11 && stripped.startsWith('0') && /^[6-9]/.test(stripped.slice(1))) {
    return '+91' + stripped.slice(1);
  }
  if (stripped.length === 12 && stripped.startsWith('91') && /^[6-9]/.test(stripped.slice(2))) {
    return '+91' + stripped.slice(2);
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
          name: (org ? `${resolvedName} (${org.slice(0, 48)})` : resolvedName).slice(0, 120),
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
    contacts,
    totalCards,
    duplicatesSkipped,
    invalidSkipped,
    rmcMatches,
  };
}

// Supports quoted fields, escaped quotes, BOM and CRLF.
export function parseContactCsv(raw: string): VcfParseSummary {
  const rows: string[][] = [];
  let row: string[] = [], field = '', quoted = false;
  const input = raw.replace(/^\uFEFF/, '');
  for (let i = 0; i < input.length; i++) {
    const c = input[i];
    if (c === '"') {
      if (quoted && input[i + 1] === '"') { field += '"'; i++; }
      else if (quoted || !field.trim()) quoted = !quoted;
      else throw new Error('Malformed CSV quotes. Export the contacts again.');
    } else if (!quoted && c === ',') { row.push(field.trim()); field = ''; }
    else if (!quoted && (c === '\n' || c === '\r')) {
      if (c === '\r' && input[i + 1] === '\n') i++;
      row.push(field.trim()); if (row.some(Boolean)) rows.push(row); row = []; field = '';
    } else field += c;
  }
  if (quoted) throw new Error('CSV contains an unclosed quoted field.');
  row.push(field.trim()); if (row.some(Boolean)) rows.push(row);
  const headers = (rows[0] || []).map(s => s.toLowerCase().replace(/[^a-z0-9]/g, ''));
  const phoneHeader = headers.findIndex(h => ['phone','phonenumber','mobile','mobilenumber','whatsapp','whatsappnumber','phone1value','telephone','number'].includes(h));
  const nameHeader = headers.findIndex(h => ['name','fullname','contactname','displayname','firstname'].includes(h));
  const first = phoneHeader >= 0 ? 1 : 0;
  if (phoneHeader < 0 && rows.length && !normalizeIndianPhone(rows[0][0] || '')) {
    throw new Error('CSV must include a phone or mobile column.');
  }
  const contacts: ParsedVcfLead[] = [], seen = new Set<string>();
  let duplicatesSkipped = 0, invalidSkipped = 0, rmcMatches = 0;
  for (const fields of rows.slice(first)) {
    const phone = normalizeIndianPhone(fields[phoneHeader >= 0 ? phoneHeader : 0] || '');
    if (!phone) { invalidSkipped++; continue; }
    if (seen.has(phone)) { duplicatesSkipped++; continue; }
    seen.add(phone);
    const name = (fields[phoneHeader >= 0 ? nameHeader : 1] || 'RMC Contact').replace(/[\r\n\t]/g,' ').slice(0,120);
    const segment = classifyRmcLead(name);
    if (segment === 'rmc_plant') rmcMatches++;
    contacts.push({ phone, name, segment });
  }
  return { contacts, totalCards: rows.length-first, duplicatesSkipped, invalidSkipped, rmcMatches };
}

export function MarketingVcfChannel({onChannelCreated}: {onChannelCreated?: (channelId:string)=>void}) {
  const [channelName,setChannelName]=useState('');
  const [summary,setSummary]=useState<VcfParseSummary|null>(null);
  const [busy,setBusy]=useState(false);
  const [reading,setReading]=useState(false);
  const [error,setError]=useState('');
  const [notice,setNotice]=useState('');
  const fileRef=useRef<HTMLInputElement>(null);
  const readVersion=useRef(0);
  async function pick(file:File|null) {
    const version=++readVersion.current;
    setSummary(null);setError('');setNotice('');
    if(!file){setReading(false);return;}
    setReading(true);
    try {
      if(file.size>5*1024*1024)throw new Error('Choose a contact file smaller than 5 MB.');
      const raw=await file.text(), lower=file.name.toLowerCase();
      const result=lower.endsWith('.csv')?parseContactCsv(raw):
        lower.endsWith('.vcf')||lower.endsWith('.vcard')?parseVcardFile(raw):null;
      if(!result)throw new Error('Upload a CSV or VCF contact file.');
      if(version!==readVersion.current)return;
      if(!result.contacts.length)throw new Error('No valid phone numbers found.');
      if(result.contacts.length>1000)throw new Error('Maximum 1,000 unique contacts per channel. Split this file.');
      setSummary(result);
    }catch(e){if(version===readVersion.current)setError(e instanceof Error?e.message:'Unable to read contacts.');}
    finally{if(version===readVersion.current)setReading(false);}
  }
  async function create(e:React.FormEvent) {
    e.preventDefault();
    if(busy||reading||!summary?.contacts.length||channelName.trim().length<3)return;
    setBusy(true);setError('');setNotice('');
    try {
      const {data}=await apiClient.post('/api/control-center/marketing/broadcasts',{
        name:channelName.trim(),contacts:summary.contacts.map(c=>({phone:c.phone,name:c.name})),
        recipient_permission_confirmed:true,
      });
      if(!data.id)throw new Error('Channel creation returned no ID.');
      setNotice('Channel "'+channelName.trim()+'" created. '+data.channel_members+' contacts imported; '+data.ready+' eligible for messaging.');
      setChannelName('');setSummary(null);if(fileRef.current)fileRef.current.value='';
      onChannelCreated?.(String(data.id));
    }catch(e:unknown){
      const message=e&&typeof e==='object'&&'response' in e?(e as {response?:{data?:{message?:string}}}).response?.data?.message:undefined;
      const normalized=e&&typeof e==='object'&&'message' in e?e.message:undefined;
      setError(typeof normalized==='string'?normalized:typeof message==='string'?message:'Unable to create broadcast.');
    }finally{setBusy(false);}
  }
  return <section aria-label="Create broadcast channel" style={panel}>
    <h3 style={{margin:0,fontSize:17}}>Create Broadcast</h3>
    <form onSubmit={e=>void create(e)} style={{display:'grid',gap:12}}>
      <label>1. Channel Name<input required minLength={3} maxLength={100} value={channelName} onChange={e=>setChannelName(e.target.value)} style={field} placeholder="e.g. Panvel RMC owners" disabled={busy}/></label>
      <label>2. Import CSV / VCF<input ref={fileRef} aria-label="Channel contact file" type="file" accept=".csv,text/csv,.vcf,.vcard,text/vcard,text/x-vcard" style={field} onChange={e=>void pick(e.target.files?.[0]||null)} disabled={busy}/></label>
      <p style={{fontSize:12,margin:0,color:'var(--tm-muted)'}}>CSV columns: phone, name. Up to 1,000 unique contacts. By creating a channel you confirm recipients have agreed to receive marketing; STOP opt-outs remain blocked.</p>
      {reading&&<p role="status">Reading contacts…</p>}
      {summary&&<p role="status" style={{margin:0,fontSize:13}}>{summary.contacts.length} valid · {summary.duplicatesSkipped} duplicates · {summary.invalidSkipped} invalid skipped</p>}
      {error&&<p role="alert" style={{margin:0,color:'var(--tm-error-text)'}}>{error}</p>}
      {notice&&<p role="status" style={{margin:0,color:'var(--tm-success-text)'}}>{notice}</p>}
      <button type="submit" style={button} disabled={busy||reading||!summary?.contacts.length||channelName.trim().length<3}>{busy?'Creating broadcast…':'Create Broadcast Channel'}</button>
    </form>
  </section>;
}
