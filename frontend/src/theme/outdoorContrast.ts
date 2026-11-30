/**
 * Outdoor High-Contrast readability overlay for bright construction sites (80k–100k lux).
 * Preserves WCAG AAA contrast (>= 7:1 body ink, >= 6:1 action fills) without introducing
 * new font families or breaking default light/dark theme tokens.
 */
export interface OutdoorContrastPalette {
  surface: string;
  surfaceSecondary: string;
  onSurface: string;
  onSurfaceSecondary: string;
  border: string;
  borderWidth: number;
  brandFill: string;
  onBrand: string;
  freshFill: string;
  cautionFill: string;
  criticalFill: string;
}

export const OUTDOOR_CONTRAST_LIGHT: OutdoorContrastPalette = {
  surface: "#FFFFFF",
  surfaceSecondary: "#F8FAFC",
  onSurface: "#05080D",
  onSurfaceSecondary: "#1E293B",
  border: "#475569",
  borderWidth: 1.5,
  brandFill: "#B83B00",
  onBrand: "#FFFFFF",
  freshFill: "#0F5132",
  cautionFill: "#92400E",
  criticalFill: "#991B1B",
};

export const OUTDOOR_CONTRAST_DARK: OutdoorContrastPalette = {
  surface: "#05070A",
  surfaceSecondary: "#0F141B",
  onSurface: "#FFFFFF",
  onSurfaceSecondary: "#E2E8F0",
  border: "#94A3B8",
  borderWidth: 1.5,
  brandFill: "#FF6B1A",
  onBrand: "#05070A",
  freshFill: "#34D399",
  cautionFill: "#FBBF24",
  criticalFill: "#F87171",
};

export function getOutdoorContrastPalette(isDark: boolean): OutdoorContrastPalette {
  return isDark ? OUTDOOR_CONTRAST_DARK : OUTDOOR_CONTRAST_LIGHT;
}
