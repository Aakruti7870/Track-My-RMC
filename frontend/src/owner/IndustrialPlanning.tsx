import { useState } from "react";
import { View } from "react-native";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Input } from "@/src/components/ui/Input";
import { nonnegativeNumber, type priceMix } from "./rmcCosting";
import { estimatedMargin, estimatedMaterialCarbon } from "./industrialPlanning";

type Entry = { factor: string; source: string };
const empty: Entry = { factor: "", source: "" };
const money = new Intl.NumberFormat("en-IN", { style: "currency", currency: "INR" });

export function IndustrialPlanning({ cost, lines, delivered }: {
  cost: number | null;
  lines: ReturnType<typeof priceMix>;
  delivered: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [sale, setSale] = useState("");
  const [factors, setFactors] = useState<Record<string, Entry>>({});
  const margin = estimatedMargin(cost, nonnegativeNumber(sale));
  const carbon = estimatedMaterialCarbon(lines.map(line => ({
    quantity: line.quantity,
    factor: nonnegativeNumber(factors[line.ingredient.key]?.factor),
    source: factors[line.ingredient.key]?.source ?? "",
  })));

  function update(key: string, field: keyof Entry, value: string) {
    setFactors(previous => ({ ...previous, [key]: { ...(previous[key] ?? empty), [field]: value } }));
  }

  return <View style={{ gap: 8 }}>
    <Button label={open ? "Hide industrial planning" : "Industrial planning · profit & carbon"}
      variant="outline" expanded={open} onPress={() => setOpen(value => !value)} />
    {open ? <>
      <AppText variant="label">Estimated selling margin</AppText>
      <AppText variant="caption">Planning only. Match the selling price to the {delivered ? "delivered" : "ex-plant"} cost scope; exclude GST. This is not actual accounting profit.</AppText>
      <Input label="Selling price (₹/m³, excluding GST)" keyboardType="decimal-pad"
        value={sale} onChangeText={setSale} />
      <AppText accessibilityLiveRegion="polite" variant="label">
        {margin ? `${money.format(margin.amount)} / m³ · ${margin.percent.toFixed(2)}%` : "Complete the cost and selling price."}
      </AppText>
      <AppText variant="label">Estimated material carbon (kg CO₂e/m³)</AppText>
      <AppText variant="caption">Enter documented material factors using consistent upstream boundaries and the exact units below. No default factors. Missing factors or sources prevent a total. Excludes plant energy, transport, other life-cycle stages and unlisted materials; not a certified EPD.</AppText>
      {lines.map(({ ingredient, quantity }) => {
        const entry = factors[ingredient.key] ?? empty;
        return <View key={ingredient.key} style={{ gap: 5 }}>
          <AppText variant="caption">{ingredient.name} · {quantity ?? "Invalid quantity"} {ingredient.unit}/m³</AppText>
          <Input label={`kg CO₂e per ${ingredient.unit}`} keyboardType="decimal-pad" value={entry.factor}
            onChangeText={value => update(ingredient.key, "factor", value)} />
          <Input label="Factor source / EPD reference" value={entry.source}
            onChangeText={value => update(ingredient.key, "source", value)} />
        </View>;
      })}
      <AppText accessibilityLiveRegion="polite" variant="label">
        {carbon === null ? "Complete all material factors and references." : `${carbon.toFixed(2)} kg CO₂e/m³ (material estimate)`}
      </AppText>
      <AppText variant="caption">Inputs are temporary, not stored or submitted. Do not use this estimate as proof of measured savings or as authorization to modify a mix design.</AppText>
    </> : null}
  </View>;
}
