import React from "react";
import { StyleSheet, View, type StyleProp, type ViewStyle } from "react-native";
import { LinearGradient } from "expo-linear-gradient";
import { Ionicons } from "@expo/vector-icons";
import { VectorSymbol, type VectorSymbolName } from "@/src/components/VectorSymbol";
import { useTheme } from "@/src/theme/ThemeProvider";
import { homeArtwork, lightQuickAccessArtwork, radius } from "@/src/theme/tokens";

type Artwork = { symbol: VectorSymbolName; icon?: never } | { symbol?: never; icon: keyof typeof Ionicons.glyphMap };

const horizontal = { start: { x: 0, y: 0.5 }, end: { x: 1, y: 0.5 } };
const diagonal = { start: { x: 0, y: 0 }, end: { x: 1, y: 1 } };
const standardStops = [0, 0.5, 1] as const;

export function LightArtworkSurface({ children, style, cornerRadius = radius.sm, diagonalFill = false }: {
  children?: React.ReactNode;
  style?: StyleProp<ViewStyle>;
  cornerRadius?: number;
  diagonalFill?: boolean;
}) {
  const artwork = lightQuickAccessArtwork;
  return (
    <View style={[styles.lightRim, { borderRadius: cornerRadius, backgroundColor: artwork.rim }, style]}>
      <LinearGradient {...horizontal} colors={artwork.copperEdge} locations={standardStops}
        style={[styles.lightEdge, { borderRadius: cornerRadius - 1 }]}>
        <LinearGradient {...(diagonalFill ? diagonal : horizontal)} colors={artwork.fill} locations={standardStops}
          style={[styles.lightFill, { borderRadius: cornerRadius - 2 }]}>
          <LinearGradient {...horizontal} colors={artwork.rightGlow} locations={[0.85, 0.97, 1]}
            pointerEvents="none" style={StyleSheet.absoluteFill} />
          {children}
        </LinearGradient>
      </LinearGradient>
    </View>
  );
}

/**
 * Renders crisp PhonePe-style frameless vector symbols directly on the parent card surface
 * (no redundant inner square box), using solid/active brand fills for primary home shortcuts.
 */
export function IconTile({
  symbol,
  icon,
  homeShortcut = false,
  bulk = false,
  diagonalFill = false,
  size = homeShortcut ? 30 : 24,
  width = homeShortcut ? 44 : 38,
  height = homeShortcut ? Math.min(width, 42) : width,
}: Artwork & {
  size?: number;
  width?: number;
  height?: number;
  homeShortcut?: boolean;
  bulk?: boolean;
  diagonalFill?: boolean;
}) {
  const { colors } = useTheme();
  const solidBrandColor = colors.isDark ? "#FF8A3D" : colors.brand;
  const foreground = bulk
    ? "#FFFFFF"
    : homeShortcut
      ? solidBrandColor
      : colors.accentText;
  const glyphSize = homeShortcut ? Math.max(size, 26) : size;
  const glyph = symbol
    ? <VectorSymbol name={symbol} size={glyphSize} color={foreground} active={homeShortcut || diagonalFill} />
    : <Ionicons name={icon} size={glyphSize} color={foreground} accessible={false} aria-hidden />;

  if (bulk) {
    return (
      <View style={[styles.bulkPill, { width, height, backgroundColor: homeArtwork.bulkIconFill }]}>
        {glyph}
      </View>
    );
  }

  return (
    <View style={[styles.frameless, { width, height }]}>
      {glyph}
    </View>
  );
}

const styles = StyleSheet.create({
  lightRim: { padding: 1, flexShrink: 0 },
  lightEdge: { flex: 1, padding: 1 },
  lightFill: { flex: 1, alignItems: "center", justifyContent: "center", overflow: "hidden" },
  frameless: { alignItems: "center", justifyContent: "center", flexShrink: 0, backgroundColor: "transparent" },
  bulkPill: { borderRadius: radius.md, alignItems: "center", justifyContent: "center", flexShrink: 0 },
});
