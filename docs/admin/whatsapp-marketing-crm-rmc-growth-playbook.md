# TrackMyRMC Admin WhatsApp CRM & RMC Owner Growth Playbook

## What This PR Ships

1. **Full Inbound WhatsApp Message Support (`admin_whatsapp.rs`, `WhatsAppChats.tsx`, Migration `20261130010000`)**
   - Parses and stores all standard Meta WhatsApp Cloud API inbound message types: `text`, `image`, `document`, `audio` (voice notes & audio files), `video`, `sticker`, `location` (coordinates + Google Maps link), `contacts`, `reaction` (including removals), `button`, `interactive` (`button_reply`, `list_reply`, `nfm_reply` for WhatsApp Flows), `order`, `system`, and `unsupported`.
   - Adds an HTTPS-only, Meta-CDN-allowlisted `media_proxy` handler (`admin_whatsapp::media_proxy`) so Admin operators can preview images, play audio/video, and open PDFs via Meta's [Media API](https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/media) (note: Meta retains inbound media IDs for 7 days and temporary download URLs expire in 5 minutes).
   - **Historical Note:** Previous rows saved only as `[Unsupported WhatsApp message type]` did not persist raw webhook JSON or media IDs in `admin_whatsapp_messages` and cannot be retroactively recovered; all new inbound events now preserve structured metadata.

2. **24-Hour Customer Service Window + "Send Template to Reopen" (`admin_whatsapp.rs`, `WhatsAppChats.tsx`)**
   - Meta enforces the [24-hour customer service window](https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/send-messages) server-side. When a chat expires, `WhatsAppChats.tsx` now displays an inline **"Send Template to Reopen"** picker backed by `admin_whatsapp::list_approved_templates` and `admin_whatsapp::reopen_template` ([Template fundamentals](https://developers.facebook.com/documentation/business-messaging/whatsapp/templates/overview)).
   - As soon as the customer replies to the approved template, Meta automatically opens a fresh 24-hour free-form chat window.

3. **One-Step Create Channel + vCard (`.vcf`) Import (`MarketingVcfChannel.tsx` + shared Rust `parse_vcard_contacts`)**
   - Clean WhatsApp-style Create Channel + `.vcf` uploader that parses vCard 2.1/3.0/4.0 (`FN`, `N`, `ORG`, `TEL`, RFC 6350 folded lines, `QUOTED-PRINTABLE` UTF-8 Marathi/Hindi names), normalizes Indian `+91` numbers, deduplicates automatically, and tags RMC Plant vs. Infra Contractor contacts.
   - Uses **Private 1-to-1 Cloud API delivery** (`recipient_type: "individual"`) — never a shared WhatsApp group.

## Wiring Remaining Routes (2-Minute Follow-Up)

Mount the 3 new `admin_whatsapp` handlers in `backend/src/routes/mod.rs` alongside the existing WhatsApp routes:

```rust
.route(
    "/api/control-center/whatsapp/media/:media_id",
    get(admin_whatsapp::media_proxy),
)
.route(
    "/api/control-center/whatsapp/templates",
    get(admin_whatsapp::list_approved_templates),
)
.route(
    "/api/control-center/whatsapp/chats/:phone/reopen-template",
    post(admin_whatsapp::reopen_template),
)
```

And render `<MarketingVcfChannel onChannelCreated={(id) => { setMarketingSegment(id); void loadMarketing(); }} />` inside the Marketing CRM section of `admin-web/src/main.tsx`.

## High-ROI Marketing Strategy for Indian RMC Business Owners

1. **The "1-Tap Plant Leakage Audit" Hook (Opens a Free 24-Hour Window):**
   - Instead of sending a generic software brochure, send a peer-to-peer Meta Template (English / Marathi / Hindi) from a fellow Panvel RMC plant operator with 3 Quick Reply buttons: **`1–5 TMs`**, **`6–15 TMs`**, **`15+ TMs`**.
   - One tap immediately opens Meta's **free 24-hour customer service window**, letting you reply with a tailored diesel/idle-time/POD walkthrough and a 10-minute live plant demo link at ₹0 extra template cost.
2. **Click-to-WhatsApp Ads (72-Hour Free Messaging Window):**
   - Target RMC plant owners and infra directors in Maharashtra/Gujarat/Karnataka industrial belts (MIDC, Panvel, Pune, Nashik, Surat) with a 30-second real-plant dispatch video ad clicking directly into WhatsApp. Meta grants a **72-hour free messaging window** on CTWA ad conversations (`ctwa_clid` is now stored by `admin_whatsapp.rs`).
3. **RMC Owner Peak-Attention IST Windows:**
   - Schedule 1-to-1 campaigns between **1:30–3:30 PM IST** (post-morning dispatch lull) or **8:00–9:15 PM IST** (evening review), avoiding 7:00–11:00 AM batching rush.
4. **Zero-Friction Phone-to-CRM Pipeline:**
   - Export contacts from BNI chapters, RMC association meets, and builder/contractor directories as `.vcf` directly from Google Contacts, upload in one step, and prioritize `rmc_plant`-tagged leads first while honoring instant `STOP` opt-outs to keep your Meta Quality Rating Green.
