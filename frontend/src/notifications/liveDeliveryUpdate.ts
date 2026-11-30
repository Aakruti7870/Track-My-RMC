import { NativeModules, Platform } from "react-native";
import type { ConcreteFreshnessState } from "@/src/utils/concreteFreshness";

export type LiveDeliveryStage = "batched" | "dispatched" | "en_route" | "pouring" | "delivered";

export interface LiveDeliveryUpdatePayload {
  orderNumber: string;
  grade: string;
  quantityM3: number;
  stage: LiveDeliveryStage;
  tmNumber?: string | null;
  etaMinutes?: number | null;
  freshness?: ConcreteFreshnessState | null;
}

interface NativeLiveUpdatesBridge {
  syncProgressStyleNotification?: (payload: {
    orderNumber: string;
    title: string;
    subtitle: string;
    shortCriticalText: string;
    progressPercent: number;
    stageIndex: number;
    stageCount: number;
    severity: string;
  }) => Promise<boolean>;
  clearProgressStyleNotification?: (orderNumber: string) => Promise<void>;
}

const STAGE_ORDER: readonly LiveDeliveryStage[] = [
  "batched",
  "dispatched",
  "en_route",
  "pouring",
  "delivered",
];

const STAGE_PROGRESS: Record<LiveDeliveryStage, number> = {
  batched: 20,
  dispatched: 45,
  en_route: 72,
  pouring: 90,
  delivered: 100,
};

export function mapOrderStatusToLiveStage(status: string): LiveDeliveryStage {
  const normalized = status.trim().toUpperCase();
  if (normalized.includes("DELIVER") || normalized.includes("COMPLETE")) return "delivered";
  if (normalized.includes("POUR") || normalized.includes("UNLOAD") || normalized.includes("AT_SITE") || normalized.includes("ARRIVED")) {
    return "pouring";
  }
  if (normalized.includes("EN_ROUTE") || normalized.includes("TRANSIT")) return "en_route";
  if (normalized.includes("DISPATCH")) return "dispatched";
  return "batched";
}

function getNativeBridge(): NativeLiveUpdatesBridge | null {
  if (Platform.OS !== "android") return null;
  const candidate = (NativeModules as { RmcLiveUpdates?: NativeLiveUpdatesBridge }).RmcLiveUpdates;
  return candidate ?? null;
}

/**
 * Android 16 (API 36) Live Updates (`Notification.ProgressStyle`) bridge scaffold.
 * Play-Store-safe: requires zero RECORD_AUDIO or restricted permissions, gracefully no-ops
 * on iOS, Web, or Android builds without the optional native ProgressStyle module linked.
 */
export async function syncMixerLiveUpdate(payload: LiveDeliveryUpdatePayload): Promise<boolean> {
  if (payload.stage === "delivered") {
    await clearMixerLiveUpdate(payload.orderNumber);
    return false;
  }

  const bridge = getNativeBridge();
  if (!bridge?.syncProgressStyleNotification) return false;

  const stageIndex = Math.max(0, STAGE_ORDER.indexOf(payload.stage));
  const etaChip =
    typeof payload.etaMinutes === "number" && Number.isFinite(payload.etaMinutes) && payload.etaMinutes > 0
      ? `${Math.round(payload.etaMinutes)}m ETA`
      : payload.stage.replace("_", " ").toUpperCase();
  const freshnessChip = payload.freshness ? payload.freshness.shortLabel : null;
  const shortCriticalText = [etaChip, freshnessChip].filter(Boolean).join(" · ").slice(0, 24);
  const title = `${payload.grade} · ${payload.quantityM3} m³${payload.tmNumber ? ` · ${payload.tmNumber}` : ""}`;
  const subtitle = payload.freshness
    ? `${payload.orderNumber} · ${payload.freshness.label}`
    : `${payload.orderNumber} · Live Transit Mixer`;

  try {
    return await bridge.syncProgressStyleNotification({
      orderNumber: payload.orderNumber,
      title,
      subtitle,
      shortCriticalText,
      progressPercent: STAGE_PROGRESS[payload.stage],
      stageIndex,
      stageCount: STAGE_ORDER.length - 1,
      severity: payload.freshness?.severity ?? "fresh",
    });
  } catch {
    return false;
  }
}

export async function clearMixerLiveUpdate(orderNumber: string): Promise<void> {
  const bridge = getNativeBridge();
  if (!bridge?.clearProgressStyleNotification) return;
  try {
    await bridge.clearProgressStyleNotification(orderNumber);
  } catch {
    // No-op when notification channel is unavailable.
  }
}
