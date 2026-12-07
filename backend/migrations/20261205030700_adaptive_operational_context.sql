CREATE FUNCTION adaptive_operational_roles_valid(roles TEXT[], default_role TEXT)
RETURNS BOOLEAN LANGUAGE SQL IMMUTABLE AS $$
    SELECT array_position(roles, NULL) IS NULL
       AND roles <@ ARRAY['dispatcher','operator','supervisor','accountant',
                          'quality_engineer','fleet_manager','store_manager']::TEXT[]
       AND cardinality(roles) = (SELECT COUNT(DISTINCT role) FROM unnest(roles) AS role)
       AND CASE WHEN cardinality(roles) = 0 THEN default_role IS NULL
                ELSE default_role IS NOT NULL AND default_role = ANY(roles)
           END
$$;

ALTER TABLE plant_staff_adaptive_owner_approvals
    ADD COLUMN operational_roles TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN default_operational_role TEXT,
    ADD CONSTRAINT adaptive_approval_operational_roles_valid
        CHECK (adaptive_operational_roles_valid(operational_roles, default_operational_role));

ALTER TABLE plant_staff_adaptive_workspaces
    ADD COLUMN operational_roles TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN default_operational_role TEXT,
    ADD CONSTRAINT adaptive_workspace_operational_roles_valid
        CHECK (adaptive_operational_roles_valid(operational_roles, default_operational_role));

CREATE TABLE plant_staff_adaptive_operational_sessions (
    plant_id UUID NOT NULL,
    user_id UUID NOT NULL,
    session_jti UUID NOT NULL,
    active_role TEXT NOT NULL
        CHECK (active_role IN ('dispatcher','operator','supervisor','accountant',
                              'quality_engineer','fleet_manager','store_manager')),
    PRIMARY KEY (plant_id, user_id),
    FOREIGN KEY (plant_id, user_id)
        REFERENCES plant_staff_adaptive_workspaces (plant_id, user_id) ON DELETE CASCADE
);
