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
