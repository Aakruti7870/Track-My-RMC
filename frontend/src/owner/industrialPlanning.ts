// Planning estimates only: never used to post invoices or change an approved mix.
export type CarbonLine = { quantity: number | null; factor: number | null; source: string };

export function estimatedMargin(cost: number | null, sale: number | null) {
  if (cost === null || sale === null || !Number.isFinite(cost) || cost < 0 ||
      !Number.isFinite(sale) || sale <= 0) return null;
  const amount = sale - cost;
  const percent = amount / sale * 100;
  return Number.isFinite(amount) && Number.isFinite(percent) ? { amount, percent } : null;
}

export function estimatedMaterialCarbon(lines: CarbonLine[]): number | null {
  if (!lines.length) return null;
  let total = 0;
  for (const { quantity, factor, source } of lines) {
    if (quantity === null || !Number.isFinite(quantity) || quantity <= 0 ||
        factor === null || !Number.isFinite(factor) || factor < 0 || !source.trim()) return null;
    total += quantity * factor;
    if (!Number.isFinite(total)) return null;
  }
  return total;
}
