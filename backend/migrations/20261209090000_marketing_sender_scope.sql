-- Sender cutover must not transfer either consent or an approved campaign.
-- Historical consent evidence and provider receipts are retained.
ALTER TABLE admin_marketing_contacts
    ADD COLUMN consent_sender_phone_id VARCHAR(32)
        CHECK (consent_sender_phone_id ~ '^[0-9]{1,32}$');

ALTER TABLE admin_marketing_campaign_drafts
    ADD COLUMN sender_phone_id VARCHAR(32)
        CHECK (sender_phone_id ~ '^[0-9]{1,32}$'),
    ADD COLUMN sender_waba_id VARCHAR(32)
        CHECK (sender_waba_id ~ '^[0-9]{1,32}$'),
    ADD COLUMN sender_locale VARCHAR(16),
    ADD CONSTRAINT marketing_sender_complete CHECK (
        (sender_phone_id IS NULL AND sender_waba_id IS NULL AND sender_locale IS NULL)
        OR
        (sender_phone_id IS NOT NULL AND sender_waba_id IS NOT NULL
         AND sender_locale IS NOT NULL AND sender_locale ~ '^[A-Za-z_-]{1,16}$')
    );

-- A global STOP, app opt-out or explicit admin opt-out invalidates the
-- sender grant as well. A later opt-in must provide fresh sender evidence.
CREATE FUNCTION clear_marketing_sender_consent() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.consent_status <> 'OPTED_IN' THEN
        NEW.consent_sender_phone_id := NULL;
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER clear_marketing_sender_consent
    BEFORE INSERT OR UPDATE ON admin_marketing_contacts
    FOR EACH ROW EXECUTE FUNCTION clear_marketing_sender_consent();

-- Unknown sender history cannot safely be resumed from any number.
-- Preserve pending/uncertain receipts for review; never retry uncertain rows.
UPDATE admin_marketing_campaign_drafts
    SET status='PAUSED' WHERE status='SENDING' AND sender_phone_id IS NULL;

CREATE INDEX idx_marketing_consent_sender
    ON admin_marketing_contacts(consent_sender_phone_id)
    WHERE consent_status='OPTED_IN';
