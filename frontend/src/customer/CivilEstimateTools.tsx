import { useState } from "react";
import { View, Pressable } from "react-native";
import { useRouter } from "expo-router";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Card } from "@/src/components/ui/Card";
import { Input } from "@/src/components/ui/Input";
import { useTheme } from "@/src/theme/ThemeProvider";
import { spacing, radius } from "@/src/theme/tokens";
import { enquiryRoute } from "@/src/navigation/customerHome";
import { CIVIL_TOOLS, civilEstimate, type CivilTool } from "@/src/customer/civilEstimate";

function initial(tool: CivilTool): Record<string, string> {
  return Object.fromEntries(CIVIL_TOOLS[tool].fields.map(field => [field.key, field.initial ?? ""]));
}

export function CivilEstimateTools() {
  const { colors } = useTheme();
  const router = useRouter();
  const [tool, setTool] = useState<CivilTool>("steel");
  const [fields, setFields] = useState(() => initial("steel"));
  const [attempted, setAttempted] = useState(false);
  const [result, setResult] = useState<ReturnType<typeof civilEstimate> | null>(null);
  const spec = CIVIL_TOOLS[tool];
  const choose = (next: CivilTool) => {
    setTool(next);
    setFields(initial(next));
    setAttempted(false);
    setResult(null);
  };
  return <View testID="civil-estimate-tools" style={{ gap: spacing.md }}>
    <Card style={{ gap: spacing.md }}>
      <AppText variant="heading">Civil Engineering Tools</AppText>
      <AppText variant="caption">Offline planning estimates in metric units. Never substitute these results for approved engineering drawings, joint measurements or certified bills.</AppText>
      <View style={{ flexDirection: "row", flexWrap: "wrap", gap: spacing.sm }}>
        {(Object.keys(CIVIL_TOOLS) as CivilTool[]).map(key => <Pressable key={key}
          accessibilityRole="button" accessibilityState={{ selected: tool === key }}
          onPress={() => choose(key)}
          style={{ minHeight: 48, justifyContent: "center", paddingHorizontal: spacing.md, borderWidth: 1, borderRadius: radius.md, borderColor: tool === key ? colors.brand : colors.border, backgroundColor: tool === key ? colors.brandSoft : colors.surfaceSecondary }}>
          <AppText>{CIVIL_TOOLS[key].label}</AppText>
        </Pressable>)}
      </View>
    </Card>
    <Card style={{ gap: spacing.md }}>
      <AppText variant="heading">{spec.label}</AppText>
      {spec.fields.map(field => <Input key={field.key} label={field.label} value={fields[field.key] ?? ""} keyboardType="decimal-pad" maxLength={18}
        onChangeText={value => { setFields(old => ({ ...old, [field.key]: value })); setResult(null); setAttempted(false); }} />)}
      <Button label="Calculate estimate" onPress={() => { setAttempted(true); setResult(civilEstimate(tool, fields)); }} />
      {attempted && result && "error" in result ? <AppText accessibilityLiveRegion="polite" color={colors.error}>{result.error}</AppText> : null}
      <AppText variant="caption">{spec.note}</AppText>
    </Card>
    {result && "lines" in result ? <Card style={{ gap: spacing.md }}>
      <AppText variant="heading">Planning estimate</AppText>
      {result.lines.map(item => <View key={item.label}>
        <AppText variant="caption">{item.label}</AppText>
        <AppText variant="heading" color={colors.brand}>{item.amount.toLocaleString("en-IN", { maximumFractionDigits: 3, minimumFractionDigits: item.unit === "₹" ? 2 : 0 })} {item.unit}</AppText>
      </View>)}
      {spec.material ? <><AppText variant="caption">Use the estimate as a reference. The enquiry form does not automatically submit or transfer quantities.</AppText><Button label="Open material enquiry" onPress={() => router.push(enquiryRoute("material", spec.material))} /></> : null}
    </Card> : null}
  </View>;
}
