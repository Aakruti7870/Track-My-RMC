import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  KeyboardAvoidingView,
  Modal,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  TextInput,
  View,
} from "react-native";
import { Ionicons } from "@expo/vector-icons";
import { LinearGradient } from "expo-linear-gradient";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { AppText } from "@/src/components/ui/AppText";
import { useTheme } from "@/src/theme/ThemeProvider";
import { control, fonts, radius, spacing } from "@/src/theme/tokens";
import { triggerLightHaptic, triggerSelectionHaptic, triggerSuccessHaptic } from "@/src/utils/haptics";
import {
  parseVoiceCommand,
  VOICE_PRESETS,
  type ParsedVoiceCommand,
  type VoiceAudience,
} from "@/src/utils/voiceCommandParser";

type SpeechLang = "en-IN" | "hi-IN" | "mr-IN";

interface WebSpeechRecognition {
  lang: string;
  interimResults: boolean;
  maxAlternatives: number;
  onresult: ((event: { results: ArrayLike<ArrayLike<{ transcript: string }>> }) => void) | null;
  onerror: (() => void) | null;
  onend: (() => void) | null;
  start: () => void;
  stop: () => void;
}

function createWebSpeechRecognition(lang: SpeechLang): WebSpeechRecognition | null {
  if (Platform.OS !== "web" || typeof window === "undefined") return null;
  const win = window as unknown as {
    SpeechRecognition?: new () => WebSpeechRecognition;
    webkitSpeechRecognition?: new () => WebSpeechRecognition;
  };
  const Ctor = win.SpeechRecognition || win.webkitSpeechRecognition;
  if (!Ctor) return null;
  const instance = new Ctor();
  instance.lang = lang;
  instance.interimResults = true;
  instance.maxAlternatives = 1;
  return instance;
}

function transparentOf(color: string): string {
  const c = color.trim();
  if (/^#[0-9a-fA-F]{6}$/.test(c)) return `${c}00`;
  if (/^#[0-9a-fA-F]{8}$/.test(c)) return `${c.slice(0, 7)}00`;
  if (/^#[0-9a-fA-F]{3}$/.test(c)) return `#${c[1]}${c[1]}${c[2]}${c[2]}${c[3]}${c[3]}00`;
  const rgb = c.match(/^rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/i);
  if (rgb) return `rgba(${rgb[1]},${rgb[2]},${rgb[3]},0)`;
  return "rgba(0,0,0,0)";
}

export function VoiceCommandTrigger({
  audience,
  onPress,
  testID,
}: {
  audience: VoiceAudience;
  onPress: () => void;
  testID: string;
}) {
  const { colors } = useTheme();
  return (
    <Pressable
      testID={testID}
      accessibilityRole="button"
      accessibilityLabel={audience === "owner" ? "Voice and quick operations command" : "Voice and quick order command"}
      accessibilityHint="Speak or type commands in English, Hindi, or Marathi"
      onPress={() => {
        triggerLightHaptic();
        onPress();
      }}
      style={({ pressed }) => [
        styles.trigger,
        {
          backgroundColor: colors.surfaceSecondary,
          borderColor: colors.brand + "55",
          opacity: pressed ? 0.8 : 1,
        },
      ]}
    >
      <View style={[styles.triggerIcon, { backgroundColor: colors.brandSoft }]}>
        <Ionicons name="mic-outline" size={18} color={colors.brand} />
      </View>
      <View style={styles.triggerCopy}>
        <AppText style={styles.triggerTitle} numberOfLines={1}>
          {audience === "owner" ? "Voice & Quick Command" : "Say “Order 15 m³ M25” or tap to command"}
        </AppText>
        <AppText variant="caption" numberOfLines={1}>
          EN · हिं · मरा — Hands-free keyboard dictation &amp; instant shortcuts
        </AppText>
      </View>
      <View style={[styles.triggerBadge, { backgroundColor: colors.brandSoft }]}>
        <AppText style={[styles.triggerBadgeText, { color: colors.accentText }]}>Ask</AppText>
      </View>
    </Pressable>
  );
}

export function VoiceCommandSheet({
  visible,
  audience,
  onClose,
  onExecute,
}: {
  visible: boolean;
  audience: VoiceAudience;
  onClose: () => void;
  onExecute: (command: ParsedVoiceCommand) => void;
}) {
  const { colors } = useTheme();
  const insets = useSafeAreaInsets();
  const [query, setQuery] = useState("");
  const [lang, setLang] = useState<SpeechLang>("en-IN");
  const [listening, setListening] = useState(false);
  const [speechError, setSpeechError] = useState("");
  const inputRef = useRef<TextInput>(null);
  const recognitionRef = useRef<WebSpeechRecognition | null>(null);

  const parsed = useMemo(() => parseVoiceCommand(query, audience), [query, audience]);
  const presets = VOICE_PRESETS[audience];
  const canWebVoice =
    Platform.OS === "web" &&
    typeof window !== "undefined" &&
    Boolean(
      (window as unknown as { SpeechRecognition?: unknown; webkitSpeechRecognition?: unknown }).SpeechRecognition ||
        (window as unknown as { webkitSpeechRecognition?: unknown }).webkitSpeechRecognition
    );

  const disposeRecognition = useCallback(() => {
    const previous = recognitionRef.current;
    recognitionRef.current = null;
    if (!previous) return;
    previous.onresult = null;
    previous.onerror = null;
    previous.onend = null;
    try {
      previous.stop();
    } catch {
      // Recognition may already be inactive.
    }
  }, []);
  const stopRecognition = useCallback(() => {
    disposeRecognition();
    setListening(false);
  }, [disposeRecognition]);

  useEffect(() => {
    if (!visible) {
      stopRecognition();
      setQuery("");
      setSpeechError("");
    }
  }, [visible, stopRecognition]);
  useEffect(() => () => disposeRecognition(), [disposeRecognition]);

  const startRecognition = (targetLang: SpeechLang) => {
    stopRecognition();
    setSpeechError("");
    let rec: WebSpeechRecognition | null;
    try {
      rec = createWebSpeechRecognition(targetLang);
    } catch {
      setSpeechError("Voice recognition could not start. Type your command instead.");
      inputRef.current?.focus();
      return;
    }
    if (!rec) {
      // Native uses the existing OS keyboard dictation; no new audio permission.
      inputRef.current?.focus();
      return;
    }
    recognitionRef.current = rec;
    rec.onresult = event => {
      if (recognitionRef.current !== rec) return;
      const transcript = Array.from(event.results, result => result[0]?.transcript ?? "").join(" ").trim();
      if (transcript) setQuery(transcript);
    };
    rec.onerror = () => {
      if (recognitionRef.current !== rec) return;
      stopRecognition();
      setSpeechError("Voice recognition unavailable. Check browser microphone access or type your command.");
    };
    rec.onend = () => {
      if (recognitionRef.current !== rec) return;
      recognitionRef.current = null;
      setListening(false);
    };
    try {
      setListening(true);
      rec.start();
    } catch {
      stopRecognition();
      setSpeechError("Voice recognition could not start. Type your command instead.");
    }
  };

  const toggleListening = () => {
    triggerSelectionHaptic();
    if (listening) {
      stopRecognition();
      return;
    }
    startRecognition(lang);
  };

  const selectLanguage = (nextLang: SpeechLang) => {
    triggerSelectionHaptic();
    setLang(nextLang);
    if (listening) {
      stopRecognition();
      startRecognition(nextLang);
    }
  };

  const runCommand = (cmd: ParsedVoiceCommand) => {
    if (cmd.intent === "unknown") return;
    stopRecognition();
    triggerSuccessHaptic();
    onClose();
    onExecute(cmd);
  };

  const clearSurface = transparentOf(colors.surface);

  return (
    <Modal visible={visible} transparent animationType="slide" onRequestClose={onClose}>
      <KeyboardAvoidingView
        behavior={Platform.OS === "ios" ? "padding" : "height"}
        style={styles.backdrop}
      >
        <Pressable
          style={StyleSheet.absoluteFill}
          onPress={onClose}
          accessibilityRole="button"
          accessibilityLabel="Close voice command sheet"
        />
        <View
          accessibilityViewIsModal
          style={[
            styles.sheet,
            {
              backgroundColor: colors.surface,
              borderColor: colors.border,
              paddingBottom: Math.max(spacing.lg, insets.bottom + spacing.md),
            },
          ]}
        >
          <View style={[styles.handle, { backgroundColor: colors.border }]} />
          <View style={styles.sheetHeader}>
            <View style={{ flex: 1 }}>
              <AppText variant="heading">Voice &amp; Smart Command</AppText>
              <AppText variant="caption">
                {Platform.OS === "web"
                  ? "Tap the mic or choose a quick action below"
                  : "Tap keyboard mic to dictate in English, Hindi, or Marathi"}
              </AppText>
            </View>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel="Close"
              onPress={onClose}
              style={[styles.closeBtn, { backgroundColor: colors.surfaceSecondary }]}
            >
              <Ionicons name="close" size={20} color={colors.onSurface} />
            </Pressable>
          </View>

          <View style={styles.langRow}>
            {([
              { code: "en-IN", label: "English" },
              { code: "hi-IN", label: "हिन्दी" },
              { code: "mr-IN", label: "मराठी" },
            ] as const).map(item => {
              const active = lang === item.code;
              return (
                <Pressable
                  key={item.code}
                  accessibilityRole="button"
                  accessibilityState={{ selected: active }}
                  onPress={() => selectLanguage(item.code)}
                  style={[
                    styles.langChip,
                    {
                      backgroundColor: active ? colors.brandSoft : colors.surfaceSecondary,
                      borderColor: active ? colors.brand : colors.border,
                    },
                  ]}
                >
                  <AppText style={[styles.langLabel, { color: active ? colors.accentText : colors.onSurfaceSecondary }]}>
                    {item.label}
                  </AppText>
                </Pressable>
              );
            })}
          </View>

          <View
            style={[
              styles.inputRow,
              { backgroundColor: colors.surfaceSecondary, borderColor: listening ? colors.brand : colors.border },
            ]}
          >
            <TextInput
              ref={inputRef}
              testID="voice-command-input"
              value={query}
              onChangeText={setQuery}
              onSubmitEditing={() => runCommand(parsed)}
              returnKeyType="go"
              placeholder={
                audience === "owner"
                  ? "e.g., Open Load Pipeline or Pending orders"
                  : "e.g., Order 15 m3 M25 or Track mixer"
              }
              placeholderTextColor={colors.onSurfaceTertiary}
              style={[styles.input, { color: colors.onSurface }]}
            />
            <Pressable
              testID="voice-command-mic"
              accessibilityRole="button"
              accessibilityLabel={listening ? "Stop listening" : "Activate voice dictation"}
              onPress={toggleListening}
              style={[styles.micBtn, { backgroundColor: listening ? colors.brand : colors.brandSoft }]}
            >
              <Ionicons
                name={listening ? "radio" : canWebVoice ? "mic" : "mic-outline"}
                size={20}
                color={listening ? "#FFFFFF" : colors.brand}
              />
            </Pressable>
          </View>

          {speechError ? <AppText accessibilityRole="alert" variant="caption">{speechError}</AppText> : null}

          {query.trim().length > 0 ? (
            <Pressable
              testID="voice-command-execute"
              accessibilityRole="button"
              disabled={parsed.intent === "unknown"}
              onPress={() => runCommand(parsed)}
              style={({ pressed }) => [
                styles.previewCard,
                {
                  backgroundColor: parsed.intent === "unknown" ? colors.surfaceSecondary : colors.brandSoft,
                  borderColor: parsed.intent === "unknown" ? colors.border : colors.brand,
                  opacity: pressed ? 0.82 : 1,
                },
              ]}
            >
              <View style={{ flex: 1, gap: 2 }}>
                <AppText style={styles.previewTitle}>{parsed.label}</AppText>
                <AppText variant="caption">{parsed.summary}</AppText>
              </View>
              {parsed.intent !== "unknown" ? (
                <Ionicons name="arrow-forward-circle" size={26} color={colors.brand} />
              ) : null}
            </Pressable>
          ) : null}

          <View style={{ gap: spacing.xs }}>
            <AppText variant="caption" style={{ fontFamily: fonts.semibold }}>Quick Voice Presets</AppText>
            <View style={styles.presetsWrap}>
              <ScrollView horizontal showsHorizontalScrollIndicator={false} contentContainerStyle={styles.presets}>
                {presets.map(preset => (
                  <Pressable
                    key={preset.id}
                    testID={`voice-preset-${preset.id}`}
                    accessibilityRole="button"
                    onPress={() => {
                      setQuery(preset.text);
                      const next = parseVoiceCommand(preset.text, audience);
                      runCommand(next);
                    }}
                    style={({ pressed }) => [
                      styles.presetChip,
                      {
                        backgroundColor: colors.surfaceSecondary,
                        borderColor: colors.border,
                        opacity: pressed ? 0.75 : 1,
                      },
                    ]}
                  >
                    <AppText style={[styles.presetLang, { color: colors.accentText }]}>{preset.lang}</AppText>
                    <AppText style={styles.presetText}>{preset.text}</AppText>
                  </Pressable>
                ))}
              </ScrollView>
              <LinearGradient
                pointerEvents="none"
                colors={[clearSurface, colors.surface]}
                start={{ x: 0, y: 0.5 }}
                end={{ x: 1, y: 0.5 }}
                style={styles.presetsFade}
              />
            </View>
          </View>
        </View>
      </KeyboardAvoidingView>
    </Modal>
  );
}

const styles = StyleSheet.create({
  trigger: {
    width: "100%",
    minHeight: 50,
    borderWidth: 1,
    borderRadius: radius.lg,
    paddingHorizontal: 10,
    paddingVertical: 7,
    flexDirection: "row",
    alignItems: "center",
    gap: 10,
  },
  triggerIcon: {
    width: 34,
    height: 34,
    borderRadius: 17,
    alignItems: "center",
    justifyContent: "center",
  },
  triggerCopy: { flex: 1, minWidth: 0, gap: 1 },
  triggerTitle: { fontFamily: fonts.semibold, fontSize: 13, lineHeight: 18 },
  triggerBadge: { paddingHorizontal: 10, paddingVertical: 5, borderRadius: 999 },
  triggerBadgeText: { fontFamily: fonts.bold, fontSize: 12 },
  backdrop: {
    flex: 1,
    backgroundColor: "rgba(10, 14, 20, 0.56)",
    justifyContent: "flex-end",
  },
  sheet: {
    width: "100%",
    maxWidth: 680,
    alignSelf: "center",
    borderTopLeftRadius: 22,
    borderTopRightRadius: 22,
    borderWidth: 1,
    borderBottomWidth: 0,
    paddingHorizontal: spacing.lg,
    paddingTop: spacing.sm,
    gap: spacing.md,
  },
  handle: { width: 42, height: 4, borderRadius: 2, alignSelf: "center", marginBottom: 4 },
  sheetHeader: { flexDirection: "row", alignItems: "center", gap: spacing.sm },
  closeBtn: {
    width: control.minTouch,
    height: control.minTouch,
    borderRadius: 22,
    alignItems: "center",
    justifyContent: "center",
  },
  langRow: { flexDirection: "row", gap: 8, flexWrap: "wrap" },
  langChip: {
    paddingHorizontal: 14,
    minHeight: control.minTouch,
    borderRadius: 999,
    borderWidth: 1,
    justifyContent: "center",
  },
  langLabel: { fontFamily: fonts.semibold, fontSize: 12 },
  inputRow: {
    flexDirection: "row",
    alignItems: "center",
    borderWidth: 1,
    borderRadius: radius.lg,
    paddingLeft: 12,
    paddingRight: 4,
    minHeight: 54,
    gap: 8,
  },
  input: { flex: 1, fontFamily: fonts.medium, fontSize: 14, paddingVertical: 10 },
  micBtn: {
    width: control.minTouch,
    height: control.minTouch,
    borderRadius: 22,
    alignItems: "center",
    justifyContent: "center",
  },
  previewCard: {
    flexDirection: "row",
    alignItems: "center",
    gap: 10,
    borderWidth: 1,
    borderRadius: radius.lg,
    padding: 12,
  },
  previewTitle: { fontFamily: fonts.bold, fontSize: 14 },
  presetsWrap: { position: "relative", width: "100%" },
  presets: { gap: 8, paddingVertical: 2, paddingRight: 28 },
  presetsFade: { position: "absolute", right: 0, top: 0, bottom: 0, width: 28 },
  presetChip: {
    flexDirection: "row",
    alignItems: "center",
    gap: 6,
    borderWidth: 1,
    borderRadius: 999,
    paddingHorizontal: 12,
    minHeight: control.minTouch,
  },
  presetLang: { fontFamily: fonts.bold, fontSize: 11 },
  presetText: { fontFamily: fonts.medium, fontSize: 12 },
});
