// Illustrative cost impact at a common reference price; no accounting posting.
export function roiEstimate(reductionPerM3: number | null, volume: number,
  rate: number | null, allocatedCost: number | null) {
  if (reductionPerM3 === null || rate === null || allocatedCost === null ||
      ![reductionPerM3,volume,rate,allocatedCost].every(Number.isFinite) ||
      volume <= 0 || rate < 0 || allocatedCost <= 0) return null;
  const gross = reductionPerM3 * volume * rate;
  const net = gross - allocatedCost;
  const roi = net / allocatedCost * 100;
  return [gross,net,roi].every(Number.isFinite) ? {gross,net,roi} : null;
}
