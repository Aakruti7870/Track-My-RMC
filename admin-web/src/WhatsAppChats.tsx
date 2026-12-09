import React, { useCallback, useEffect, useMemo, useState } from 'react';
import apiClient from './api';

type SenderChoice = 'primary' | 'secondary';

function senderSuffix(sender?: SenderChoice): string {
  return sender ? '?sender=' + sender : '';
}

type Chat = {
  phone: string;
  latest_body: string;
  latest_kind?: string;
  latest_at: string;
  latest_direction: 'IN' | 'OUT';
  unread: number;
  last_inbound?: string;
};

type ChatMessage = {
  id: string;
  direction: 'IN' | 'OUT';
  kind: string;
  body: string;
  status: string;
  at: string;
  media_id?: string | null;
  media_mime?: string | null;
  media_filename?: string | null;
  latitude?: number | null;
  longitude?: number | null;
  location_name?: string | null;
  reaction_target_id?: string | null;
  reaction_emoji?: string | null;
};

type ApprovedTemplate = {
  name: string;
  language: string;
  category: string;
};

type ExtractedOrderLead = {
  grade: string | null;
  quantity_m3: number | null;
  pump_required: boolean | null;
  urgency: string;
  language: string;
  confidence: string;
};

type InboxFilter = 'all' | 'unread' | 'expiring' | 'open' | 'expired';

const WINDOW_MS = 24 * 60 * 60 * 1000;
const EXPIRING_SOON_MS = 3 * 60 * 60 * 1000;

const QUICK_REPLIES = [
  {
    label: 'Ask Fleet Size (TMs)',
    text: 'Namaskar! How many Transit Mixers (TMs) does your RMC plant currently operate? We can show you a quick 10-minute live TrackMyRMC demo.',
  },
  {
    label: 'Share TrackMyRMC App Link',
    text: 'Download TrackMyRMC on Google Play: https://play.google.com/store/apps/details?id=com.trackmyrmc.concreteking — reply here if you would like us to onboard your plant.',
  },
  {
    label: 'Request Plant Onboarding Info',
    text: 'Please share your Plant Name, City/MIDC, and Work Email so our team can start your TrackMyRMC Plant Owner onboarding.',
  },
];

const panel: React.CSSProperties = {
  background: 'var(--tm-panel)',
  border: '1px solid var(--tm-border)',
  borderRadius: 14,
  padding: 12,
};
const field: React.CSSProperties = {
  background: 'var(--tm-raised)',
  color: 'var(--tm-text)',
  border: '1px solid var(--tm-control-outline)',
  borderRadius: 8,
  padding: 10,
  width: '100%',
  boxSizing: 'border-box',
};
const button: React.CSSProperties = {
  background: 'var(--tm-orange-action)',
  color: 'var(--tm-on-action)',
  border: 0,
  borderRadius: 8,
  padding: '10px 14px',
  fontWeight: 700,
  cursor: 'pointer',
};
const chipButton: React.CSSProperties = {
  background: 'var(--tm-panel)',
  color: 'var(--tm-text)',
  border: '1px solid var(--tm-border)',
  borderRadius: 999,
  padding: '5px 10px',
  fontSize: 11,
  fontWeight: 600,
  cursor: 'pointer',
};

function err(value: unknown): string {
  return value && typeof value === 'object' && 'message' in value && typeof value.message === 'string'
    ? value.message
    : 'Unable to load WhatsApp inbox.';
}

function time(value: string) {
  const d = new Date(value);
  return Number.isFinite(d.getTime()) ? d.toLocaleString() : 'Timestamp unavailable';
}

function remainingWindowMs(lastInbound: string | undefined, nowMs: number): number {
  if (!lastInbound) return 0;
  const parsed = Date.parse(lastInbound);
  if (!Number.isFinite(parsed)) return 0;
  return Math.max(0, parsed + WINDOW_MS - nowMs);
}

function formatRemaining(ms: number): string {
  if (ms <= 0) return 'Expired';
  const totalMinutes = Math.ceil(ms / 60000);
  const hours = Math.floor(totalMinutes / 60);
  const mins = totalMinutes % 60;
  if (hours <= 0) return `${mins}m left`;
  return `${hours}h ${mins}m left`;
}

function kindBadge(kind: string): string | null {
  const map: Record<string, string> = {
    image: 'Image',
    video: 'Video',
    audio: 'Audio',
    document: 'Document',
    sticker: 'Sticker',
    location: 'Location',
    contacts: 'Contact',
    reaction: 'Reaction',
    button: 'Button Reply',
    interactive: 'Interactive',
    order: 'Order',
    system: 'System',
    template: 'Template',
    unsupported: 'Unsupported',
  };
  return map[kind] || null;
}

/** Fetches WhatsApp media through apiClient (carrying the Admin Bearer token) and renders via Blob URL. */
function AuthenticatedMedia({
  mediaId,
  sender,
  kind,
  alt,
  filename,
}: {
  mediaId: string;
  sender?: SenderChoice;
  kind: string;
  alt: string;
  filename?: string | null;
}) {
  const [blobUrl, setBlobUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let active = true;
    let createdUrl: string | null = null;
    setFailed(false);
    setBlobUrl(null);
    void apiClient
      .get('/api/control-center/whatsapp/media/' + encodeURIComponent(mediaId) + senderSuffix(sender), {
        responseType: 'blob',
      })
      .then((res) => {
        if (!active) return;
        const blob = res.data instanceof Blob ? res.data : new Blob([res.data]);
        createdUrl = URL.createObjectURL(blob);
        setBlobUrl(createdUrl);
      })
      .catch(() => {
        if (active) setFailed(true);
      });
    return () => {
      active = false;
      if (createdUrl) URL.revokeObjectURL(createdUrl);
    };
  }, [mediaId, sender]);

  if (failed) {
    return (
      <span style={{ fontSize: 11, color: 'var(--tm-muted)' }}>
        Media unavailable (Meta retains inbound media for 7 days)
      </span>
    );
  }
  if (!blobUrl) {
    return <span style={{ fontSize: 11, color: 'var(--tm-muted)' }}>Loading media…</span>;
  }

  if (kind === 'image' || kind === 'sticker') {
    return (
      <a href={blobUrl} target="_blank" rel="noopener noreferrer">
        <img
          src={blobUrl}
          alt={alt || 'WhatsApp image'}
          style={{
            maxWidth: kind === 'sticker' ? 140 : '100%',
            maxHeight: 260,
            borderRadius: 10,
            display: 'block',
            border: '1px solid var(--tm-border)',
          }}
        />
      </a>
    );
  }
  if (kind === 'video') {
    return (
      <video
        controls
        preload="metadata"
        src={blobUrl}
        style={{ maxWidth: '100%', maxHeight: 260, borderRadius: 10 }}
      />
    );
  }
  if (kind === 'audio') {
    return <audio controls preload="metadata" src={blobUrl} style={{ width: '100%', maxWidth: 280 }} />;
  }
  return (
    <a
      href={blobUrl}
      download={filename || 'whatsapp-document'}
      target="_blank"
      rel="noopener noreferrer"
      style={{
        display: 'inline-flex',
        alignItems: 'center',
        gap: 6,
        padding: '7px 10px',
        borderRadius: 8,
        border: '1px solid var(--tm-border)',
        color: 'var(--tm-focus)',
        fontSize: 12,
        fontWeight: 600,
        textDecoration: 'none',
        width: 'fit-content',
      }}
    >
      Open {filename || 'Document'}
    </a>
  );
}

function MessageContent({ msg, sender }: { msg: ChatMessage; sender?: SenderChoice }) {
  const badge = kindBadge(msg.kind);
  const isMediaKind =
    msg.kind === 'image' ||
    msg.kind === 'sticker' ||
    msg.kind === 'video' ||
    msg.kind === 'audio' ||
    msg.kind === 'document';

  return (
    <div style={{ display: 'grid', gap: 6 }}>
      {badge && (
        <span
          style={{
            display: 'inline-block',
            width: 'fit-content',
            fontSize: 10,
            fontWeight: 700,
            textTransform: 'uppercase',
            letterSpacing: 0.6,
            padding: '2px 7px',
            borderRadius: 999,
            border: '1px solid var(--tm-border)',
            color: 'var(--tm-muted)',
          }}
        >
          {badge}
        </span>
      )}

      {msg.media_id && isMediaKind && (
        <AuthenticatedMedia
          mediaId={msg.media_id}
          sender={sender}
          kind={msg.kind}
          alt={msg.body || 'WhatsApp media'}
          filename={msg.media_filename}
        />
      )}

      {msg.kind === 'location' && typeof msg.latitude === 'number' && typeof msg.longitude === 'number' && (
        <a
          href={`https://www.google.com/maps/search/?api=1&query=${encodeURIComponent(
            `${msg.latitude},${msg.longitude}`,
          )}`}
          target="_blank"
          rel="noopener noreferrer"
          style={{ color: 'var(--tm-focus)', fontSize: 12, fontWeight: 600 }}
        >
          View on Google Maps ({msg.latitude.toFixed(5)}, {msg.longitude.toFixed(5)})
        </a>
      )}

      <div style={{ whiteSpace: 'pre-wrap', fontSize: 13 }}>{msg.body}</div>
    </div>
  );
}

export function WhatsAppChats({ onUnreadChange }: { onUnreadChange?: (value: number) => void }) {
  const [dual, setDual] = useState(false);
  const [sender, setSender] = useState<SenderChoice>('primary');
  useEffect(() => {
    let active = true;
    void apiClient.get('/api/control-center/whatsapp/stats')
      .then((res) => {
        if (active) setDual(res.data?.secondary_sender_enabled === true);
      })
      .catch(() => { /* The inbox shows its own authenticated API error. */ });
    return () => { active = false; };
  }, []);
  return (
    <>
      {dual && (
        <label style={{ display: 'block', marginTop: 16, fontSize: 13 }}>
          WhatsApp sender
          <select aria-label="WhatsApp sender" style={{ ...field, marginLeft: 8 }}
            value={sender}
            onChange={(e) => setSender(e.target.value === 'secondary' ? 'secondary' : 'primary')}>
            <option value="primary">Primary — operations</option>
            <option value="secondary">Secondary — CRM</option>
          </select>
        </label>
      )}
      <SenderInbox key={dual ? sender : 'default'} sender={dual ? sender : undefined}
        onUnreadChange={onUnreadChange} />
    </>
  );
}

function SenderInbox({ onUnreadChange, sender }: {
  onUnreadChange?: (value: number) => void;
  sender?: SenderChoice;
}) {
  const [threads, setThreads] = useState<Chat[]>([]);
  const [selected, setSelected] = useState('');
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [senderPhoneId, setSenderPhoneId] = useState('');
  const [windowOpen, setWindowOpen] = useState(false);
  const [repliesEnabled, setRepliesEnabled] = useState(false);
  const [draft, setDraft] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [extractedOrder, setExtractedOrder] = useState<ExtractedOrderLead | null>(null);

  // Inbox priority filtering & search
  const [inboxFilter, setInboxFilter] = useState<InboxFilter>('all');
  const [searchQuery, setSearchQuery] = useState('');
  const [sortByExpiring, setSortByExpiring] = useState(false);

  // "Send Template to Reopen" state when the 24-hour customer service window expires
  const [templates, setTemplates] = useState<ApprovedTemplate[]>([]);
  const [templatesLoaded, setTemplatesLoaded] = useState(false);
  const [reopenTemplateName, setReopenTemplateName] = useState('');
  const [reopenLanguage, setReopenLanguage] = useState('en');
  const [reopenParam1, setReopenParam1] = useState('');

  // Inline one-click consent recorder inside open conversation
  const [showConsentBox, setShowConsentBox] = useState(false);
  const [consentAction, setConsentAction] = useState<'OPTED_IN' | 'OPTED_OUT'>('OPTED_OUT');
  const [consentEvidence, setConsentEvidence] = useState('');
  const [consentReason, setConsentReason] = useState('Verified from WhatsApp customer reply in Admin Inbox');

  useEffect(() => {
    const ticker = window.setInterval(() => setNowMs(Date.now()), 30000);
    return () => window.clearInterval(ticker);
  }, []);

  const refresh = useCallback(async () => {
    try {
      const [list, stats] = await Promise.all([
        apiClient.get('/api/control-center/whatsapp/chats' + senderSuffix(sender)),
        apiClient.get('/api/control-center/whatsapp/stats' + senderSuffix(sender)),
      ]);
      setThreads(Array.isArray(list.data?.threads) ? list.data.threads : []);
      onUnreadChange?.(Number(stats.data?.counts?.unread || 0));
      setRepliesEnabled(stats.data?.replies_enabled === true);
      setError('');
    } catch (e) {
      setError(err(e));
    }
  }, [onUnreadChange, sender]);

  const loadApprovedTemplates = useCallback(
    async (force = false) => {
      if (templatesLoaded && !force) return;
      try {
        const res = await apiClient.get('/api/control-center/whatsapp/templates');
        const list = Array.isArray(res.data?.templates)
          ? (res.data.templates as ApprovedTemplate[])
          : [];
        setTemplates(list);
        if (list.length > 0 && (!reopenTemplateName || force)) {
          setReopenTemplateName(list[0].name);
          setReopenLanguage(list[0].language || 'en');
        }
      } catch {
        setTemplates([]);
      } finally {
        setTemplatesLoaded(true);
      }
    },
    [templatesLoaded, reopenTemplateName],
  );

  const openChat = useCallback(
    async (phone: string) => {
      setBusy(true);
      setError('');
      setSelected(phone);
      setDraft('');
      setSenderPhoneId('');
      setExtractedOrder(null);
      setShowConsentBox(false);
      try {
        const response = await apiClient.get(
          '/api/control-center/whatsapp/chats/' + encodeURIComponent(phone) + senderSuffix(sender),
        );
        const loaded: ChatMessage[] = Array.isArray(response.data?.messages)
          ? response.data.messages
          : [];
        setMessages(loaded);
        setSenderPhoneId(String(response.data?.sender_phone_id || ''));
        setConsentAction('OPTED_OUT');
        setConsentEvidence('');
        const isOpen = response.data?.within_customer_service_window === true;
        setWindowOpen(isOpen);
        if (!sender && !isOpen && response.data?.replies_enabled === true) {
          void loadApprovedTemplates();
        }
        await apiClient.post(
          '/api/control-center/whatsapp/chats/' + encodeURIComponent(phone) + '/read' + senderSuffix(sender),
        );
        await refresh();
      } catch (e) {
        setError(err(e));
        setMessages([]);
      } finally {
        setBusy(false);
      }
    },
    [refresh, loadApprovedTemplates, sender],
  );

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => {
      void refresh();
    }, 20000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const filterCounts = useMemo(() => {
    let unread = 0;
    let expiring = 0;
    let open = 0;
    let expired = 0;
    for (const chat of threads) {
      if (Number(chat.unread) > 0) unread += 1;
      const rem = remainingWindowMs(chat.last_inbound, nowMs);
      if (rem > 0) {
        open += 1;
        if (rem <= EXPIRING_SOON_MS) expiring += 1;
      } else {
        expired += 1;
      }
    }
    return { all: threads.length, unread, expiring, open, expired };
  }, [threads, nowMs]);

  const visibleThreads = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    const filtered = threads.filter((chat) => {
      const rem = remainingWindowMs(chat.last_inbound, nowMs);
      if (inboxFilter === 'unread' && Number(chat.unread) <= 0) return false;
      if (inboxFilter === 'expiring' && !(rem > 0 && rem <= EXPIRING_SOON_MS)) return false;
      if (inboxFilter === 'open' && rem <= 0) return false;
      if (inboxFilter === 'expired' && rem > 0) return false;
      if (q && !chat.phone.toLowerCase().includes(q) && !chat.latest_body.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });
    if (!sortByExpiring) return filtered;
    return [...filtered].sort((a, b) => {
      const ra = remainingWindowMs(a.last_inbound, nowMs);
      const rb = remainingWindowMs(b.last_inbound, nowMs);
      const ka = ra > 0 ? ra : Number.MAX_SAFE_INTEGER;
      const kb = rb > 0 ? rb : Number.MAX_SAFE_INTEGER;
      return ka - kb;
    });
  }, [threads, inboxFilter, searchQuery, sortByExpiring, nowMs]);

  const selectedThread = useMemo(
    () => threads.find((t) => t.phone === selected) || null,
    [threads, selected],
  );
  const selectedRemainingMs = remainingWindowMs(selectedThread?.last_inbound, nowMs);

  const selectedTemplateObj = useMemo(
    () => templates.find((t) => t.name === reopenTemplateName) || null,
    [templates, reopenTemplateName],
  );
  const hasInboundMessage = useMemo(
    () => messages.some((m) => m.direction === 'IN'),
    [messages],
  );

  async function extractRmcOrderLead() {
    const inboundText = messages
      .filter((m) => m.direction === 'IN' && m.body.trim())
      .slice(-5)
      .map((m) => m.body.trim())
      .join(' ');
    if (!inboundText) {
      setError('No inbound customer text available in this thread to extract an RMC order.');
      return;
    }
    setBusy(true);
    setError('');
    try {
      const res = await apiClient.post('/api/control-center/whatsapp/ai/extract-order', {
        text: inboundText.slice(0, 2000),
      });
      setExtractedOrder(res.data as ExtractedOrderLead);
    } catch (e) {
      setError(err(e));
    } finally {
      setBusy(false);
    }
  }

  async function generateSmartDraft() {
    const inboundList = messages
      .filter((m) => m.direction === 'IN' && m.body.trim())
      .slice(-5)
      .map((m) => m.body.trim());
    setBusy(true);
    setError('');
    try {
      const res = await apiClient.post('/api/control-center/whatsapp/ai/draft-reply', {
        messages: inboundList,
        customer_phone: selected || undefined,
      });
      if (typeof res.data?.draft === 'string') {
        setDraft(res.data.draft);
        setNotice(
          `Drafted ${String(res.data?.intent || 'ASSIST')} reply (${String(res.data?.language || 'en').toUpperCase()}) — review and send.`,
        );
      }
    } catch (e) {
      setError(err(e));
    } finally {
      setBusy(false);
    }
  }

  async function copyLeadBrief() {
    if (!selected) return;
    const inbound = messages
      .filter((m) => m.direction === 'IN')
      .slice(-3)
      .map((m) => `- [${time(m.at)}] ${m.body}`)
      .join('\n');
    const brief = [
      `TrackMyRMC Plant / Quote Lead`,
      `WhatsApp: +${selected}`,
      `24h Window: ${formatRemaining(selectedRemainingMs)}`,
      inbound ? `Recent Customer Messages:\n${inbound}` : 'Recent Customer Messages: (none)',
    ].join('\n');
    try {
      await navigator.clipboard.writeText(brief);
      setNotice('Copied Plant Onboarding / Lead Brief for +' + selected + ' to clipboard.');
    } catch {
      setNotice('Lead summary ready for +' + selected + ' (clipboard permission unavailable).');
    }
  }

  async function submitInlineConsent(e: React.FormEvent) {
    e.preventDefault();
    if (!selected) return;
    if (consentAction === 'OPTED_IN' && (!hasInboundMessage || !senderPhoneId)) {
      setError('Explicit WhatsApp opt-in requires at least one verified inbound customer message.');
      return;
    }
    if (consentAction === 'OPTED_IN' && !window.confirm(
      'Confirm the recipient explicitly agreed to marketing from this exact sender. An ordinary reply is not consent.',
    )) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await apiClient.post('/api/control-center/marketing/contacts/consent', {
        phone: '+' + selected.replace(/^\+/, ''),
        status: consentAction,
        sender: sender || 'primary',
        expected_sender_phone_id: senderPhoneId || undefined,
        source: consentAction === 'OPTED_IN' ? 'whatsapp_explicit_opt_in' : 'customer_opt_out',
        evidence: consentEvidence.trim(),
        reason: consentReason.trim(),
      });
      setNotice(
        consentAction === 'OPTED_IN'
          ? `Recorded marketing opt-in for +${selected} on the ${sender || 'primary'} sender.`
          : `Recorded OPTED_OUT for +${selected}; future marketing sends blocked.`,
      );
      setShowConsentBox(false);
    } catch (e) {
      setError(err(e));
    } finally {
      setBusy(false);
    }
  }

  async function sendReply(e: React.FormEvent) {
    e.preventDefault();
    if (
      !selected ||
      !windowOpen ||
      !repliesEnabled ||
      draft.trim().length < 1 ||
      draft.trim().length > 1000
    ) {
      return;
    }
    if (
      !window.confirm(
        `Send this one-to-one support reply from the ${sender || 'configured'} TrackMyRMC WhatsApp number?`,
      )
    ) {
      return;
    }
    setBusy(true);
    setError('');
    setNotice('');
    const requestId = crypto.randomUUID();
    try {
      const result = await apiClient.post(
        '/api/control-center/whatsapp/chats/' + encodeURIComponent(selected) + '/reply' + senderSuffix(sender),
        { message: draft.trim(), request_id: requestId },
      );
      if (result.data?.status === 'accepted') {
        setNotice('Reply accepted by Meta; delivery confirmation pending.');
      } else {
        setNotice(
          'Provider outcome: ' +
            String(result.data?.status || 'unknown') +
            '. Do not retry without checking status.',
        );
      }
      setDraft('');
      await openChat(selected);
    } catch (e) {
      setError(err(e));
    } finally {
      setBusy(false);
    }
  }

  async function sendReopenTemplate(e: React.FormEvent) {
    e.preventDefault();
    if (
      !selected ||
      windowOpen ||
      !repliesEnabled ||
      sender ||
      !reopenTemplateName.trim()
    ) {
      return;
    }
    if (
      !window.confirm(
        `Send approved template "${reopenTemplateName.trim()}" to +${selected} to reopen the 24-hour chat window?`,
      )
    ) {
      return;
    }
    setBusy(true);
    setError('');
    setNotice('');
    const requestId = crypto.randomUUID();
    try {
      const bodyParams = reopenParam1.trim() ? [reopenParam1.trim()] : [];
      const result = await apiClient.post(
        '/api/control-center/whatsapp/chats/' + encodeURIComponent(selected) + '/reopen-template',
        {
          template_name: reopenTemplateName.trim(),
          language_code: reopenLanguage.trim() || 'en',
          body_params: bodyParams,
          request_id: requestId,
        },
      );
      if (result.data?.status === 'accepted') {
        setNotice(
          'Template accepted by Meta. Once the customer replies, a fresh 24-hour free-form chat window opens automatically.',
        );
      } else {
        setNotice('Template provider outcome: ' + String(result.data?.status || 'unknown'));
      }
      setReopenParam1('');
      await openChat(selected);
    } catch (e) {
      setError(err(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-label="WhatsApp Chats" style={{ ...panel, marginTop: 16 }} id="whatsapp-chats">
      <h2 style={{ fontSize: 19, margin: '0 0 6px' }}>WhatsApp Chats — Customer Inbox</h2>
      <p style={{ fontSize: 12, color: 'var(--tm-muted)' }}>
        Live 24-hour countdown timers, rich media viewer, one-click consent recording, EN/MR/HI
        order extraction, AI reply drafting, and approved Meta template reopening.
      </p>
      <div
        style={{
          display: 'flex',
          justifyContent: 'space-between',
          alignItems: 'center',
          gap: 10,
          flexWrap: 'wrap',
        }}
      >
        <strong style={{ fontSize: 13 }}>
          {visibleThreads.length} of {threads.length} conversations
        </strong>
        <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', alignItems: 'center' }}>
          <button
            type="button"
            onClick={() => setSortByExpiring((v) => !v)}
            style={{
              ...chipButton,
              background: sortByExpiring ? 'var(--tm-selected-surface)' : 'var(--tm-raised)',
              color: sortByExpiring ? 'var(--tm-selected-ink)' : 'var(--tm-text)',
            }}
          >
            {sortByExpiring ? 'Sorted: Expiring Soonest' : 'Sort: Expiring Soonest'}
          </button>
          <button
            type="button"
            onClick={() => void refresh()}
            style={{ ...button, background: 'var(--tm-raised)', color: 'var(--tm-text)' }}
          >
            Refresh chats
          </button>
        </div>
      </div>

      {/* Priority Inbox Filter Pills & Search */}
      <div
        style={{
          display: 'flex',
          gap: 6,
          flexWrap: 'wrap',
          alignItems: 'center',
          marginTop: 10,
        }}
      >
        {(
          [
            ['all', `All (${filterCounts.all})`],
            ['unread', `Unread (${filterCounts.unread})`],
            ['expiring', `Expiring <3h (${filterCounts.expiring})`],
            ['open', `Open 24h (${filterCounts.open})`],
            ['expired', `Expired (${filterCounts.expired})`],
          ] as [InboxFilter, string][]
        ).map(([key, label]) => (
          <button
            key={key}
            type="button"
            onClick={() => setInboxFilter(key)}
            style={{
              ...chipButton,
              background: inboxFilter === key ? 'var(--tm-orange-action)' : 'var(--tm-raised)',
              color: inboxFilter === key ? 'var(--tm-on-action)' : 'var(--tm-text)',
            }}
          >
            {label}
          </button>
        ))}
        <input
          type="search"
          aria-label="Search phone or message"
          placeholder="Search phone or message…"
          value={searchQuery}
          onChange={(e) => setSearchQuery(e.target.value)}
          style={{ ...field, maxWidth: 220, padding: '6px 10px', fontSize: 12 }}
        />
      </div>

      {error && (
        <p role="alert" style={{ color: 'var(--tm-error-text)' }}>
          {error}
        </p>
      )}
      {notice && (
        <p role="status" style={{ color: 'var(--tm-success-text)' }}>
          {notice}
        </p>
      )}
      <div
        style={{
          display: 'grid',
          gridTemplateColumns: 'repeat(auto-fit,minmax(min(100%,260px),1fr))',
          gap: 12,
          marginTop: 12,
        }}
      >
        <div
          aria-label="WhatsApp conversations"
          style={{ ...panel, maxHeight: 580, overflowY: 'auto', background: 'var(--tm-raised)' }}
        >
          {visibleThreads.map((chat) => {
            const rem = remainingWindowMs(chat.last_inbound, nowMs);
            const isExpiring = rem > 0 && rem <= EXPIRING_SOON_MS;
            return (
              <button
                type="button"
                key={chat.phone}
                onClick={() => void openChat(chat.phone)}
                aria-label={'Open WhatsApp chat ' + chat.phone}
                style={{
                  display: 'block',
                  width: '100%',
                  marginBottom: 8,
                  padding: 12,
                  textAlign: 'left',
                  cursor: 'pointer',
                  color: 'var(--tm-text)',
                  background:
                    chat.phone === selected ? 'var(--tm-selected-surface)' : 'var(--tm-raised)',
                  border: '1px solid var(--tm-border)',
                  borderRadius: 10,
                }}
              >
                <div style={{ display: 'flex', justifyContent: 'space-between', gap: 6, flexWrap: 'wrap' }}>
                  <strong>+{chat.phone}</strong>
                  <span
                    style={{
                      fontSize: 10,
                      fontWeight: 700,
                      padding: '2px 7px',
                      borderRadius: 999,
                      border: '1px solid var(--tm-border)',
                      color:
                        rem <= 0
                          ? 'var(--tm-muted)'
                          : isExpiring
                            ? 'var(--tm-warning-text)'
                            : 'var(--tm-success-text)',
                    }}
                  >
                    {rem <= 0 ? 'Expired' : formatRemaining(rem)}
                  </span>
                </div>
                {Number(chat.unread) > 0 && (
                  <span style={{ fontSize: 11, color: 'var(--tm-success-text)', fontWeight: 700 }}>
                    ● {chat.unread} new
                  </span>
                )}
                <div
                  style={{
                    fontSize: 12,
                    marginTop: 5,
                    overflowWrap: 'anywhere',
                    color: 'var(--tm-muted)',
                  }}
                >
                  {chat.latest_body}
                </div>
                <small style={{ color: 'var(--tm-muted)' }}>{time(chat.latest_at)}</small>
              </button>
            );
          })}
          {!threads.length ? (
            <p style={{ color: 'var(--tm-muted)' }}>No incoming WhatsApp conversations recorded.</p>
          ) : !visibleThreads.length ? (
            <p style={{ color: 'var(--tm-muted)' }}>No matching WhatsApp conversations found.</p>
          ) : null}
        </div>
        <div
          style={{ ...panel, minHeight: 330, background: 'var(--tm-raised)' }}
          aria-label="WhatsApp conversation detail"
        >
          {!selected ? (
            <p>Select a conversation to view customer messages.</p>
          ) : (
            <>
              <div
                style={{
                  display: 'flex',
                  justifyContent: 'space-between',
                  alignItems: 'center',
                  gap: 8,
                  flexWrap: 'wrap',
                  marginBottom: 8,
                }}
              >
                <div>
                  <h3 style={{ fontSize: 16, margin: 0 }}>Conversation with +{selected}</h3>
                  <small
                    style={{
                      color:
                        selectedRemainingMs <= 0
                          ? 'var(--tm-muted)'
                          : selectedRemainingMs <= EXPIRING_SOON_MS
                            ? 'var(--tm-warning-text)'
                            : 'var(--tm-success-text)',
                      fontWeight: 700,
                    }}
                  >
                    {selectedRemainingMs <= 0
                      ? '24h window closed — use an approved template to reopen'
                      : `24h window open · ${formatRemaining(selectedRemainingMs)}`}
                  </small>
                </div>
                <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
                  <button
                    type="button"
                    style={chipButton}
                    onClick={() => {
                      setConsentAction('OPTED_OUT');
                      setConsentEvidence('');
                      setShowConsentBox((v) => !v);
                    }}
                  >
                    Record Opt-In / Opt-Out
                  </button>
                  <button
                    type="button"
                    style={chipButton}
                    disabled={busy || !hasInboundMessage}
                    onClick={() => void extractRmcOrderLead()}
                  >
                    Extract RMC Order
                  </button>
                  <button type="button" style={chipButton} onClick={() => void copyLeadBrief()}>
                    Copy Lead Brief
                  </button>
                </div>
              </div>

              {extractedOrder && (
                <div
                  style={{
                    marginBottom: 10,
                    padding: 10,
                    borderRadius: 10,
                    border: '1px solid var(--tm-border)',
                    background: 'var(--tm-panel)',
                    fontSize: 12,
                    display: 'flex',
                    gap: 12,
                    flexWrap: 'wrap',
                    alignItems: 'center',
                  }}
                >
                  <strong>Extracted RMC Lead ({extractedOrder.confidence})</strong>
                  <span>Grade: <strong>{extractedOrder.grade || 'Not detected'}</strong></span>
                  <span>Qty: <strong>{extractedOrder.quantity_m3 ? `${extractedOrder.quantity_m3} m³` : 'Not detected'}</strong></span>
                  <span>
                    Pump:{' '}
                    <strong>
                      {extractedOrder.pump_required === true
                        ? 'Required'
                        : extractedOrder.pump_required === false
                          ? 'No pump'
                          : 'Unspecified'}
                    </strong>
                  </span>
                  <span>Timing: <strong>{extractedOrder.urgency}</strong></span>
                  <span>Lang: <strong>{extractedOrder.language.toUpperCase()}</strong></span>
                </div>
              )}

              {showConsentBox && (
                <form
                  onSubmit={(e) => void submitInlineConsent(e)}
                  style={{
                    marginBottom: 10,
                    padding: 10,
                    borderRadius: 10,
                    border: '1px solid var(--tm-border)',
                    background: 'var(--tm-panel)',
                    display: 'grid',
                    gap: 8,
                  }}
                >
                  <p style={{ margin: 0, fontSize: 12 }}>
                    Record explicit permission for marketing from the {sender || 'primary'} WhatsApp sender (ID {senderPhoneId || 'unavailable'}).
                    An ordinary customer reply is not marketing consent. Opt-out applies to every sender.
                  </p>
                  <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
                    <button
                      type="button"
                      disabled={!hasInboundMessage}
                      onClick={() => setConsentAction('OPTED_IN')}
                      style={{
                        ...chipButton,
                        opacity: hasInboundMessage ? 1 : 0.5,
                        cursor: hasInboundMessage ? 'pointer' : 'not-allowed',
                        background:
                          consentAction === 'OPTED_IN'
                            ? 'var(--tm-selected-surface)'
                            : 'var(--tm-raised)',
                      }}
                    >
                      OPTED_IN (Explicit Sender Consent)
                    </button>
                    <button
                      type="button"
                      onClick={() => setConsentAction('OPTED_OUT')}
                      style={{
                        ...chipButton,
                        background:
                          consentAction === 'OPTED_OUT'
                            ? 'var(--tm-selected-surface)'
                            : 'var(--tm-raised)',
                      }}
                    >
                      OPTED_OUT (Stop Marketing)
                    </button>
                  </div>
                  <label style={{ fontSize: 11 }}>
                    Consent / Opt-Out Evidence (min 12 chars; quote explicit permission for this sender)
                    <input
                      style={{ ...field, marginTop: 3, fontSize: 12 }}
                      value={consentEvidence}
                      onChange={(e) => setConsentEvidence(e.target.value)}
                      minLength={12}
                      maxLength={500}
                      disabled={busy}
                    />
                  </label>
                  <div style={{ display: 'grid', gridTemplateColumns: '2fr 1fr', gap: 8 }}>
                    <label style={{ fontSize: 11 }}>
                      Audit Reason
                      <input
                        style={{ ...field, marginTop: 3, fontSize: 12 }}
                        value={consentReason}
                        onChange={(e) => setConsentReason(e.target.value)}
                        minLength={10}
                        maxLength={500}
                        disabled={busy}
                      />
                    </label>

                  </div>
                  {!hasInboundMessage && (
                    <p style={{ margin: 0, fontSize: 11, color: 'var(--tm-warning-text)' }}>
                      No inbound customer message in this thread yet. Explicit WhatsApp OPTED_IN is
                      disabled; you may still record OPTED_OUT with manual evidence.
                    </p>
                  )}
                  <button
                    type="submit"
                    style={button}
                    disabled={
                      busy ||
                      (consentAction === 'OPTED_IN' && !hasInboundMessage) ||
                      consentEvidence.trim().length < 12 ||
                      consentReason.trim().length < 10
                    }
                  >
                    Save {consentAction} Status
                  </button>
                </form>
              )}

              <div
                role="log"
                aria-label="WhatsApp messages"
                style={{ maxHeight: 380, overflowY: 'auto', display: 'grid', gap: 9, padding: 9 }}
              >
                {messages.map((m) => (
                  <div
                    key={m.id}
                    style={{
                      justifySelf: m.direction === 'OUT' ? 'end' : 'start',
                      maxWidth: '87%',
                      padding: '9px 12px',
                      borderRadius: 12,
                      color: 'var(--tm-text)',
                      background:
                        m.direction === 'OUT' ? 'var(--tm-selected-surface)' : 'var(--tm-panel)',
                      border: '1px solid var(--tm-border)',
                      overflowWrap: 'anywhere',
                    }}
                  >
                    <MessageContent msg={m} sender={sender} />
                    <small style={{ fontSize: 10, color: 'var(--tm-muted)', display: 'block', marginTop: 4 }}>
                      {time(m.at)} · {m.direction === 'OUT' ? m.status : 'Received'}
                    </small>
                  </div>
                ))}
                {!messages.length && <p>No messages loaded for this conversation.</p>}
              </div>

              {repliesEnabled && windowOpen ? (
                <form onSubmit={(e) => void sendReply(e)} style={{ marginTop: 16, display: 'grid', gap: 8 }}>
                  <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
                    <button
                      type="button"
                      style={{
                        ...chipButton,
                        background: 'var(--tm-selected-surface)',
                        color: 'var(--tm-selected-ink)',
                      }}
                      onClick={() => void generateSmartDraft()}
                      disabled={busy}
                    >
                      Draft Smart Reply (EN/MR/HI)
                    </button>
                    {QUICK_REPLIES.map((preset) => (
                      <button
                        key={preset.label}
                        type="button"
                        style={chipButton}
                        onClick={() => setDraft(preset.text)}
                        disabled={busy}
                      >
                        + {preset.label}
                      </button>
                    ))}
                  </div>
                  <label htmlFor="whatsapp-reply">Manual support reply (maximum 1,000 characters)</label>
                  <textarea
                    id="whatsapp-reply"
                    style={field}
                    value={draft}
                    onChange={(e) => setDraft(e.target.value)}
                    maxLength={1000}
                    rows={3}
                    disabled={busy}
                    autoComplete="off"
                  />
                  <button
                    type="submit"
                    style={button}
                    disabled={busy || !draft.trim()}
                  >
                    Send WhatsApp reply
                  </button>
                </form>
              ) : repliesEnabled && !windowOpen && !sender ? (
                <form
                  onSubmit={(e) => void sendReopenTemplate(e)}
                  style={{
                    marginTop: 16,
                    padding: 12,
                    borderRadius: 10,
                    border: '1px solid var(--tm-border)',
                    background: 'var(--tm-panel)',
                    display: 'grid',
                    gap: 8,
                  }}
                >
                  <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
                    <strong style={{ fontSize: 14, color: 'var(--tm-warning-text)' }}>
                      24-hour customer service window expired — Send Template to Reopen
                    </strong>
                    <button
                      type="button"
                      style={chipButton}
                      onClick={() => void loadApprovedTemplates(true)}
                      disabled={busy}
                    >
                      Refresh Templates
                    </button>
                  </div>
                  <p style={{ fontSize: 12, color: 'var(--tm-muted)', margin: 0 }}>
                    Meta enforces a 24-hour window for free-form Cloud API replies. Send an approved
                    template below; as soon as the customer replies, a fresh 24-hour window opens.
                  </p>
                  {templates.length > 0 ? (
                    <label style={{ fontSize: 12 }}>
                      Approved Meta Template
                      <select
                        aria-label="Approved Meta Template"
                        style={{ ...field, marginTop: 4 }}
                        value={reopenTemplateName}
                        onChange={(e) => {
                          const picked = templates.find((t) => t.name === e.target.value);
                          setReopenTemplateName(e.target.value);
                          if (picked?.language) setReopenLanguage(picked.language);
                        }}
                        disabled={busy}
                      >
                        {templates.map((t) => (
                          <option key={`${t.name}-${t.language}`} value={t.name}>
                            {t.name} ({t.language} · {t.category})
                          </option>
                        ))}
                      </select>
                    </label>
                  ) : (
                    <label style={{ fontSize: 12 }}>
                      Approved Template Name
                      <input
                        style={{ ...field, marginTop: 4 }}
                        value={reopenTemplateName}
                        onChange={(e) => setReopenTemplateName(e.target.value)}
                        placeholder="e.g. rmc_followup_reopen_v1"
                        disabled={busy}
                      />
                    </label>
                  )}
                  <div style={{ display: 'grid', gridTemplateColumns: '1fr 2fr', gap: 8 }}>
                    <label style={{ fontSize: 12 }}>
                      Language
                      <input
                        style={{ ...field, marginTop: 4 }}
                        value={reopenLanguage}
                        onChange={(e) => setReopenLanguage(e.target.value)}
                        placeholder="en / mr / hi"
                        disabled={busy}
                      />
                    </label>
                    <label style={{ fontSize: 12 }}>
                      Body Variable {'{{1}}'} (optional)
                      <input
                        style={{ ...field, marginTop: 4 }}
                        value={reopenParam1}
                        onChange={(e) => setReopenParam1(e.target.value)}
                        placeholder="Contact or plant name"
                        disabled={busy}
                      />
                    </label>
                  </div>

                  {reopenTemplateName.trim() && (
                    <div
                      style={{
                        padding: 10,
                        borderRadius: 10,
                        background: 'var(--tm-raised)',
                        border: '1px dashed var(--tm-border)',
                        fontSize: 12,
                      }}
                    >
                      <div style={{ fontSize: 10, fontWeight: 700, color: 'var(--tm-muted)', textTransform: 'uppercase' }}>
                        Live Send Preview · {selectedTemplateObj?.category || 'TEMPLATE'} ({reopenLanguage || 'en'})
                      </div>
                      <div style={{ marginTop: 4 }}>
                        Sending <strong>{reopenTemplateName.trim()}</strong> to <strong>+{selected}</strong>
                        {reopenParam1.trim() ? ` with {{1}} = "${reopenParam1.trim()}"` : ' (no body variables)'}.
                      </div>
                    </div>
                  )}

                  <button
                    type="submit"
                    style={button}
                    disabled={busy || !reopenTemplateName.trim()}
                  >
                    Send Template to Reopen
                  </button>
                </form>
              ) : (
                <p style={{ fontSize: 12, color: 'var(--tm-warning-text)', marginTop: 14 }}>
                  Live operator replies are disabled until provider acceptance.
                </p>
              )}
            </>
          )}
        </div>
      </div>
    </section>
  );
}
