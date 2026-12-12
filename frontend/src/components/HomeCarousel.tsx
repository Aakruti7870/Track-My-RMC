import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { LayoutChangeEvent, NativeScrollEvent, NativeSyntheticEvent, Platform, Pressable, ScrollView, StyleSheet, View, ViewStyle } from "react-native";
import { Image } from "expo-image";
import { LinearGradient } from "expo-linear-gradient";
import { computeCarouselMetrics, useResponsiveLayout } from "@/src/hooks/useResponsiveLayout";
import { useWebCarousel } from "@/src/hooks/useWebCarousel";
import { useTheme } from "@/src/theme/ThemeProvider";
import { radius } from "@/src/theme/tokens";
import { triggerSelectionHaptic } from "@/src/utils/haptics";

const SLIDES = [
  { id: "new", source: require("../../assets/images/carousel/order-concrete.webp"), label: "New Order" },
  { id: "track", source: require("../../assets/images/carousel/track-order.webp"), label: "Track Order" },
  { id: "plants", source: require("../../assets/images/carousel/nearby-plants.webp"), label: "Find Plants" },
  { id: "calculator", source: require("../../assets/images/carousel/rmc-calculator.webp"), label: "Calculate Volume" },
  { id: "bulk", source: require("../../assets/images/carousel/bulk-concrete.webp"), label: "Request a Quote" },
  { id: "orders", source: require("../../assets/images/carousel/delivery-challans.webp"), label: "My Orders" },
] as const;
export type CarouselAction = typeof SLIDES[number]["id"];

const AUTO_MS = 4500;
const SLIDE_COUNT = SLIDES.length;
const MAX_WIDTH = 839;
// All six existing WebP banner assets have these exact dimensions.
const BANNER_ASPECT_RATIO = 1672 / 941;

export function HomeCarousel({ onAction, style }: { onAction: (action: CarouselAction) => void; style?: ViewStyle }) {
  const { colors, reduceMotion } = useTheme();
  const { width: viewportWidth, height: viewportHeight, sizeClass } = useResponsiveLayout();
  const [containerWidth, setContainerWidth] = useState(0);
  const [index, setIndex] = useState(0);
  const indexRef = useRef(0);
  const interactingRef = useRef(false);
  const scrollRef = useRef<ScrollView>(null);

  const effectiveWidth = containerWidth > 0 ? containerWidth : Math.min(viewportWidth - 24, MAX_WIDTH);
  const metrics = useMemo(() => {
    const layout = computeCarouselMetrics(effectiveWidth, viewportHeight, sizeClass);
    // Browser chrome can shorten a portrait viewport and trigger the shared height cap.
    // Keep the original artwork full-width on compact portrait web only.
    if (Platform.OS === "web" && !layout.isMultiSlide && viewportWidth <= viewportHeight) {
      return { ...layout, height: layout.slideWidth / BANNER_ASPECT_RATIO };
    }
    return layout;
  }, [effectiveWidth, viewportHeight, sizeClass, viewportWidth]);
  // Only fill genuine horizontal letterboxing on web. Native rendering is unchanged.
  const extendWebEdges = Platform.OS === "web" &&
    metrics.slideWidth - metrics.height * BANNER_ASPECT_RATIO > 1;
  const maxScrollX = useMemo(() => {
    const totalContent = SLIDE_COUNT * metrics.slideWidth + (SLIDE_COUNT - 1) * metrics.slideGap;
    return Math.max(0, totalContent - effectiveWidth);
  }, [effectiveWidth, metrics.slideGap, metrics.slideWidth]);

  const onLayout = useCallback((event: LayoutChangeEvent) => {
    const { width } = event.nativeEvent.layout;
    setContainerWidth(prev => (Math.abs(prev - width) > 0.5 ? width : prev));
  }, []);

  useEffect(() => {
    if (containerWidth > 0) {
      const targetX = Math.min(indexRef.current * metrics.snapInterval, maxScrollX);
      scrollRef.current?.scrollTo({ x: targetX, animated: false });
    }
  }, [containerWidth, maxScrollX, metrics.snapInterval]);

  const showSlide = useCallback((next: number) => {
    const clamped = Math.max(0, Math.min(SLIDE_COUNT - 1, next));
    indexRef.current = clamped;
    setIndex(clamped);
    const targetX = Math.min(clamped * metrics.snapInterval, maxScrollX);
    scrollRef.current?.scrollTo({ x: targetX, animated: !reduceMotion });
  }, [maxScrollX, metrics.snapInterval, reduceMotion]);

  const { attachScroll, webPaused } = useWebCarousel(scrollRef, metrics.snapInterval, SLIDE_COUNT, showSlide);

  useEffect(() => {
    if (containerWidth <= 0 || reduceMotion) return;
    const timer = setInterval(() => {
      if (interactingRef.current || webPaused.current) return;
      showSlide((indexRef.current + 1) % SLIDE_COUNT);
    }, AUTO_MS);
    return () => clearInterval(timer);
  }, [containerWidth, reduceMotion, showSlide, webPaused]);

  const onScroll = useCallback((event: NativeSyntheticEvent<NativeScrollEvent>) => {
    if (metrics.snapInterval <= 0) return;
    const offsetX = event.nativeEvent.contentOffset.x;
    const next =
      metrics.isMultiSlide && maxScrollX > 0 && offsetX >= maxScrollX - 4
        ? SLIDE_COUNT - 1
        : Math.round(offsetX / metrics.snapInterval);
    if (next !== indexRef.current && next >= 0 && next < SLIDE_COUNT) {
      indexRef.current = next;
      setIndex(next);
    }
  }, [maxScrollX, metrics.isMultiSlide, metrics.snapInterval]);

  return (
    <View
      testID="home-promotional-carousel"
      onLayout={onLayout}
      style={[
        styles.wrap,
        metrics.isMultiSlide ? styles.wrapMulti : styles.wrapCompact,
        {
          height: metrics.height,
          backgroundColor: metrics.isMultiSlide ? "transparent" : colors.surfaceSecondary,
          borderColor: metrics.isMultiSlide ? "transparent" : colors.border,
        },
        style,
        metrics.isMultiSlide ? styles.wrapMulti : null,
      ]}
    >
      {containerWidth > 0 ? (
        <>
          <ScrollView
            ref={attachScroll}
            testID="home-promotional-slides"
            horizontal
            pagingEnabled={!metrics.isMultiSlide}
            snapToInterval={metrics.isMultiSlide ? metrics.snapInterval : undefined}
            snapToAlignment="start"
            decelerationRate={metrics.isMultiSlide ? "fast" : "normal"}
            directionalLockEnabled
            showsHorizontalScrollIndicator={false}
            accessibilityLabel="Promotional banners"
            role="region"
            tabIndex={0}
            scrollEventThrottle={16}
            onScroll={onScroll}
            onScrollBeginDrag={() => { interactingRef.current = true; }}
            onScrollEndDrag={() => { interactingRef.current = false; }}
            onMomentumScrollEnd={() => { interactingRef.current = false; }}
            contentContainerStyle={metrics.isMultiSlide ? { gap: metrics.slideGap } : undefined}
            style={StyleSheet.absoluteFill}
          >
            {SLIDES.map((slide, i) => (
              <Pressable
                key={slide.id}
                testID={`carousel-action-${slide.id}`}
                accessibilityRole="button"
                accessibilityLabel={slide.label}
                aria-hidden={!metrics.isMultiSlide && i !== index}
                tabIndex={metrics.isMultiSlide || i === index ? 0 : -1}
                importantForAccessibility={metrics.isMultiSlide || i === index ? "yes" : "no-hide-descendants"}
                onPress={() => {
                  triggerSelectionHaptic();
                  if (metrics.isMultiSlide || i === indexRef.current) onAction(slide.id);
                }}
                style={[
                  styles.slideFrame,
                  metrics.isMultiSlide
                    ? [styles.slideCard, { borderColor: colors.border, backgroundColor: colors.surfaceSecondary }]
                    : null,
                  { width: metrics.slideWidth, height: metrics.height },
                ]}
              >
                {/* Decorative backing fills letterbox space only; the original artwork stays sharp. */}
                {extendWebEdges ? (
                  <View pointerEvents="none" accessible={false} importantForAccessibility="no-hide-descendants" style={StyleSheet.absoluteFill}>
                    <Image
                      source={slide.source}
                      style={StyleSheet.absoluteFill}
                      contentFit="cover"
                      contentPosition="center"
                      blurRadius={18}
                      cachePolicy="memory-disk"
                      priority="low"
                      accessible={false}
                    />
                    <LinearGradient
                      colors={[colors.surfaceSecondary + "66", "transparent", colors.surfaceSecondary + "66"]}
                      start={{ x: 0, y: 0.5 }}
                      end={{ x: 1, y: 0.5 }}
                      locations={[0, 0.5, 1]}
                      style={StyleSheet.absoluteFill}
                    />
                  </View>
                ) : null}
                <Image
                  source={slide.source}
                  style={StyleSheet.absoluteFill}
                  contentFit="contain"
                  contentPosition="center"
                  cachePolicy="memory-disk"
                  priority={i === 0 ? "high" : "low"}
                  accessible={false}
                />
              </Pressable>
            ))}
          </ScrollView>
          <View style={styles.dots} pointerEvents="box-none">
            {SLIDES.map((slide, i) => (
              <Pressable
                key={slide.id}
                testID={`carousel-page-${slide.id}`}
                accessibilityRole="button"
                accessibilityLabel={`Show banner ${i + 1} of ${SLIDE_COUNT}: ${slide.label}`}
                accessibilityState={{ selected: i === index }}
                hitSlop={{ top: 12, bottom: 12, left: 8, right: 8 }}
                onPress={() => {
                  triggerSelectionHaptic();
                  showSlide(i);
                }}
                style={styles.dotTarget}
              >
                <View
                  style={[
                    styles.dot,
                    i === index
                      ? { width: 18, backgroundColor: colors.brand }
                      : { width: 6, backgroundColor: "rgba(148,163,184,0.76)" },
                  ]}
                />
              </Pressable>
            ))}
          </View>
        </>
      ) : null}
    </View>
  );
}

const styles = StyleSheet.create({
  wrap: { width: "100%", maxWidth: MAX_WIDTH, alignSelf: "center", borderRadius: radius.xl, overflow: "hidden", borderWidth: 1 },
  wrapCompact: { borderWidth: 1 },
  wrapMulti: { borderWidth: 0, borderRadius: 0 },
  slideFrame: { aspectRatio: 16 / 9, overflow: "hidden" },
  slideCard: { borderRadius: radius.lg, borderWidth: 1 },
  dots: { position: "absolute", bottom: 4, left: 0, right: 0, flexDirection: "row", justifyContent: "center", alignItems: "center" },
  dotTarget: { minWidth: 28, minHeight: 24, justifyContent: "center", alignItems: "center" },
  dot: { height: 6, borderRadius: 3 },
});
