/** Planning-only estimators. SI units; no structural design or certified measurement. */
export type CivilTool = "steel" | "masonry" | "excavation" | "formwork" | "plaster" | "tiles" | "rate";
type Field = { key: string; label: string; initial?: string };
type Spec = { label: string; fields: readonly Field[]; note: string; material?: string };
const f = (key: string, label: string, initial = ""): Field => ({ key, label, initial });
export const CIVIL_TOOLS: Record<CivilTool, Spec> = {
  steel: { label: "Steel / bar weight", fields: [f("diameter","Bar diameter (mm)"),f("length","Approved cutting length per bar (m)"),f("count","Number of bars","1"),f("waste","Procurement allowance (%)","0")], note: "Nominal mass using d²/162. Cutting length, laps, hooks and bends must come from approved drawings; this is not a complete BBS.", material: "steel" },
  masonry: { label: "Bricks / blocks", fields: [f("length","Wall length (m)"),f("height","Wall height (m)"),f("thickness","Wall thickness (mm)"),f("openings","Openings area (m²)","0"),f("unitLength","Brick/block length (mm)","190"),f("unitWidth","Brick/block width (mm)","90"),f("unitHeight","Brick/block height (mm)","90"),f("joint","Mortar joint (mm)","10"),f("waste","Procurement allowance (%)","5")], note: "Indicative volumetric estimate; verify actual masonry bond, joint layout and openings.", material: "bricks" },
  excavation: { label: "Excavation", fields: [f("length","Length (m)"),f("width","Width (m)"),f("depth","Depth (m)"),f("count","Identical excavations","1")], note: "Rectangular in-situ volume only. Excludes side slopes, bulking, working space and disposal." },
  formwork: { label: "Column formwork", fields: [f("length","Column length (m)"),f("width","Column width (m)"),f("height","Contact height (m)"),f("count","Identical columns","1")], note: "Four vertical faces only; excludes top and bottom. Not a temporary works design.", material: "shuttering" },
  plaster: { label: "Plaster", fields: [f("length","Wall length (m)"),f("height","Wall height (m)"),f("openings","Openings area (m²)","0"),f("thickness","Plaster thickness (mm)","12")], note: "Single-face net area and wet mortar volume only. Contract measurement deductions may differ." },
  tiles: { label: "Tiles", fields: [f("length","Floor length (m)"),f("width","Floor width (m)"),f("openings","Excluded area (m²)","0"),f("unitLength","Tile length (mm)","600"),f("unitWidth","Tile width (mm)","600"),f("waste","Procurement allowance (%)","5")], note: "Area-based estimate; confirm tile layout, cuts, grout and pack sizes." },
  rate: { label: "Rate analysis estimate", fields: [f("material","Material cost per work unit (₹)"),f("labour","Labour cost per work unit (₹)"),f("equipment","Equipment cost per work unit (₹)","0"),f("transport","Transport per work unit (₹)","0"),f("overhead","Overhead per work unit (₹)","0"),f("markup","Markup on cost (%)","0")], note: "Indicative cost-based rate, not a contract rate, invoice, tax calculation or certified bill." },
};
export type ResultLine = { label: string; amount: number; unit: string };
export type CivilResult = { lines: ResultLine[] } | { error: string };
const MAX_INPUT = 1_000_000;
const MAX_RESULT = 1_000_000_000_000;
function parse(value: string | undefined): number | null {
  if (typeof value !== "string" || !/^\d+(?:\.\d+)?$/.test(value.trim())) return null;
  const number = Number(value);
  return Number.isFinite(number) && number >= 0 && number <= MAX_INPUT ? number : null;
}
// Snap only floating-point noise near a positive integer before rounding up.
// Preserve genuine fractional requirements outside the relative error tolerance.
function ceilUnits(value: number): number {
  const nearest = Math.round(value);
  const tolerance = 4 * Number.EPSILON * Math.max(1, Math.abs(value));
  return nearest > 0 && Math.abs(value - nearest) <= tolerance ? nearest : Math.ceil(value);
}
export function civilEstimate(tool: CivilTool, raw: Record<string, string>): CivilResult {
  const v: Record<string, number> = {};
  for (const field of CIVIL_TOOLS[tool].fields) {
    const value = parse(raw[field.key]);
    if (value === null) return { error: "Enter a valid non-negative number for " + field.label + "." };
    v[field.key] = value;
  }
  const positive = (...keys: string[]) => keys.every(k => v[k] > 0);
  const count = () => Number.isSafeInteger(v.count) && v.count > 0;
  const allowance = () => v.waste >= 0 && v.waste <= 100;
  const line = (label: string, amount: number, unit: string): ResultLine => ({ label, amount, unit });
  const invalid = { error: "Check dimensions, whole-number counts, openings and allowance." };
  let lines: ResultLine[];
  switch (tool) {
    case "steel": {
      if (!positive("diameter","length") || v.diameter > 100 || !count() || !allowance()) return invalid;
      const perMetre = v.diameter ** 2 / 162;
      const mass = perMetre * v.length * v.count;
      lines = [line("Nominal mass per metre",perMetre,"kg/m"),line("Net steel",mass,"kg"),line("Estimated purchase mass",mass*(1+v.waste/100),"kg")]; break;
    }
    case "masonry": {
      if (!positive("length","height","thickness","unitLength","unitWidth","unitHeight") || v.openings >= v.length*v.height || !allowance() || v.joint > 50) return invalid;
      const vol = (v.length*v.height-v.openings)*v.thickness/1000;
      const moduleVol = (v.unitLength+v.joint)*(v.unitWidth+v.joint)*(v.unitHeight+v.joint)/1e9;
      const net = ceilUnits(vol/moduleVol);
      lines = [line("Net masonry volume",vol,"m³"),line("Estimated units before allowance",net,"units"),line("Estimated purchase units",ceilUnits(net*(1+v.waste/100)),"units")]; break;
    }
    case "excavation":
      if (!positive("length","width","depth") || !count()) return invalid;
      lines = [line("Rectangular excavation volume",v.length*v.width*v.depth*v.count,"m³")]; break;
    case "formwork":
      if (!positive("length","width","height") || !count()) return invalid;
      lines = [line("Vertical contact area",2*(v.length+v.width)*v.height*v.count,"m²")]; break;
    case "plaster": {
      if (!positive("length","height","thickness") || v.openings >= v.length*v.height) return invalid;
      const area = v.length*v.height-v.openings;
      lines = [line("Net plaster area",area,"m²"),line("Wet mortar volume",area*v.thickness/1000,"m³")]; break;
    }
    case "tiles": {
      if (!positive("length","width","unitLength","unitWidth") || v.openings >= v.length*v.width || !allowance()) return invalid;
      const area = v.length*v.width-v.openings;
      const net = ceilUnits(area/(v.unitLength*v.unitWidth/1e6));
      lines = [line("Net floor area",area,"m²"),line("Estimated tiles before allowance",net,"units"),line("Estimated purchase tiles",ceilUnits(net*(1+v.waste/100)),"units")]; break;
    }
    case "rate": {
      if (v.markup > 1000) return invalid;
      const cost = v.material+v.labour+v.equipment+v.transport+v.overhead;
      if (cost <= 0) return invalid;
      lines = [line("Estimated cost per work unit",cost,"₹"),line("Indicative rate per work unit",cost*(1+v.markup/100),"₹")]; break;
    }
  }
  return lines.every(l => Number.isFinite(l.amount) && l.amount > 0 && l.amount <= MAX_RESULT) ? { lines } : { error: "Calculated result is outside the supported range." };
}
