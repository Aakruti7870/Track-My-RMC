import { Pressable, View } from "react-native";
import { useRouter } from "expo-router";
import { IconTile } from "@/src/components/IconTile";
import { AppText } from "@/src/components/ui/AppText";
import { VectorSymbol, type VectorSymbolName } from "@/src/components/VectorSymbol";
import { useTheme } from "@/src/theme/ThemeProvider";
import { radius, spacing } from "@/src/theme/tokens";
import type { CivilTool } from "./civilEstimate";

export const CIVIL_TOOL_LINKS: readonly { key: CivilTool; label: string; symbol: VectorSymbolName }[] = [
  { key: "steel", label: "Steel", symbol: "steel" },
  { key: "masonry", label: "Bricks & Blocks", symbol: "bricks" },
  { key: "excavation", label: "Excavation", symbol: "building-material" },
  { key: "formwork", label: "Shuttering", symbol: "shuttering" },
  { key: "plaster", label: "Plaster", symbol: "building-material" },
  { key: "tiles", label: "Tiles", symbol: "building-material" },
  { key: "rate", label: "Rate Analysis", symbol: "free-rmc-tools" },
];

export function CivilToolGrid({ home = false, onChoose }: {
  home?: boolean;
  onChoose?: (tool: CivilTool) => void;
}) {
  const { colors } = useTheme();
  const router = useRouter();
  const prefix = home ? "civil-home" : "civil-directory";
  return (
    <View testID={prefix} style={{ padding: spacing.md, gap: spacing.sm, borderRadius: radius.lg, borderWidth: 1,
      backgroundColor: colors.surfaceSecondary, borderColor: colors.border }}>
      <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.sm }}>
        <View style={{ flex: 1, minWidth: 0 }}>
          <AppText accessibilityRole="header" variant="heading">Civil Engineering Tools</AppText>
          <AppText variant="caption">7 free construction calculators</AppText>
        </View>
        {home ? <Pressable testID="civil-home-view-all" accessibilityRole="button" accessibilityLabel="View all Civil Tools"
          onPress={() => router.push({ pathname: "/customer/civil-tools", params: { tool: "all" } })}
          style={{ minHeight: 44, flexDirection: "row", alignItems: "center", gap: 2 }}>
          <AppText variant="label" color={colors.brand}>View all</AppText>
          <VectorSymbol name="chevron-right" size={16} color={colors.brand} />
        </Pressable> : null}
      </View>
      <View style={{ flexDirection: "row", flexWrap: "wrap", gap: spacing.sm }}>
        {CIVIL_TOOL_LINKS.map(item => <Pressable key={item.key} testID={prefix + "-" + item.key}
          accessibilityRole="button" accessibilityLabel={item.label + " calculator"}
          onPress={() => onChoose ? onChoose(item.key) : router.push({ pathname: "/customer/civil-tools", params: { tool: item.key } })}
          style={({ pressed }) => ({
            width: "47%", flexGrow: 1, minHeight: 56, minWidth: 0, padding: spacing.sm,
            flexDirection: "row", alignItems: "center", gap: spacing.xs, borderRadius: radius.md,
            borderWidth: 1, borderColor: colors.divider, backgroundColor: colors.surface,
            opacity: pressed ? 0.72 : 1,
          })}>
          <IconTile symbol={item.symbol} width={30} size={24} />
          <AppText variant="label" style={{ flex: 1, minWidth: 0 }}>{item.label}</AppText>
        </Pressable>)}
      </View>
      <AppText variant="caption">Offline planning estimates, not certified quantities or bills.</AppText>
    </View>
  );
}
