import type { Href } from "expo-router";
import type { RoleModule } from "./moduleCatalog";
import { loginPhone } from "../auth/phone";

export type CustomerGrants = {
  plant_id?: string;
  role?: string;
  permissions: { key: string; view: boolean; create?: boolean }[];
};

export function canAddCustomer(role?: string | null, grants?: CustomerGrants | null) {
  return role === "owner" || role === "plant_owner" ||
    ((role === "admin" || role === "accountant") && !!grants?.plant_id && grants.role === role &&
      grants.permissions.some(g => g.key === "quotations" && g.view && g.create === true));
}

export function customerPhone(raw: string) {
  const compact = raw.trim().replace(/[ ()-]/g, "");
  return loginPhone(/^91\d{10}$/.test(compact) ? "+" + compact : compact);
}

export function addCustomerPath(plantId?: string, contactId?: string): Href {
  return { pathname: "/business/add-customer", params: { ...(plantId && { plantId }), ...(contactId && { contactId }) } };
}

export function withCustomerShortcut(modules: readonly RoleModule[], plantId?: string): RoleModule[] {
  const shortcut: RoleModule = {
    key: "add-customer", label: "Add Customer", icon: "person-add-outline",
    description: "Save a customer and optionally invite them on WhatsApp.",
    group: "Commercial", roles: ["plant_owner", "admin", "accountant"], route: addCustomerPath(plantId),
  };
  return [...modules.slice(0, 1), shortcut, ...modules.slice(1)];
}

export const invitationLabels: Record<string, string> = {
  not_requested: "No invite requested", skipped: "Invite not sent", pending: "Invite queued",
  sending: "Sending invite", accepted: "Accepted by WhatsApp", sent: "Invite sent",
  delivered: "Invite delivered", read: "Invite read", failed: "Invite failed", uncertain: "Delivery unknown",
};
