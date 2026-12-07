ALTER TABLE plant_staff_adaptive_owner_approvals
    DROP CONSTRAINT adaptive_approval_actions_allowed,
    ADD CONSTRAINT adaptive_approval_actions_allowed CHECK (
        cardinality(actions) <= 4 AND array_position(actions, NULL) IS NULL
        AND actions <@ ARRAY['incidents.acknowledge','production.start','production.complete','production.batch']::TEXT[]
        AND (NOT ('incidents.acknowledge' = ANY(actions)) OR 'incidents' = ANY(modules))
        AND (NOT (actions && ARRAY['production.start','production.complete','production.batch']::TEXT[]) OR
             ('production_queue' = ANY(modules) AND 'operator' = ANY(operational_roles)))
    );

ALTER TABLE plant_staff_adaptive_workspaces
    DROP CONSTRAINT adaptive_workspace_actions_allowed,
    ADD CONSTRAINT adaptive_workspace_actions_allowed CHECK (
        cardinality(actions) <= 4 AND array_position(actions, NULL) IS NULL
        AND actions <@ ARRAY['incidents.acknowledge','production.start','production.complete','production.batch']::TEXT[]
        AND (NOT ('incidents.acknowledge' = ANY(actions)) OR 'incidents' = ANY(modules))
        AND (NOT (actions && ARRAY['production.start','production.complete','production.batch']::TEXT[]) OR
             ('production_queue' = ANY(modules) AND 'operator' = ANY(operational_roles)))
    );
