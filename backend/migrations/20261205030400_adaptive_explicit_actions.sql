-- Existing allocations remain read-only. Only an explicit owner-approved
-- action on the exact activated version can authorize a cross-role operation.
ALTER TABLE plant_staff_adaptive_owner_approvals
    ADD COLUMN actions TEXT[] NOT NULL DEFAULT ARRAY[]::text[],
    ADD CONSTRAINT adaptive_approval_actions_allowed CHECK (
        cardinality(actions) <= 1
        AND array_position(actions, NULL) IS NULL
        AND actions <@ ARRAY['incidents.acknowledge']::text[]
        AND (cardinality(actions) = 0 OR 'incidents' = ANY(modules))
    );

ALTER TABLE plant_staff_adaptive_workspaces
    ADD COLUMN actions TEXT[] NOT NULL DEFAULT ARRAY[]::text[],
    ADD CONSTRAINT adaptive_workspace_actions_allowed CHECK (
        cardinality(actions) <= 1
        AND array_position(actions, NULL) IS NULL
        AND actions <@ ARRAY['incidents.acknowledge']::text[]
        AND (cardinality(actions) = 0 OR 'incidents' = ANY(modules))
    );
