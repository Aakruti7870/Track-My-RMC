import { useWindowDimensions } from "react-native";

export type WindowSizeClass = "compact" | "medium" | "expanded";

export interface ResponsiveLayout {
  width: number;
  height: number;
  fontScale: number;
  sizeClass: WindowSizeClass;
  isCompact: boolean;
  isMedium: boolean;
  isExpanded: boolean;
  isTabletOrFoldable: boolean;
  isLandscape: boolean;
}

/**
 * Material Design 3 window size classes:
 * - compact: < 600dp (phones in portrait, closed foldables)
 * - medium: 600dp–839dp (unfolded foldables, portrait tablets)
 * - expanded: >= 840dp (landscape tablets, desktops)
 */
export function classifyWindowWidth(width: number): WindowSizeClass {
  if (width >= 840) return "expanded";
  if (width >= 600) return "medium";
  return "compact";
}

export function useResponsiveLayout(): ResponsiveLayout {
  const { width, height, fontScale } = useWindowDimensions();
  const sizeClass = classifyWindowWidth(width);
  return {
    width,
    height,
    fontScale,
    sizeClass,
    isCompact: sizeClass === "compact",
    isMedium: sizeClass === "medium",
    isExpanded: sizeClass === "expanded",
    isTabletOrFoldable: sizeClass !== "compact",
    isLandscape: width > height,
  };
}

/**
 * Computes an explicit numeric height for a full-width hero/banner image.
 * Avoids combining `aspectRatio` + `maxHeight` on the same Yoga view, which
 * otherwise shrinks width on tablets/foldables and leaves an empty side gap.
 */
export function computeHeroBannerHeight(
  containerWidth: number,
  naturalAspectRatio: number,
  options: {
    minHeight?: number;
    maxHeight?: number;
    viewportHeight?: number;
    maxViewportFraction?: number;
  } = {}
): number {
  const {
    minHeight = 148,
    maxHeight = 224,
    viewportHeight,
    maxViewportFraction = 0.26,
  } = options;
  const safeWidth = Math.max(containerWidth, 280);
  const naturalHeight = safeWidth / naturalAspectRatio;
  const viewportCap =
    viewportHeight && viewportHeight > 0
      ? Math.round(viewportHeight * maxViewportFraction)
      : maxHeight;
  const effectiveMax = Math.max(minHeight, Math.min(maxHeight, viewportCap));
  return Math.round(Math.min(effectiveMax, Math.max(minHeight, naturalHeight)));
}

export interface CarouselMetrics {
  isMultiSlide: boolean;
  height: number;
  slideWidth: number;
  slideGap: number;
  snapInterval: number;
}

/**
 * Computes responsive 16:9 carousel dimensions across phones, foldables, and tablets.
 * - Compact (<600dp): edge-to-edge single 16:9 slide with sensible viewport height cap.
 * - Medium/Expanded (>=600dp): Material 3 multi-browse peek layout so height stays
 *   compact (~200–236dp) while filling wide screens with the next slide peeking cleanly.
 */
export function computeCarouselMetrics(
  containerWidth: number,
  viewportHeight: number,
  sizeClass: WindowSizeClass
): CarouselMetrics {
  const safeWidth = Math.max(containerWidth, 280);
  const ratio = 16 / 9;

  if (sizeClass === "compact") {
    const naturalHeight = safeWidth / ratio;
    const heightCap = Math.min(232, Math.max(164, Math.round(viewportHeight * 0.27)));
    const height = Math.round(Math.min(naturalHeight, heightCap));
    return {
      isMultiSlide: false,
      height,
      slideWidth: safeWidth,
      slideGap: 0,
      snapInterval: safeWidth,
    };
  }

  const slideGap = 12;
  const heightCap = Math.min(236, Math.max(182, Math.round(viewportHeight * 0.24)));
  const slideWidth = Math.min(Math.round(heightCap * ratio), Math.round(safeWidth * 0.72));
  const height = Math.round(slideWidth / ratio);
  return {
    isMultiSlide: true,
    height,
    slideWidth,
    slideGap,
    snapInterval: slideWidth + slideGap,
  };
}

/**
 * Computes a bounded height for maps, charts, or media cards that must remain full-width.
 */
export function computeBoundedMediaHeight(
  containerWidth: number,
  aspectRatio: number,
  minHeight: number,
  maxHeight: number
): number {
  const natural = Math.max(containerWidth, 240) / aspectRatio;
  return Math.round(Math.min(maxHeight, Math.max(minHeight, natural)));
}
