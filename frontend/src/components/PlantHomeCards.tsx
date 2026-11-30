import React, { useCallback, useState } from "react";
import { LinearGradient } from "expo-linear-gradient";
import { useRouter, type Href } from "expo-router";
import { Image, LayoutChangeEvent, Pressable, StyleSheet, View, type StyleProp, type ViewStyle } from "react-native";

import { CardHighlight } from "@/src/components/ui/CardHighlight";
import { HomeCardRow } from "@/src/components/HomeCardRow";
import { IconTile } from "@/src/components/IconTile";
import { AppText } from "@/src/components/ui/AppText";
import { VectorSymbol, type VectorSymbolName } from "@/src/components/VectorSymbol";
import { computeHeroBannerHeight, useResponsiveLayout } from "@/src/hooks/useResponsiveLayout";
import { useTheme } from "@/src/theme/ThemeProvider";
import { fonts, radius } from "@/src/theme/tokens";
import { triggerLightHaptic } from "@/src/utils/haptics";

const plantImage = require("../../assets/images/Plant _Owner_All_staff_top_card.webp");
const HERO_NATURAL_ASPECT = 2107 / 746;

export function PlantHomeHero({
  label,
  testID,
  profile,
  minHeight = 152,
  maxHeight = 220,
}: {
  label: string;
  testID: string;
  profile?: Href;
  minHeight?: number;
  maxHeight?: number;
}) {
  const router = useRouter();
  const { colors } = useTheme();
  const { width: viewportWidth, height: viewportHeight, fontScale } = useResponsiveLayout();
  const [measuredWidth, setMeasuredWidth] = useState(0);

  const onLayout = useCallback((event: LayoutChangeEvent) => {
    const nextWidth = event.nativeEvent.layout.width;
    setMeasuredWidth(prev => (Math.abs(prev - nextWidth) > 0.5 ? nextWidth : prev));
  }, []);

  const resolvedWidth = measuredWidth > 0 ? measuredWidth : Math.max(viewportWidth - 24, 300);
  const scaledMinHeight = Math.max(minHeight, Math.ceil(152 * Math.min(Math.max(fontScale, 1), 1.5)));
  const heroHeight = computeHeroBannerHeight(resolvedWidth, HERO_NATURAL_ASPECT, {
    minHeight: scaledMinHeight,
    maxHeight: Math.max(scaledMinHeight, maxHeight),
    viewportHeight,
    maxViewportFraction: 0.25,
  });

  return (
    <View onLayout={onLayout} style={[styles.hero, { height: heroHeight }]}>
      <Image testID={testID} source={plantImage} resizeMode="cover" accessible={false} style={styles.image} />
      <LinearGradient
        colors={["transparent", "rgba(14,17,22,0.88)", "#0E1116"]}
        locations={[0, 0.72, 1]}
        style={styles.heroCopy}
      >
        <AppText color="#F0E5DC" style={styles.heroEyebrow}>Plant Operations</AppText>
        <View style={styles.heroRow}>
          <AppText accessibilityRole="header" color="#FFFFFF" style={styles.heroTitle}>{label}</AppText>
          {profile ? (
            <Pressable
              testID="plant-home-profile"
              accessibilityRole="button"
              accessibilityLabel="Open Plant Profile"
              onPress={() => {
                triggerLightHaptic();
                router.push(profile);
              }}
              style={({ pressed }) => [
                styles.profile,
                { backgroundColor: colors.success + "38", borderColor: "#BCD1B7", opacity: pressed ? 0.78 : 1 },
              ]}
            >
              <VectorSymbol name="plant-profile" size={19} color="#ECF6E8" />
              <AppText color="#ECF6E8" style={styles.profileLabel}>Plant Profile</AppText>
            </Pressable>
          ) : null}
        </View>
      </LinearGradient>
    </View>
  );
}

export function PlantHomeActions({ action, style }: { action?: "supplier-enquiry" | "profile"; style?: StyleProp<ViewStyle> } = {}) {
  const router = useRouter();
  const { colors } = useTheme();
  const actions = [
    {
      key: "supplier-enquiry",
      title: "Connect With Best Material Supplier",
      symbol: "supplier-enquiry",
      highlight: true,
      onPress: () => router.push("/supplier-enquiry"),
    },
    {
      key: "profile",
      title: "Add Plant Profile Details",
      detail: "Open your plant Profile",
      symbol: "plant-profile",
      highlight: false,
      onPress: () => router.push({ pathname: "/plant-profile", params: { assigned: "1" } }),
    },
  ] satisfies { key: string; title: string; detail?: string; symbol: VectorSymbolName; highlight: boolean; onPress: () => void }[];

  return (
    <View style={[styles.actions, style]}>
      <HomeCardRow testID="plant-home-actions-row" label="Suppliers and plant profile" minCardWidth={214} gap={10}>
        {actions.filter(item => !action || item.key === action).map(({ key, title, detail, symbol, highlight, onPress }) => (
          <Pressable
            key={key}
            testID={`plant-home-${key}`}
            accessibilityRole="button"
            accessibilityLabel={title}
            accessibilityHint={detail}
            onPress={() => {
              triggerLightHaptic();
              onPress();
            }}
            style={({ pressed }) => [
              styles.action,
              {
                backgroundColor: highlight ? colors.brandSoft : colors.surfaceSecondary,
                borderColor: highlight ? colors.brand : colors.divider,
                opacity: pressed ? 0.76 : 1,
              },
            ]}
          >
            <CardHighlight radius={radius.lg} />
            <IconTile symbol={symbol} width={36} height={36} size={26} homeShortcut />
            <View style={styles.actionCopy}>
              <AppText style={styles.actionTitle}>{title}</AppText>
              {detail ? <AppText variant="caption">{detail}</AppText> : null}
            </View>
            <VectorSymbol name="chevron-right" size={20} color={highlight ? colors.accentText : colors.onSurfaceTertiary} />
          </Pressable>
        ))}
      </HomeCardRow>
    </View>
  );
}

const styles = StyleSheet.create({
  hero: { width: "100%", justifyContent: "flex-end", overflow: "hidden", borderRadius: radius.lg },
  image: { ...StyleSheet.absoluteFillObject, width: "100%", height: "100%" },
  heroCopy: { paddingHorizontal: 16, paddingBottom: 14, paddingTop: 26, gap: 2 },
  heroEyebrow: { fontFamily: fonts.medium, fontSize: 12, lineHeight: 17 },
  heroTitle: { fontFamily: fonts.bold, fontSize: 24, lineHeight: 30, flexShrink: 1 },
  heroRow: { flexDirection: "row", flexWrap: "wrap", alignItems: "center", justifyContent: "space-between", gap: 6 },
  profile: { flexDirection: "row", alignItems: "center", gap: 5, paddingHorizontal: 10, minHeight: 44, borderRadius: 10, borderWidth: 1 },
  profileLabel: { fontFamily: fonts.semibold, fontSize: 12 },
  actions: { width: "100%", maxWidth: 620, alignSelf: "center" },
  action: { flex: 1, borderWidth: 1, borderRadius: radius.lg, paddingHorizontal: 12, paddingVertical: 8, minHeight: 58, flexDirection: "row", alignItems: "center", gap: 10 },
  actionCopy: { flex: 1, minWidth: 0, gap: 2 },
  actionTitle: { fontFamily: fonts.semibold, fontSize: 15, lineHeight: 20 },
});

export function PlantHomeBanner({ type, destination }: {
  type: "attendance" | "whatsapp"; destination: Href;
}) {
  const router = useRouter();
  const { isTabletOrFoldable } = useResponsiveLayout();
  const attendance = type === "attendance";
  const title = attendance ? "Geofenced Attendance ERP" : "WhatsApp Dispatch";
  const detail = attendance ? "Track site-based staff check-ins" : "Send trip details when loads dispatch";
  const badgeLabel = attendance ? "SITE ERP" : "AUTO TRIP";
  const scrimColors = attendance
    ? (["#091F26", "#0F313B", "rgba(15,49,59,0.14)"] as const)
    : (["#0B2118", "#133627", "rgba(19,54,39,0.14)"] as const);
  const rimBorder = attendance ? "#236470" : "#26694A";
  const badgeBg = attendance ? "rgba(132,237,213,0.16)" : "rgba(126,242,183,0.16)";
  const accentInk = attendance ? "#84EDD5" : "#FFBD82";

  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={title}
      accessibilityHint={detail}
      testID={`plant-banner-${type}`}
      onPress={() => {
        triggerLightHaptic();
        router.push(destination);
      }}
      style={({ pressed }) => [
        bannerStyles.card,
        {
          minHeight: isTabletOrFoldable ? 88 : 76,
          backgroundColor: attendance ? "#091F26" : "#0B2118",
          borderColor: rimBorder,
          opacity: pressed ? 0.84 : 1,
        },
      ]}
    >
      <Image
        source={
          attendance
            ? require("../../assets/images/plant-attendance-banner.webp")
            : require("../../assets/images/plant-whatsapp-banner.webp")
        }
        resizeMode="cover"
        accessible={false}
        style={bannerStyles.photo}
      />
      <LinearGradient
        pointerEvents="none"
        colors={scrimColors}
        start={{ x: 0, y: 0 }}
        end={{ x: 1, y: 0 }}
        locations={[0, 0.56, 1]}
        style={StyleSheet.absoluteFill}
      />
      <View style={bannerStyles.copy}>
        <View style={[bannerStyles.badge, { backgroundColor: badgeBg }]}>
          <AppText color={accentInk} style={bannerStyles.badgeText}>{badgeLabel}</AppText>
        </View>
        <AppText color="#FFF7EE" style={bannerStyles.title} numberOfLines={2}>{title}</AppText>
        <AppText color={accentInk} style={bannerStyles.detail} numberOfLines={2}>{detail}</AppText>
      </View>
    </Pressable>
  );
}

const bannerStyles = StyleSheet.create({
  card: {
    flex: 1,
    minHeight: 76,
    paddingHorizontal: 14,
    paddingVertical: 10,
    justifyContent: "center",
    borderRadius: radius.lg,
    borderWidth: 1,
    overflow: "hidden",
  },
  photo: { position: "absolute", right: 0, top: 0, width: "44%", maxWidth: 230, height: "100%" },
  copy: { width: "78%", gap: 3, alignItems: "flex-start" },
  badge: { paddingHorizontal: 7, paddingVertical: 2, borderRadius: 999, marginBottom: 1 },
  badgeText: { fontFamily: fonts.bold, fontSize: 10, lineHeight: 13, letterSpacing: 0.4 },
  title: { fontFamily: fonts.bold, fontSize: 15, lineHeight: 19 },
  detail: { fontSize: 12, lineHeight: 16 },
});
