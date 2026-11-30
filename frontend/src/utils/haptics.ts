import { Platform } from "react-native";
import * as Haptics from "expo-haptics";

export function triggerLightHaptic(): void {
  if (Platform.OS === "web") return;
  void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light).catch(() => {});
}

export function triggerSelectionHaptic(): void {
  if (Platform.OS === "web") return;
  void Haptics.selectionAsync().catch(() => {});
}

export function triggerSuccessHaptic(): void {
  if (Platform.OS === "web") return;
  void Haptics.notificationAsync(Haptics.NotificationFeedbackType.Success).catch(() => {});
}
