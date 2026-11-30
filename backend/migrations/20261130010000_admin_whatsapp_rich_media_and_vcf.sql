-- Expand admin_whatsapp_messages to store structured media metadata, coordinates,
-- reactions, BSUIDs (2026 WhatsApp usernames), and Click-to-WhatsApp Ad referral IDs
-- so all standard Meta WhatsApp Cloud API message types render cleanly in Admin Chats.
-- Note: Existing rows previously saved only as '[Unsupported WhatsApp message type]'
-- did not retain raw webhook payloads or media IDs and cannot be retroactively recovered.

ALTER TABLE admin_whatsapp_messages
    ADD COLUMN IF NOT EXISTS media_id VARCHAR(128),
    ADD COLUMN IF NOT EXISTS media_mime VARCHAR(128),
    ADD COLUMN IF NOT EXISTS media_filename VARCHAR(255),
    ADD COLUMN IF NOT EXISTS latitude DOUBLE PRECISION,
    ADD COLUMN IF NOT EXISTS longitude DOUBLE PRECISION,
    ADD COLUMN IF NOT EXISTS location_name VARCHAR(255),
    ADD COLUMN IF NOT EXISTS reaction_target_id VARCHAR(200),
    ADD COLUMN IF NOT EXISTS reaction_emoji VARCHAR(32),
    ADD COLUMN IF NOT EXISTS peer_bsuid VARCHAR(128),
    ADD COLUMN IF NOT EXISTS ctwa_clid VARCHAR(128),
    ADD COLUMN IF NOT EXISTS metadata JSONB NOT NULL DEFAULT '{}'::jsonb;

CREATE INDEX IF NOT EXISTS admin_whatsapp_messages_media_idx
    ON admin_whatsapp_messages (media_id)
    WHERE media_id IS NOT NULL;
