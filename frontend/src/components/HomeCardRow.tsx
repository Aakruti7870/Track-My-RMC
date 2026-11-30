import { Children, isValidElement, useCallback, useEffect, useState, type ReactElement } from "react";
import { LinearGradient } from "expo-linear-gradient";
import {
  type NativeScrollEvent,
  type NativeSyntheticEvent,
  Platform,
  ScrollView,
  StyleSheet,
  View,
  useWindowDimensions,
} from "react-native";
import { useTheme } from "@/src/theme/ThemeProvider";

function transparentOf(color: string): string {
  const c = color.trim();
  if (/^#[0-9a-fA-F]{6}$/.test(c)) return `${c}00`;
  if (/^#[0-9a-fA-F]{8}$/.test(c)) return `${c.slice(0, 7)}00`;
  if (/^#[0-9a-fA-F]{3}$/.test(c)) return `#${c[1]}${c[1]}${c[2]}${c[2]}${c[3]}${c[3]}00`;
  const rgb = c.match(/^rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/i);
  if (rgb) return `rgba(${rgb[1]},${rgb[2]},${rgb[3]},0)`;
  return "rgba(0,0,0,0)";
}

export function HomeCardRow({
  children,
  testID,
  label,
  minCardWidth,
  maxCardWidth,
  gap = 8,
  fadeColor,
}: {
  children: ReactElement | (ReactElement | null)[];
  testID?: string;
  label: string;
  minCardWidth: number;
  maxCardWidth?: number;
  gap?: number;
  fadeColor?: string;
}) {
  const { colors } = useTheme();
  const cards = Children.toArray(children).filter(isValidElement);
  const { fontScale } = useWindowDimensions();
  const [width, setWidth] = useState(0);
  const [contentWidth, setContentWidth] = useState(0);
  const [scrollX, setScrollX] = useState(0);
  const [webNode, setWebNode] = useState<HTMLElement | null>(null);
  const attachWebScroll = useCallback((instance: ScrollView | null) => {
    setWebNode(instance as unknown as HTMLElement | null);
  }, []);
  const hasMultipleCards = cards.length > 1;
  const minWidth = Math.ceil(minCardWidth * fontScale);
  const maxWidth = maxCardWidth === undefined ? undefined : Math.max(minWidth, maxCardWidth);
  const gapWidth = (cards.length - 1) * gap;
  const fits = width > 0 && cards.length * minWidth + gapWidth <= width;
  const cardWidth = fits
    ? Math.min(Math.floor((width - gapWidth) / cards.length), maxWidth ?? width)
    : Math.min(minWidth, width || minWidth);
  const canScroll = width > 0 && !fits && hasMultipleCards;
  const estimatedContentWidth = contentWidth > 0 ? contentWidth : cards.length * cardWidth + gapWidth;
  const showRightFade = canScroll && scrollX + width < estimatedContentWidth - 4;
  const showLeftFade = canScroll && scrollX > 4;
  const resolvedFade = fadeColor ?? colors.canvas;
  const clearFade = transparentOf(resolvedFade);

  const handleScroll = useCallback((event: NativeSyntheticEvent<NativeScrollEvent>) => {
    setScrollX(event.nativeEvent.contentOffset.x);
  }, []);

  useEffect(() => {
    const node = webNode;
    if (!node) return;

    const syncMetrics = () => {
      setWidth(node.clientWidth);
      setContentWidth(node.scrollWidth);
      setScrollX(node.scrollLeft);
    };
    syncMetrics();
    const observer = new ResizeObserver(syncMetrics);
    observer.observe(node);
    const onWebScroll = () => setScrollX(node.scrollLeft);
    node.addEventListener("scroll", onWebScroll, { passive: true });
    return () => {
      observer.disconnect();
      node.removeEventListener("scroll", onWebScroll);
    };
  }, [webNode]);

  useEffect(() => {
    const node = webNode;
    if (!node) return;

    let pointer: { id: number; x: number; offset: number } | undefined;
    let dragged = false;

    // Browsers already handle touch and trackpad scrolling. Enable the same
    // gesture for a mouse, and leave ordinary card clicks intact.
    const start = (event: PointerEvent) => {
      dragged = false;
      if (event.pointerType === "mouse" && event.button === 0 && node.scrollWidth > node.clientWidth) {
        pointer = { id: event.pointerId, x: event.clientX, offset: node.scrollLeft };
      }
    };
    const move = (event: PointerEvent) => {
      if (!pointer || event.pointerId !== pointer.id) return;
      const distance = pointer.x - event.clientX;
      if (!dragged && Math.abs(distance) < 6) return;
      dragged = true;
      node.scrollLeft = pointer.offset + distance;
      setScrollX(node.scrollLeft);
      event.preventDefault();
    };
    const end = () => {
      pointer = undefined;
    };
    const click = (event: MouseEvent) => {
      if (!dragged || event.detail === 0) return;
      dragged = false;
      event.preventDefault();
      event.stopPropagation();
    };
    const keyDown = (event: KeyboardEvent) => {
      if (event.target !== node || !["ArrowLeft", "ArrowRight"].includes(event.key)) return;
      event.preventDefault();
      const step = (node.firstElementChild?.firstElementChild?.getBoundingClientRect().width ?? node.clientWidth) + gap;
      node.scrollLeft += event.key === "ArrowLeft" ? -step : step;
      setScrollX(node.scrollLeft);
    };

    node.addEventListener("pointerdown", start);
    node.addEventListener("click", click, true);
    node.addEventListener("keydown", keyDown);
    window.addEventListener("pointermove", move, { passive: false });
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
    return () => {
      node.removeEventListener("pointerdown", start);
      node.removeEventListener("click", click, true);
      node.removeEventListener("keydown", keyDown);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
    };
  }, [webNode, gap]);

  if (!cards.length) return null;
  if (!hasMultipleCards) return <View testID={testID} style={[styles.viewport, { maxWidth }]}>{cards[0]}</View>;

  return (
    <View style={styles.container}>
      <ScrollView
        ref={Platform.OS === "web" ? attachWebScroll : undefined}
        testID={testID}
        horizontal
        nestedScrollEnabled
        directionalLockEnabled
        showsHorizontalScrollIndicator={false}
        scrollEventThrottle={16}
        onScroll={handleScroll}
        onContentSizeChange={w => setContentWidth(w)}
        scrollEnabled={Platform.OS === "web" || canScroll}
        accessibilityLabel={label}
        role={Platform.OS === "web" && canScroll ? "region" : undefined}
        tabIndex={Platform.OS === "web" && canScroll ? 0 : undefined}
        onLayout={Platform.OS === "web" ? undefined : event => setWidth(event.nativeEvent.layout.width)}
        style={styles.viewport}
        contentContainerStyle={{ gap }}
      >
        {cards.map(card => (
          <View key={card.key} style={{ width: cardWidth }}>
            {card}
          </View>
        ))}
      </ScrollView>
      {showLeftFade ? (
        <LinearGradient
          pointerEvents="none"
          colors={[resolvedFade, clearFade]}
          start={{ x: 0, y: 0.5 }}
          end={{ x: 1, y: 0.5 }}
          style={styles.leftFade}
        />
      ) : null}
      {showRightFade ? (
        <LinearGradient
          pointerEvents="none"
          colors={[clearFade, resolvedFade]}
          start={{ x: 0, y: 0.5 }}
          end={{ x: 1, y: 0.5 }}
          style={styles.rightFade}
        />
      ) : null}
    </View>
  );
}

const styles = StyleSheet.create({
  container: { position: "relative", width: "100%", minWidth: 0, flexGrow: 0 },
  viewport: { width: "100%", minWidth: 0, flexGrow: 0 },
  leftFade: { position: "absolute", left: 0, top: 0, bottom: 0, width: 22 },
  rightFade: { position: "absolute", right: 0, top: 0, bottom: 0, width: 32 },
});
