export const ROLE_ROUTES = {
  customer: "/customer",
  plant_owner: "/owner",
  owner: "/owner",
  driver: "/driver",
  admin: "/plant-admin",
  dispatcher: "/dispatcher",
  operator: "/operator",
  supervisor: "/supervisor",
  accountant: "/accountant",
  quality_engineer: "/quality_engineer",
  fleet_manager: "/fleet_manager",
  store_manager: "/store_manager",
} as const;

const ADAPTIVE_STAFF_ROLES = new Set(['dispatcher','operator','supervisor','accountant','quality_engineer','fleet_manager','store_manager']);

export function roleRouteFor(role?: string | null, adaptiveWorkspace?: {modules:string[]} | null): string {
  if (!role) return "/role-home";
  if (ADAPTIVE_STAFF_ROLES.has(role) && adaptiveWorkspace?.modules?.length) return "/adaptive-staff";
  return ROLE_ROUTES[role as keyof typeof ROLE_ROUTES] ?? "/role-home";
}

/** Navigation only: adaptive read allocation never implies canonical write authority. */
export function canOpenStandardModule(
  role: string,
  workspace: { plant_id: string; modules: readonly string[] } | null | undefined,
  grants: { plant_id?: string; role?: string; permissions: readonly { key: string; view: boolean }[] } | null | undefined,
  module: string,
): boolean {
  return ADAPTIVE_STAFF_ROLES.has(role)
    && !!workspace?.plant_id
    && workspace.modules.includes(module)
    && !!grants
    && grants.plant_id === workspace.plant_id
    && grants.role === role
    && grants.permissions.some(grant => grant.key === module && grant.view === true);
}
