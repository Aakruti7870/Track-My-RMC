import React, { forwardRef, useId, useState } from "react";
import {
  KeyboardTypeOptions,
  StyleSheet,
  Text,
  TextInput,
  type TextInputProps,
  View,
} from "react-native";

import { useTheme } from "@/src/theme/ThemeProvider";
import { control, fonts, fontSize, radius, spacing } from "@/src/theme/tokens";

type Props = {
  label?: string;
  value: string;
  onChangeText: (t: string) => void;
  placeholder?: string;
  keyboardType?: KeyboardTypeOptions;
  autoFocus?: boolean;
  maxLength?: number;
  error?: string | null;
  required?: boolean;
  hint?: string;
  editable?: boolean;
  autoCapitalize?: "none" | "sentences" | "words" | "characters";
  autoCorrect?: boolean;
  autoComplete?: TextInputProps["autoComplete"];
  onSubmitEditing?: TextInputProps["onSubmitEditing"];
  secureTextEntry?: boolean;
  center?: boolean;
  leftAdornment?: React.ReactNode;
  rightAdornment?: React.ReactNode;
  compact?: boolean;
  testID?: string;
};

export const Input = forwardRef<TextInput, Props>(function Input({
  label,
  value,
  onChangeText,
  placeholder,
  keyboardType,
  autoFocus,
  maxLength,
  error,
  required,
  hint,
  editable = true,
  autoCapitalize = "none",
  autoCorrect = false,
  autoComplete,
  onSubmitEditing,
  secureTextEntry = false,
  center = false,
  leftAdornment,
  rightAdornment,
  compact = false,
  testID,
}, ref) {
  const { colors } = useTheme();
  const [focused, setFocused] = useState(false);
  const supportingId = useId();
  const borderColor = error ? colors.error : focused ? colors.accentText : editable ? colors.controlOutline : colors.border;
  const supportingText = error || hint;

  return (
    <View style={[styles.wrap, compact && styles.wrapCompact]}>
      {label ? (
        <Text
          style={[
            styles.label,
            compact && styles.labelCompact,
            { color: error ? colors.error : colors.onSurfaceSecondary },
          ]}
        >
          {label}{required ? " *" : ""}
        </Text>
      ) : null}

      <View
        style={[
          styles.field,
          compact && styles.fieldCompact,
          {
            backgroundColor: editable ? colors.surfaceSecondary : colors.disabledSurface,
            borderColor,
            shadowColor: focused && !error ? colors.brand : colors.shadow,
            shadowOpacity: focused && !error ? (colors.isDark ? 0.2 : 0.11) : 0,
            elevation: focused && !error ? 1 : 0,
          },
        ]}
      >
        {leftAdornment ? <View style={styles.adornment}>{leftAdornment}</View> : null}
        <TextInput
          ref={ref}
          testID={testID}
          value={value}
          onChangeText={onChangeText}
          placeholder={placeholder}
          placeholderTextColor={colors.onSurfaceTertiary}
          keyboardType={keyboardType}
          autoFocus={autoFocus}
          maxLength={maxLength}
          editable={editable}
          autoCapitalize={autoCapitalize}
          autoCorrect={autoCorrect}
          autoComplete={autoComplete}
          onSubmitEditing={onSubmitEditing}
          secureTextEntry={secureTextEntry}
          accessibilityLabel={label || placeholder || "Input field"}
          accessibilityState={{ disabled: !editable }}
          aria-required={required}
          aria-invalid={error ? true : undefined}
          aria-describedby={supportingText ? supportingId : undefined}
          accessibilityHint={supportingText || undefined}
          onFocus={() => setFocused(true)}
          onBlur={() => setFocused(false)}
          selectionColor={colors.brand}
          cursorColor={colors.brand}
          style={[
            styles.input,
            compact && styles.inputCompact,
            {
              color: editable ? colors.onSurface : colors.disabledContent,
              textAlign: center ? "center" : "left",
              letterSpacing: center ? 8 : 0,
            },
          ]}
        />
        {rightAdornment ? <View style={styles.adornment}>{rightAdornment}</View> : null}
      </View>

      {supportingText ? (
        <Text
          nativeID={supportingId}
          accessibilityLiveRegion={error ? "polite" : "none"}
          style={[styles.supporting, { color: error ? colors.error : colors.onSurfaceTertiary }]}
        >
          {supportingText}
        </Text>
      ) : null}
    </View>
  );
});

const styles = StyleSheet.create({
  wrap: { gap: spacing.xs },
  wrapCompact: { gap: 2 },
  labelCompact: { fontSize: 11, lineHeight: 14 },
  fieldCompact: { minHeight: 48 },
  inputCompact: { minHeight: 46 },
  label: {
    paddingHorizontal: 2,
    fontFamily: fonts.semibold,
    fontSize: fontSize.sm,
    lineHeight: 17,
  },
  field: {
    minHeight: control.inputHeight,
    flexDirection: "row",
    alignItems: "center",
    borderRadius: radius.md,
    borderWidth: 1,
    paddingHorizontal: spacing.md,
    shadowOffset: { width: 0, height: 6 },
    shadowRadius: 14,
  },
  input: {
    minWidth: 0,
    minHeight: control.inputHeight - 2,
    flex: 1,
    paddingHorizontal: spacing.xs,
    paddingVertical: 0,
    fontFamily: fonts.medium,
    fontSize: fontSize.base,
    lineHeight: 20,
  },
  adornment: {
    minWidth: 30,
    minHeight: 30,
    alignItems: "center",
    justifyContent: "center",
  },
  supporting: {
    paddingHorizontal: 2,
    fontFamily: fonts.medium,
    fontSize: fontSize.xs,
    lineHeight: 16,
  },
});
