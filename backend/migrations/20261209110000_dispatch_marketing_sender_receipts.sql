-- Pin every new dispatch marketing attempt to its actual sender.
-- Do not infer a sender for historical receipts.
ALTER TABLE dispatch_whatsapp_marketing_events
    ADD COLUMN sender_phone_id VARCHAR(32)
        CHECK (sender_phone_id ~ '^[0-9]{1,32}$');
