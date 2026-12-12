-- Pilot-only equipment identities and append-only observations. No ERP posting.
CREATE TABLE industrial_devices (
    id uuid PRIMARY KEY,
    plant_id uuid NOT NULL,
    category text NOT NULL,
    commissioning_revision integer NOT NULL CHECK (commissioning_revision > 0),
    model text NOT NULL CHECK (length(btrim(model)) BETWEEN 1 AND 100),
    firmware text NOT NULL CHECK (length(btrim(firmware)) BETWEEN 1 AND 100),
    interface_name text NOT NULL CHECK (length(btrim(interface_name)) BETWEEN 1 AND 100),
    source_mode text NOT NULL CHECK (source_mode IN ('SIMULATED','PILOT')),
    credential_digest bytea NOT NULL CHECK (octet_length(credential_digest)=32),
    created_by uuid NOT NULL REFERENCES users(id),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    FOREIGN KEY (plant_id,category) REFERENCES plant_integration_requests(plant_id,category),
    UNIQUE (id,plant_id),
    CHECK (expires_at>created_at)
);
CREATE INDEX industrial_devices_plant ON industrial_devices(plant_id,category);

CREATE TABLE industrial_observations (
    device_id uuid NOT NULL,
    event_id uuid NOT NULL,
    plant_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('batch','weighbridge','accounting_preview')),
    source_mode text NOT NULL CHECK (source_mode IN ('SIMULATED','PILOT')),
    batch_id uuid REFERENCES production_batches(id),
    observed_at timestamptz NOT NULL,
    received_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    envelope jsonb NOT NULL CHECK (jsonb_typeof(envelope)='object'),
    PRIMARY KEY(device_id,event_id),
    FOREIGN KEY(device_id,plant_id) REFERENCES industrial_devices(id,plant_id),
    CHECK ((batch_id IS NOT NULL) = (kind='batch' AND source_mode='PILOT'))
);
CREATE UNIQUE INDEX industrial_one_pilot_batch ON industrial_observations(batch_id) WHERE batch_id IS NOT NULL;
CREATE INDEX industrial_observations_device_received ON industrial_observations(device_id,received_at DESC);
CREATE INDEX industrial_observations_plant_received ON industrial_observations(plant_id,received_at DESC);

CREATE FUNCTION industrial_observation_immutable() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'Industrial observations are append-only' USING ERRCODE='23514';
END;
$$;
CREATE TRIGGER industrial_observation_guard BEFORE UPDATE OR DELETE ON industrial_observations
    FOR EACH ROW EXECUTE FUNCTION industrial_observation_immutable();
