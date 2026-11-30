import React, { useCallback, useEffect, useState } from 'react';
import apiClient from './api';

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

function err(value: unknown): string {
  return value && typeof value === 'object' && 'message' in value && typeof value.message === 'string'
    ? value.message
    : 'Unable to load WhatsApp inbox.';
}

function time(value: string) {
  const d = new Date(value);
  return Number.isFinite(d.getTime()) ? d.toLocaleString() : 'Timestamp unavailable';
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
  kind,
  alt,
  filename,
}: {
  mediaId: string;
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
    void apiClient
      .get('/api/control-center/whatsapp/media/' + encodeURIComponent(mediaId), {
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
  }, [mediaId]);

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

function MessageContent({ msg }: { msg: ChatMessage }) {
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
  const [threads, setThreads] = useState<Chat[]>([]);
  const [selected, setSelected] = useState('');
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [windowOpen, setWindowOpen] = useState(false);
  const [repliesEnabled, setRepliesEnabled] = useState(false);
  const [draft, setDraft] = useState('');
  const [code, setCode] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');

  // "Send Template to Reopen" state when the 24-hour customer service window expires
  const [templates, setTemplates] = useState<ApprovedTemplate[]>([]);
  const [templatesLoaded, setTemplatesLoaded] = useState(false);
  const [reopenTemplateName, setReopenTemplateName] = useState('');
  const [reopenLanguage, setReopenLanguage] = useState('en');
  const [reopenParam1, setReopenParam1] = useState('');

  const refresh = useCallback(async () => {
    try {
      const [list, stats] = await Promise.all([
        apiClient.get('/api/control-center/whatsapp/chats'),
        apiClient.get('/api/control-center/whatsapp/stats'),
      ]);
      setThreads(Array.isArray(list.data?.threads) ? list.data.threads : []);
      onUnreadChange?.(Number(stats.data?.counts?.unread || 0));
      setRepliesEnabled(stats.data?.replies_enabled === true);
      setError('');
    } catch (e) {
      setError(err(e));
    }
  }, [onUnreadChange]);

  const loadApprovedTemplates = useCallback(async () => {
    if (templatesLoaded) return;
    try {
      const res = await apiClient.get('/api/control-center/whatsapp/templates');
      const list = Array.isArray(res.data?.templates) ? (res.data.templates as ApprovedTemplate[]) : [];
      setTemplates(list);
      if (list.length > 0 && !reopenTemplateName) {
        setReopenTemplateName(list[0].name);
        setReopenLanguage(list[0].language || 'en');
      }
    } catch {
      setTemplates([]);
    } finally {
      setTemplatesLoaded(true);
    }
  }, [templatesLoaded, reopenTemplateName]);

  const openChat = useCallback(
    async (phone: string) => {
      setBusy(true);
      setError('');
      setSelected(phone);
      setDraft('');
      setCode('');
      try {
        const response = await apiClient.get(
          '/api/control-center/whatsapp/chats/' + encodeURIComponent(phone),
        );
        setMessages(Array.isArray(response.data?.messages) ? response.data.messages : []);
        const isOpen = response.data?.within_customer_service_window === true;
        setWindowOpen(isOpen);
        if (!isOpen && response.data?.replies_enabled === true) {
          void loadApprovedTemplates();
        }
        await apiClient.post(
          '/api/control-center/whatsapp/chats/' + encodeURIComponent(phone) + '/read',
        );
        await refresh();
      } catch (e) {
        setError(err(e));
        setMessages([]);
      } finally {
        setBusy(false);
      }
    },
    [refresh, loadApprovedTemplates],
  );

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => {
      void refresh();
    }, 20000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  async function sendReply(e: React.FormEvent) {
    e.preventDefault();
    if (
      !selected ||
      !windowOpen ||
      !repliesEnabled ||
      draft.trim().length < 1 ||
      draft.trim().length > 1000 ||
      !/^[0-9]{6}$/.test(code.trim())
    ) {
      return;
    }
    if (
      !window.confirm(
        'Send this one-to-one support reply from the approved TrackMyRMC WhatsApp number?',
      )
    ) {
      return;
    }
    setBusy(true);
    setError('');
    setNotice('');
    const requestId = crypto.randomUUID();
    try {
      await apiClient.post('/api/control-center/step-up', { code: code.trim() });
      setCode('');
      const result = await apiClient.post(
        '/api/control-center/whatsapp/chats/' + encodeURIComponent(selected) + '/reply',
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
      setCode('');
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
      !reopenTemplateName.trim() ||
      !/^[0-9]{6}$/.test(code.trim())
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
      await apiClient.post('/api/control-center/step-up', { code: code.trim() });
      setCode('');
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
      setCode('');
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-label="WhatsApp Chats" style={{ ...panel, marginTop: 16 }} id="whatsapp-chats">
      <h2 style={{ fontSize: 19, margin: '0 0 6px' }}>WhatsApp Chats — Customer Inbox</h2>
      <p style={{ fontSize: 12, color: 'var(--tm-muted)' }}>
        Verified inbound Meta messages with full media, location, reaction, and interactive support.
        Message content remains private to approved Central Admin operators.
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
        <strong style={{ fontSize: 13 }}>{threads.length} recent conversations</strong>
        <button
          type="button"
          onClick={() => void refresh()}
          style={{ ...button, background: 'var(--tm-raised)', color: 'var(--tm-text)' }}
        >
          Refresh chats
        </button>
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
          style={{ ...panel, maxHeight: 550, overflowY: 'auto', background: 'var(--tm-raised)' }}
        >
          {threads.map((chat) => (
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
              <strong>+{chat.phone}</strong>
              {Number(chat.unread) > 0 && (
                <span style={{ float: 'right', color: 'var(--tm-success-text)' }}>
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
          ))}
          {!threads.length && (
            <p style={{ color: 'var(--tm-muted)' }}>No incoming WhatsApp conversations recorded.</p>
          )}
        </div>
        <div
          style={{ ...panel, minHeight: 330, background: 'var(--tm-raised)' }}
          aria-label="WhatsApp conversation detail"
        >
          {!selected ? (
            <p>Select a conversation to view customer messages.</p>
          ) : (
            <>
              <h3 style={{ fontSize: 16, marginTop: 0 }}>Conversation with +{selected}</h3>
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
                    <MessageContent msg={m} />
                    <small style={{ fontSize: 10, color: 'var(--tm-muted)', display: 'block', marginTop: 4 }}>
                      {time(m.at)} · {m.direction === 'OUT' ? m.status : 'Received'}
                    </small>
                  </div>
                ))}
                {!messages.length && <p>No messages loaded for this conversation.</p>}
              </div>

              {repliesEnabled && windowOpen ? (
                <form onSubmit={(e) => void sendReply(e)} style={{ marginTop: 16, display: 'grid', gap: 8 }}>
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
                  <label htmlFor="whatsapp-reply-mfa">Fresh authenticator code</label>
                  <input
                    id="whatsapp-reply-mfa"
                    style={field}
                    value={code}
                    onChange={(e) => setCode(e.target.value)}
                    maxLength={6}
                    pattern="[0-9]{6}"
                    type="password"
                    inputMode="numeric"
                    disabled={busy}
                  />
                  <button
                    type="submit"
                    style={button}
                    disabled={busy || !draft.trim() || code.length !== 6}
                  >
                    Send WhatsApp reply
                  </button>
                </form>
              ) : repliesEnabled && !windowOpen ? (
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
                  <strong style={{ fontSize: 14, color: 'var(--tm-warning-text)' }}>
                    24-hour customer service window expired — Send Template to Reopen
                  </strong>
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
                  <label htmlFor="whatsapp-reopen-mfa" style={{ fontSize: 12 }}>
                    Fresh authenticator code
                  </label>
                  <input
                    id="whatsapp-reopen-mfa"
                    style={field}
                    value={code}
                    onChange={(e) => setCode(e.target.value)}
                    maxLength={6}
                    pattern="[0-9]{6}"
                    type="password"
                    inputMode="numeric"
                    disabled={busy}
                  />
                  <button
                    type="submit"
                    style={button}
                    disabled={busy || !reopenTemplateName.trim() || code.length !== 6}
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
