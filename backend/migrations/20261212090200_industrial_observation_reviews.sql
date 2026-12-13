-- Owner review is an attestation for analysis, not independent metrology certification.
CREATE TABLE industrial_observation_reviews (
    device_id uuid NOT NULL,
    event_id uuid NOT NULL,
    reviewer_id uuid NOT NULL REFERENCES users(id),
    outcome text NOT NULL CHECK (outcome IN ('ACCEPTED_FOR_ANALYSIS','REJECTED')),
    evidence_reference text NOT NULL CHECK (length(btrim(evidence_reference)) BETWEEN 5 AND 150),
    reason text NOT NULL CHECK (length(btrim(reason)) BETWEEN 10 AND 500),
    reviewed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY(device_id,event_id),
    FOREIGN KEY(device_id,event_id) REFERENCES industrial_observations(device_id,event_id)
);
CREATE TRIGGER industrial_observation_review_guard BEFORE UPDATE OR DELETE ON industrial_observation_reviews
    FOR EACH ROW EXECUTE FUNCTION industrial_observation_immutable();
