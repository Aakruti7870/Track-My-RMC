import { Ionicons } from "@expo/vector-icons";
import { useRouter, type Href } from "expo-router";
import { Pressable, StyleSheet, View } from "react-native";

import { HomeCardRow } from "@/src/components/HomeCardRow";
import { IconTile } from "@/src/components/IconTile";
import { AppText } from "@/src/components/ui/AppText";
import { useResponsiveLayout } from "@/src/hooks/useResponsiveLayout";
import { useTheme } from "@/src/theme/ThemeProvider";
import { fonts, radius } from "@/src/theme/tokens";
import { triggerLightHaptic } from "@/src/utils/haptics";
import { OwnerGlass } from "./OwnerUI";

export const DEALER_SERVICES = {
  website_design: { label: "Best Website Design", icon: "desktop", type: "PLANT_WEBSITE_DESIGN" },
  buy_domain: { label: "Buy Domain", icon: "globe", type: "PLANT_BUY_DOMAIN" },
  digital_marketing: { label: "Digital Marketing Setup", icon: "megaphone", type: "PLANT_DIGITAL_MARKETING" },
  plant_accessories: { label: "Plant Accessories Supplier", icon: "construct", type: "PLANT_ACCESSORIES" },
} as const;
export type DealerService = keyof typeof DEALER_SERVICES;

const items = [
  { key: "materials", label: "All Types of Material Suppliers", icon: "cube" },
  ...Object.entries(DEALER_SERVICES).map(([key, service]) => ({ key, ...service })),
] as const;

export function DealerCards({ plantId }: { plantId?: string }) {
  const router = useRouter();
  const { colors } = useTheme();
  const { isTabletOrFoldable } = useResponsiveLayout();

  return <View testID="owner-dealer-section" style={styles.section}>
    <AppText accessibilityRole="header" variant="heading" style={styles.title}>Connect with Best Dealer &amp; Supplier</AppText>
    <HomeCardRow
      testID="owner-dealer-carousel"
      label="Dealer and supplier services"
      minCardWidth={isTabletOrFoldable ? 148 : 152}
      gap={10}
    >
      {items.map(item => {
        const destination: Href = item.key === "materials"
          ? { pathname: "/supplier-enquiry", params: { plantId } }
          : { pathname: "/dealer-enquiry", params: { service: item.key, plantId } };
        return <Pressable key={item.key} testID={`owner-dealer-${item.key}`}
          accessibilityRole="button" accessibilityLabel={item.label}
          onPress={() => {
            triggerLightHaptic();
            router.push(destination);
          }}
          style={({ pressed }) => ({ flex: 1, opacity: pressed ? 0.78 : 1 })}>
          <OwnerGlass highlighted={false} style={styles.card}>
            <View style={styles.cardTop}>
              <IconTile icon={item.icon} size={26} width={34} height={34} homeShortcut />
              <Ionicons name="chevron-forward" size={16} color={colors.accentText} />
            </View>
            <AppText numberOfLines={2} style={styles.label}>{item.label}</AppText>
          </OwnerGlass>
        </Pressable>;
      })}
    </HomeCardRow>
  </View>;
}

const styles = StyleSheet.create({
  section: { gap: 10, marginTop: 6 },
  title: { fontSize: 17, lineHeight: 23 },
  card: { flex: 1, minHeight: 108, padding: 12, gap: 10, borderRadius: radius.lg, justifyContent: "space-between" },
  cardTop: { flexDirection: "row", alignItems: "center", justifyContent: "space-between" },
  label: { fontFamily: fonts.semibold, fontSize: 13, lineHeight: 18 },
});
