-- Extend only the isolated review cooldown; neither flag is enabled by this migration.
ALTER TABLE meta_connect_review_attempts
    DROP CONSTRAINT meta_connect_review_attempts_action_check,
    ADD CONSTRAINT meta_connect_review_attempts_action_check
        CHECK (action IN ('send_test', 'create_template', 'preflight'));
