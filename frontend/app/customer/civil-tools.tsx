import { useLocalSearchParams, useRouter } from "expo-router";
import { Pressable, ScrollView, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { Ionicons } from "@expo/vector-icons";
import { AppText } from "@/src/components/ui/AppText";
import { CivilEstimateTools } from "@/src/customer/CivilEstimateTools";
import { CIVIL_TOOLS, type CivilTool } from "@/src/customer/civilEstimate";
import { useTheme } from "@/src/theme/ThemeProvider";
import { spacing } from "@/src/theme/tokens";

export default function CivilToolsScreen() {
  const router = useRouter();
  const { colors } = useTheme();
  const insets = useSafeAreaInsets();
  const { tool } = useLocalSearchParams<{ tool?: string | string[] }>();
  const initialTool = typeof tool === "string" && Object.prototype.hasOwnProperty.call(CIVIL_TOOLS, tool)
    ? tool as CivilTool : undefined;
  return (
    <View style={{ flex: 1, backgroundColor: colors.surface }}>
      <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.sm, paddingHorizontal: spacing.lg,
        paddingTop: insets.top + spacing.sm, paddingBottom: spacing.sm, borderBottomWidth: 1, borderColor: colors.divider }}>
        <Pressable testID="civil-tools-back" accessibilityRole="button" accessibilityLabel="Back"
          onPress={() => router.canGoBack() ? router.back() : router.replace("/customer")}
          style={{ minWidth: 44, minHeight: 44, justifyContent: "center", alignItems: "center" }}>
          <Ionicons name="arrow-back" size={24} color={colors.onSurface} />
        </Pressable>
        <View style={{ flex: 1, minWidth: 0 }}>
          <AppText accessibilityRole="header" variant="title">Civil Tools</AppText>
          <AppText variant="caption">Free construction estimates</AppText>
        </View>
      </View>
      <ScrollView testID="civil-tools-screen" keyboardShouldPersistTaps="handled"
        contentContainerStyle={{ width: "100%", maxWidth: 760, alignSelf: "center", padding: spacing.lg, paddingBottom: 120, gap: spacing.md }}>
        <CivilEstimateTools key={initialTool ?? "all"} initialTool={initialTool}
          onToolChange={next => router.setParams({ tool: next ?? "all" })} />
      </ScrollView>
    </View>
  );
}
