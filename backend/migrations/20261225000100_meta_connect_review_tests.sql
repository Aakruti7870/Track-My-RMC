-- A persistent global cooldown for the isolated App Review test account only.
CREATE TABLE meta_connect_review_attempts (
    action TEXT PRIMARY KEY CHECK (action IN ('send_test', 'create_template')),
    last_attempt_at TIMESTAMPTZ NOT NULL
);
