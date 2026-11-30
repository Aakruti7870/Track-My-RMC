export type FreshnessSeverity = "fresh" | "watch" | "high_risk" | "critical" | "expired";

export interface ConcreteFreshnessState {
  standard: "IS 4926:2003";
  elapsedMinutes: number;
  remainingMinutes: number;
  totalMinutes: number;
  progress: number;
  severity: FreshnessSeverity;
  label: string;
  shortLabel: string;
  advisory: string;
}

export const IS4926_DISCHARGE_LIMIT_MINUTES = 120;

/**
 * IS 4926:2003 2-hour ready-mixed concrete freshness countdown.
 * Thresholds align with backend `concrete_transit_ai::classify_transit_risk`:
 * - 0–59 min elapsed: fresh (NORMAL)
 * - 60–74 min elapsed: watch (WATCH)
 * - 75–99 min elapsed: high_risk (HIGH_RISK)
 * - 100–119 min elapsed: critical (CRITICAL)
 * - >= 120 min elapsed: expired (window elapsed)
 */
export function computeConcreteFreshness(
  batchedAtIso: string | null | undefined,
  options: { nowMs?: number; limitMinutes?: number } = {}
): ConcreteFreshnessState | null {
  if (!batchedAtIso) return null;
  const batchedMs = Date.parse(batchedAtIso);
  if (!Number.isFinite(batchedMs)) return null;

  const totalMinutes = options.limitMinutes ?? IS4926_DISCHARGE_LIMIT_MINUTES;
  const nowMs = options.nowMs ?? Date.now();
  const elapsedMinutes = Math.max(0, Math.floor((nowMs - batchedMs) / 60_000));
  const remainingMinutes = Math.max(0, totalMinutes - elapsedMinutes);
  const progress = Math.min(1, elapsedMinutes / totalMinutes);

  if (remainingMinutes === 0) {
    return {
      standard: "IS 4926:2003",
      elapsedMinutes,
      remainingMinutes: 0,
      totalMinutes,
      progress: 1,
      severity: "expired",
      label: "IS 4926 Window Elapsed",
      shortLabel: "0m left",
      advisory: "Perform immediate slump check and site-engineer review before discharge.",
    };
  }
  if (elapsedMinutes >= 100) {
    return {
      standard: "IS 4926:2003",
      elapsedMinutes,
      remainingMinutes,
      totalMinutes,
      progress,
      severity: "critical",
      label: `${remainingMinutes}m left (IS 4926 Critical)`,
      shortLabel: `${remainingMinutes}m left`,
      advisory: "Approaching 2-hour discharge limit; prioritize immediate pump or chute pour.",
    };
  }
  if (elapsedMinutes >= 75) {
    return {
      standard: "IS 4926:2003",
      elapsedMinutes,
      remainingMinutes,
      totalMinutes,
      progress,
      severity: "high_risk",
      label: `${remainingMinutes}m left (IS 4926 High Risk)`,
      shortLabel: `${remainingMinutes}m left`,
      advisory: "Over 75 min since batching; coordinate site pump priority or retarder guidance.",
    };
  }
  if (elapsedMinutes >= 60) {
    return {
      standard: "IS 4926:2003",
      elapsedMinutes,
      remainingMinutes,
      totalMinutes,
      progress,
      severity: "watch",
      label: `${remainingMinutes}m left (IS 4926 Watch)`,
      shortLabel: `${remainingMinutes}m left`,
      advisory: "Over 60 min in transit; monitor live mixer ETA closely.",
    };
  }

  const hrs = Math.floor(remainingMinutes / 60);
  const mins = remainingMinutes % 60;
  const formatted = hrs > 0 ? `${hrs}h ${mins}m` : `${mins}m`;
  return {
    standard: "IS 4926:2003",
    elapsedMinutes,
    remainingMinutes,
    totalMinutes,
    progress,
    severity: "fresh",
    label: `${formatted} fresh (IS 4926)`,
    shortLabel: `${formatted} fresh`,
    advisory: "Within standard IS 4926:2003 2-hour fresh concrete window.",
  };
}
