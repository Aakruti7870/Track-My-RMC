import React, { useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  Pressable,
  StyleSheet,
  TextInput,
  View,
  useWindowDimensions,
} from "react-native";
import { LightArtworkSurface } from "@/src/components/IconTile";
import { CardHighlight } from "@/src/components/ui/CardHighlight";
import { VectorSymbol, type VectorSymbolName } from "@/src/components/VectorSymbol";
import Svg, { Defs, LinearGradient as SvgGradient, Rect, Stop } from "react-native-svg";
import { Image } from "expo-image";
import { LinearGradient } from "expo-linear-gradient";
import { Ionicons } from "@expo/vector-icons";
import { StatusBar } from "expo-status-bar";
import { useIsFocused } from "@react-navigation/native";
import { type Href, useRouter } from "expo-router";
import { KeyboardAwareScrollView } from "react-native-keyboard-controller";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import * as Haptics from "expo-haptics";
import * as Linking from "expo-linking";

import { apiErrorDetail, type MfaEnrollmentStartResponse } from "@/src/api/client";
import { useAuth, type Me } from "@/src/auth/AuthContext";
import { roleRouteFor } from "@/src/auth/roleRoutes";
import { loginPhone } from "@/src/auth/phone";
import { setPendingOnboardingEmail } from "@/src/auth/onboardingEmailStore";
import { shouldResumeKycAfterLogin } from "@/src/kyc/returnContext";
import { OtpOrbitVerification, OtpVisualState } from "@/src/components/auth/OtpOrbitVerification";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Input } from "@/src/components/ui/Input";
import { useToast } from "@/src/components/ui/Toast";
import { useTheme } from "@/src/theme/ThemeProvider";
import { SupportWidgetBridge } from "@/src/support/SupportWidgetBridge";
import { fonts, fontSize, homeArtwork, lightQuickAccessArtwork, loginAppearance, radius, spacing } from "@/src/theme/tokens";

// Theme-specific, lossless crops of the approved login artwork.
const HERO_LIGHT = require("../../assets/images/TrackMyRMC_Login_Top_Banner_light.webp");
const HERO_DARK = require("../../assets/images/TrackMyRMC_Login_Top_Banner_Dark.webp");

const PRIVACY_POLICY_URL = "https://trackmyrmc.com/privacy_policy";
const ACCOUNT_DELETION_URL = "https://trackmyrmc.com/account-deletion";
const DEMO_LOGIN_ENABLED = process.env.EXPO_PUBLIC_ENABLE_DEMO_LOGIN === "1";

const DEMO_ROLES = [
  { role: "customer", label: "User" },
  { role: "plant_owner", label: "Owner" },
  { role: "driver", label: "Driver" },
];

type LoginMode = "user" | "plant";
type LoginPhase = "enter" | "user_otp" | "staff_email_otp" | "staff_totp" | "staff_recovery" | "staff_enroll" | "staff_save_recovery";
const RESEND_DELAY_MS = 30_000;

function signedInRoute(user: Me): Href {
  if (user.mfa_configured && !user.mfa_enabled && user.role !== "customer" && user.role !== "driver") {
    return "/mfa-setup";
  }
  return roleRouteFor(user.role) as Href;
}

const validEmail = (value: string) => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(value.trim());
const delay = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const SERVER_UPGRADE_COPY =
  "Our batching servers are pouring a fresh upgrade right now—even concrete needs a minute to set. Try again shortly!";
const SERVER_OFFLINE_COPY =
  "Can't reach the plant right now—either our servers are getting a quick slump-test upgrade or your signal took a coffee break. Try again in a moment!";

function friendlyLoginError(error: unknown, fallback: string): string {
  if (error && typeof error === "object" && "status" in error && typeof error.status === "number") {
    if (error.status >= 500) return SERVER_UPGRADE_COPY;
    if (error.status === 0) return SERVER_OFFLINE_COPY;
  }
  const detail = apiErrorDetail(error, fallback);
  if (
    /temporarily unavailable|request failed \(\d+\)|unable to reach|timed out|network|econnrefused|\b50[0234]\b/i.test(
      detail,
    )
  ) {
    return /unable to reach|timed out|network|econnrefused/i.test(detail)
      ? SERVER_OFFLINE_COPY
      : SERVER_UPGRADE_COPY;
  }
  return detail;
}

export default function LoginScreen() {
  const { colors, reduceMotion } = useTheme();
  const { width } = useWindowDimensions();
  const look = loginAppearance[colors.isDark ? "dark" : "light"];
  const heroSource = colors.isDark ? HERO_DARK : HERO_LIGHT;
  const router = useRouter();
  const isFocused = useIsFocused();
  const toast = useToast();
  const insets = useSafeAreaInsets();
  const {
    hydrating,
    token,
    user,
    sessionMessage,
    requestOtp,
    requestStaffOtp,
    verify,
    verifyStaff,
    verifyStaffAuthenticator,
    verifyStaffRecovery,
    startStaffMfaEnrollment,
    confirmStaffMfaEnrollment,
    demoLogin,
    clearStaffChallenge,
  } = useAuth();

  const [mode, setMode] = useState<LoginMode>("user");
  const [phase, setPhase] = useState<LoginPhase>("enter");
  const [mobile, setMobile] = useState("");
  const [phoneFocused, setPhoneFocused] = useState(false);
  const [cardBox, setCardBox] = useState({ width: 0, height: 0 });
  const [plantEmail, setPlantEmail] = useState("");
  const [identifier, setIdentifier] = useState("");
  const [code, setCode] = useState("");
  const [recoveryCode, setRecoveryCode] = useState("");
  const [mfaEnrollment, setMfaEnrollment] = useState<MfaEnrollmentStartResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [otpVisual, setOtpVisual] = useState<OtpVisualState>("idle");
  const [resendAt, setResendAt] = useState(0);
  const [countdown, setCountdown] = useState(0);
  const requestInFlight = useRef(false);

  useEffect(() => {
    if (!resendAt) return;
    const updateCountdown = () => {
      const remaining = Math.max(0, Math.ceil((resendAt - Date.now()) / 1000));
      setCountdown(remaining);
      if (!remaining) setResendAt(0);
    };
    const timer = setInterval(updateCountdown, 1000);
    return () => clearInterval(timer);
  }, [resendAt]);

  useEffect(() => {
    if (isFocused && !hydrating && token && user && phase === "enter" && !loading && otpVisual !== "success") {
      router.replace(signedInRoute(user));
    }
  }, [hydrating, isFocused, loading, otpVisual, phase, router, token, user]);

  const startCountdown = () => {
    setCountdown(RESEND_DELAY_MS / 1000);
    setResendAt(Date.now() + RESEND_DELAY_MS);
  };

  const clearCountdown = () => {
    setResendAt(0);
    setCountdown(0);
  };

  const changePhase = (nextPhase: LoginPhase) => {
    setPhase(nextPhase);
    setCode("");
    setRecoveryCode("");
    setError(null);
    setOtpVisual("idle");
  };

  const resetEntry = (nextMode: LoginMode) => {
    if (requestInFlight.current) return;
    setMode(nextMode);
    setPhoneFocused(false);
    clearStaffChallenge();
    setIdentifier("");
    setMfaEnrollment(null);
    clearCountdown();
    changePhase("enter");
  };

  const runLoginAction = async (action: () => Promise<void>) => {
    if (requestInFlight.current) return;
    requestInFlight.current = true;
    setLoading(true);
    setError(null);
    try {
      await action();
    } finally {
      requestInFlight.current = false;
      setLoading(false);
    }
  };

  const finishLogin = async (me: Me) => {
    setOtpVisual("success");
    void Haptics.notificationAsync(Haptics.NotificationFeedbackType.Success).catch(() => undefined);
    if (!reduceMotion) await delay(700);

    if (me.role === "customer" && await shouldResumeKycAfterLogin(me.id).catch(() => false)) {
      router.replace("/kyc?returned=1");
      return;
    }
    router.replace(signedInRoute(me));
  };

  const failOtp = (error: unknown, fallback: string) => {
    setError(friendlyLoginError(error, fallback));
    setCode("");
    setOtpVisual("error");
    void Haptics.notificationAsync(Haptics.NotificationFeedbackType.Error).catch(() => undefined);
  };

  const handleSendUserOtp = async () => {
    const fullNumber = loginPhone(mobile);
    if (!fullNumber || hydrating) return;
    await runLoginAction(async () => {
      try {
        await requestOtp(fullNumber);
        setIdentifier(fullNumber);
        changePhase("user_otp");
        startCountdown();
        void Haptics.notificationAsync(Haptics.NotificationFeedbackType.Success).catch(() => undefined);
      } catch (error) {
        setError(friendlyLoginError(error, "Could not send OTP. Try again."));
      }
    });
  };

  const handleStartPlantLogin = async () => {
    const email = plantEmail.trim().toLowerCase();
    if (!validEmail(email) || hydrating) return;
    await runLoginAction(async () => {
      try {
        const response = await requestStaffOtp(email);
        if (response.status === "ONBOARDING_REQUIRED") {
          setPendingOnboardingEmail(response.email || email);
          clearCountdown();
          openOnboarding();
          return;
        }
        if (response.status !== "OTP_SENT" || response.channel !== "email") {
          setError(SERVER_UPGRADE_COPY);
          return;
        }
        setIdentifier(email);
        setPlantEmail(email);
        changePhase("staff_email_otp");
        startCountdown();
      } catch (error) {
        setError(friendlyLoginError(error, "Could not start Plant Staff login. Try again."));
      }
    });
  };

  const handleVerifyUser = async (otp: string) => {
    if (otp.length !== 6) return;
    await runLoginAction(async () => {
      setOtpVisual("checking");
      try {
        await finishLogin(await verify(identifier, otp));
      } catch (error) {
        failOtp(error, "Could not verify the WhatsApp code. Try again.");
      }
    });
  };

  const loadEnrollment = async (challengeToken?: string) => {
    try {
      setMfaEnrollment(await startStaffMfaEnrollment(challengeToken));
    } catch (error) {
      setError(friendlyLoginError(error, "Could not load authenticator setup. Try again."));
    }
  };

  const handleVerifyStaffEmail = async (otp: string) => {
    if (otp.length !== 6) return;
    await runLoginAction(async () => {
      setOtpVisual("checking");
      try {
        const challenge = await verifyStaff(identifier, otp);
        clearCountdown();
        if (challenge.status === "ONBOARDING_REQUIRED") {
          setPendingOnboardingEmail(challenge.email || identifier);
          changePhase("enter");
          openOnboarding();
          return;
        }
        if (challenge.mfa_setup_required || challenge.status === "MFA_ENROLLMENT_REQUIRED") {
          changePhase("staff_enroll");
          await loadEnrollment(challenge.challenge_token);
        } else {
          changePhase("staff_totp");
        }
      } catch (error) {
        failOtp(error, "Could not verify the email code. Try again.");
      }
    });
  };

  const handleConfirmMfaEnrollment = async (otp: string) => {
    if (otp.length !== 6) return;
    await runLoginAction(async () => {
      setOtpVisual("checking");
      try {
        await confirmStaffMfaEnrollment(otp);
        changePhase("staff_save_recovery");
      } catch (error) {
        failOtp(error, "Could not enable the authenticator. Try again.");
      }
    });
  };

  const handleVerifyAuthenticator = async (otp: string) => {
    if (otp.length !== 6) return;
    await runLoginAction(async () => {
      setOtpVisual("checking");
      try {
        await finishLogin(await verifyStaffAuthenticator(identifier, otp));
      } catch (error) {
        failOtp(error, "Could not verify the authenticator code. Try again.");
      }
    });
  };

  const handleVerifyRecovery = async () => {
    if (recoveryCode.replace(/[^A-Z0-9]/gi, "").length < 8) return;
    await runLoginAction(async () => {
      try {
        const me = await verifyStaffRecovery(identifier, recoveryCode.trim());
        router.replace(signedInRoute(me));
      } catch (error) {
        setError(friendlyLoginError(error, "Could not verify the recovery code. Try again."));
      }
    });
  };

  const resendCurrentOtp = async () => {
    if (Date.now() < resendAt || requestInFlight.current) return;
    if (phase === "user_otp") await handleSendUserOtp();
    if (phase === "staff_email_otp") await handleStartPlantLogin();
  };

  const openExternal = async (url: string) => {
    try {
      await Linking.openURL(url);
    } catch {
      toast("Unable to open this link on your device", "error");
    }
  };

  const openOnboarding = () => {
    router.push({
      pathname: "/plant-onboarding",
      params: { mode: "owner_registration" },
    });
  };

  const otpColors = {
    surface: look.field,
    surfaceSecondary: look.rail,
    onSurface: colors.onSurface,
    onSurfaceSecondary: colors.onSurfaceSecondary,
    onSurfaceTertiary: colors.onSurfaceTertiary,
    border: look.fieldOutline,
    brand: look.link,
    error: colors.error,
  };

  const maskedPhone = identifier.length >= 4 ? `•••••••• ${identifier.slice(-4)}` : "your mobile";

  const editOtp = (next: string) => {
    setCode(next);
    setError(null);
    setOtpVisual("idle");
  };

  const renderHeading = (icon: VectorSymbolName, title: string, subtitle: string) => (
    <View style={styles.headingBlock}>
      {colors.isDark ? (
        <View style={styles.iconBubble}>
          <VectorSymbol name={icon} size={24} color={homeArtwork.iconInk} />
        </View>
      ) : (
        <LightArtworkSurface style={styles.lightIconBubble} cornerRadius={24}>
          <VectorSymbol name={icon} size={24} color={lightQuickAccessArtwork.iconInk} />
        </LightArtworkSurface>
      )}
      <AppText accessibilityRole="header" variant="heading" center>{title}</AppText>
      <AppText variant="bodyMuted" center color={colors.onSurfaceSecondary}>{subtitle}</AppText>
    </View>
  );

  const renderChangeContact = (nextMode: LoginMode) => (
    <Pressable accessibilityRole="button" disabled={loading} onPress={() => resetEntry(nextMode)} style={styles.stepAction}>
      <AppText variant="label" center color={look.link}>
        {nextMode === "user" ? "← Change mobile number" : "← Change email"}
      </AppText>
    </Pressable>
  );

  const renderContinue = (testID: string, label: string, valid: boolean, onPress: () => void) => {
    const disabled = !valid || loading || hydrating;
    const foreground = disabled ? colors.disabledContent : colors.onBrand;
    return (
      <Pressable
        testID={testID}
        accessibilityRole="button"
        accessibilityLabel={label}
        accessibilityState={{ disabled, busy: loading }}
        disabled={disabled}
        onPress={onPress}
        style={({ pressed }) => [
          styles.continueButton,
          {
            borderColor: disabled ? look.continueOutline : colors.brand,
            backgroundColor: disabled ? colors.disabledSurface : pressed ? colors.brandPressed : colors.brand,
          },
        ]}
      >
        {loading
          ? <ActivityIndicator color={foreground} />
          : <Ionicons name="shield-checkmark-outline" size={19} color={disabled ? look.continueShield : foreground} />}
        <AppText style={styles.continueLabel} color={foreground}>{loading ? "Sending code…" : label}</AppText>
      </Pressable>
    );
  };

  const renderForm = () => {
    if (phase === "user_otp") {
      return (
        <View style={styles.formGap}>
          <OtpOrbitVerification
            testID="login-user-otp-input"
            value={code}
            onChangeText={editOtp}
            busy={loading}
            onComplete={handleVerifyUser}
            state={otpVisual}
            title="Verify your number"
            subtitle={`Enter the 6-digit code if you receive one at ${maskedPhone}.`}
            errorText={error}
            countdown={countdown}
            onResend={resendCurrentOtp}
            colors={otpColors}
          />
          {renderChangeContact("user")}
        </View>
      );
    }

    if (phase === "staff_email_otp") {
      return (
        <View style={styles.formGap}>
          <OtpOrbitVerification
            testID="login-plant-otp-input"
            value={code}
            onChangeText={editOtp}
            busy={loading}
            onComplete={handleVerifyStaffEmail}
            state={otpVisual}
            title="Verify approved email"
            subtitle={`Enter the 6-digit code if you receive one at ${identifier}.`}
            errorText={error}
            countdown={countdown}
            onResend={resendCurrentOtp}
            resendLabel="Resend email code"
            colors={otpColors}
          />
          {renderChangeContact("plant")}
        </View>
      );
    }

    if (phase === "staff_enroll") {
      return (
        <View style={styles.formGap}>
          {renderHeading("authenticator", "Set up Authenticator", "Add TrackMyRMC to your authenticator app using the setup key.")}
          {mfaEnrollment ? (
            <>
              <AppText selectable center variant="label" style={styles.setupKey}>{mfaEnrollment.manual_key}</AppText>
              <Pressable accessibilityRole="button" disabled={loading} style={styles.stepAction}
                onPress={() => void openExternal(mfaEnrollment.otpauth_uri)}>
                <AppText variant="label" center color={look.link}>Open authenticator app</AppText>
              </Pressable>
              <OtpOrbitVerification
                testID="login-staff-enroll-input"
                value={code}
                onChangeText={editOtp}
                onComplete={handleConfirmMfaEnrollment}
                state={otpVisual}
                busy={loading}
                title="Confirm setup"
                subtitle="Enter the current 6-digit code from your authenticator."
                errorText={error}
                colors={otpColors}
              />
            </>
          ) : (
            <>
              {error && <AppText accessibilityLiveRegion="polite" variant="caption" color={colors.error}>{error}</AppText>}
              <Button label="Retry setup" loading={loading} onPress={() => void runLoginAction(loadEnrollment)} />
            </>
          )}
          {renderChangeContact("plant")}
        </View>
      );
    }

    if (phase === "staff_save_recovery") {
      return (
        <View style={styles.formGap}>
          {renderHeading("recovery-codes", "Save your recovery codes", "Keep these one-time codes somewhere safe.")}
          <View style={styles.recoveryCodes}>
            {mfaEnrollment?.recovery_codes.map((item) => (
              <AppText key={item} selectable variant="label" style={styles.setupKey}>{item}</AppText>
            ))}
          </View>
          <Button label="I Saved Them — Continue" onPress={() => {
            setMfaEnrollment(null);
            changePhase("staff_totp");
          }} />
        </View>
      );
    }

    if (phase === "staff_totp") {
      return (
        <View style={styles.formGap}>
          <OtpOrbitVerification
            testID="login-plant-authenticator-input"
            value={code}
            onChangeText={editOtp}
            busy={loading}
            onComplete={handleVerifyAuthenticator}
            state={otpVisual}
            title="Authenticator verification"
            subtitle="Enter the current 6-digit code from your authenticator. After setup, wait for the code to change."
            errorText={error}
            colors={otpColors}
            successSubtitle="Authenticator verification completed."
          />
          <View style={styles.linkRow}>
            {renderChangeContact("plant")}
            <Pressable testID="login-use-recovery" accessibilityRole="button" disabled={loading}
              style={styles.stepAction} onPress={() => changePhase("staff_recovery")}>
              <AppText variant="label" color={look.link}>Use recovery code</AppText>
            </Pressable>
          </View>
        </View>
      );
    }

    if (phase === "staff_recovery") {
      return (
        <View style={styles.formGap}>
          {renderHeading("recovery-codes", "Recovery code", "Use one saved one-time recovery code.")}
          <Input
            testID="login-plant-recovery-input"
            label="Recovery code"
            value={recoveryCode}
            onChangeText={(text) => { setRecoveryCode(text.toUpperCase().slice(0, 20)); setError(null); }}
            placeholder="ABCD-EFGH-JKLM"
            autoCapitalize="characters"
            autoCorrect={false}
            editable={!loading}
            onSubmitEditing={handleVerifyRecovery}
            error={error}
          />
          <Button label="Recover & Login" onPress={handleVerifyRecovery} loading={loading}
            disabled={recoveryCode.replace(/[^A-Z0-9]/gi, "").length < 8}
            icon={<VectorSymbol name="recovery-codes" size={18} color={colors.onBrand} />} />
          <Pressable accessibilityRole="button" style={styles.stepAction} disabled={loading} onPress={() => changePhase("staff_totp")}>
            <AppText variant="label" center color={look.link}>Back to Authenticator</AppText>
          </Pressable>
        </View>
      );
    }

    if (mode === "user") {
      return (
        <View style={[styles.formGap, styles.entryFormBox]}>
          {renderHeading("staff-phone", "Welcome back", "Secure access to Track My RMC")}
          <View style={styles.fieldGroup}>
            <AppText variant="label" color={colors.onSurfaceSecondary} style={styles.fieldLabel}>
              WhatsApp Mobile Number
            </AppText>
            <View style={[
              styles.phoneInputWrap,
              { borderColor: error ? colors.error : phoneFocused ? colors.accentText : look.fieldOutline, backgroundColor: look.field },
            ]}>
              <View style={[styles.prefix, { borderRightColor: look.fieldDivider, backgroundColor: look.prefix }]}><AppText style={styles.prefixText} color={look.prefixText}>{mobile.startsWith("+") ? "INTL" : "+91"}</AppText></View>
              <TextInput
                testID="login-mobile-input"
                value={mobile}
                onChangeText={(text) => { setMobile((text.trimStart().startsWith("+") ? "+" : "") + text.replace(/\D/g, "").slice(0, 15)); setError(null); }}
                accessibilityLabel="WhatsApp mobile number"
                aria-invalid={Boolean(error)}
                placeholder="10 Digit WhatsApp Number"
                placeholderTextColor={look.placeholder}
                keyboardType="phone-pad"
                inputMode="tel"
                autoComplete="tel"
                editable={!loading}
                onFocus={() => setPhoneFocused(true)}
                onBlur={() => setPhoneFocused(false)}
                selectionColor={look.link}
                onSubmitEditing={handleSendUserOtp}
                maxLength={24}
                style={[styles.phoneInput, { color: colors.onSurface }]}
              />
            </View>
          </View>
          {sessionMessage ? <AppText testID="login-session-message" variant="caption" color={colors.error}>{sessionMessage}</AppText> : null}
          {error ? <AppText accessibilityLiveRegion="polite" variant="caption" color={colors.error}>{error}</AppText> : null}
          {renderContinue("login-send-otp", "Continue Securely", Boolean(loginPhone(mobile)), handleSendUserOtp)}
          <AppText variant="caption" center color={colors.onSurfaceTertiary} style={styles.entryHint}>
            Customers &amp; Drivers sign in seamlessly with WhatsApp OTP.
          </AppText>
        </View>
      );
    }

    return (
      <View style={[styles.formGap, styles.entryFormBox]}>
        {renderHeading("plant-staff", "Plant Staff Secure Login", "Use your work email to sign in or onboard.")}
        <Input
          testID="login-plant-email-input"
          label="Work Email Address"
          value={plantEmail}
          onChangeText={(text) => { setPlantEmail(text.trimStart().toLowerCase()); setError(null); }}
          placeholder="name@company.com"
          keyboardType="email-address"
          autoCapitalize="none"
          autoCorrect={false}
          autoComplete="email"
          editable={!loading}
          onSubmitEditing={handleStartPlantLogin}
          error={error}
        />
        {renderContinue("login-plant-send-otp", "Continue Securely", validEmail(plantEmail), handleStartPlantLogin)}
        <AppText testID="login-plant-onboarding-hint" variant="caption" center color={colors.onSurfaceTertiary} style={styles.entryHint}>
          New plant owner? Enter your work email above—we&apos;ll guide you to onboarding after OTP.
        </AppText>
      </View>
    );
  };

  const heroAspect = (colors.isDark ? 1229 : 1227) / 615;
  const heroWidth = Math.min(width, 760);
  const cardWidth = Math.min(width - 24, Math.max(366, heroWidth * (678 / (colors.isDark ? 1229 : 1227))));
  const pageBottom = Math.max(insets.bottom, spacing.sm);
  const artworkScale = heroWidth / (colors.isDark ? 1229 : 1227);
  const darkRim = loginAppearance.dark.rim;

  return (
    <View style={{ flex: 1, backgroundColor: look.canvas }}>
      <StatusBar style={colors.isDark ? "light" : "dark"} />
      <KeyboardAwareScrollView
        bottomOffset={24}
        keyboardShouldPersistTaps="handled"
        contentContainerStyle={[styles.content, { paddingBottom: pageBottom }]}
        showsVerticalScrollIndicator={false}
      >
        <View style={{ width: "100%", height: insets.top, backgroundColor: look.heroTop }} />
        <View style={[styles.hero, { width: heroWidth, aspectRatio: heroAspect, backgroundColor: look.heroTop }]}>
          <Image
            testID="login-hero"
            source={heroSource}
            style={styles.heroImage}
            contentFit="contain"
            contentPosition="center"
            priority="high"
            accessibilityLabel="Track My RMC. Secure access for concrete operations."
            accessible
            cachePolicy="memory-disk"
            transition={0}
          />
        </View>
        <View testID="login-backdrop" style={styles.backdrop}>
          <LinearGradient pointerEvents="none" colors={look.page} locations={[0, 0.45, 1]}
            style={StyleSheet.absoluteFill} />
          <View pointerEvents="none" testID="login-hero-edge"
            style={[styles.heroExtension, { height: artworkScale * 72, width: heroWidth }]}>
            <LinearGradient colors={look.heroEdge} start={{ x: 0, y: 0 }} end={{ x: 1, y: 0 }}
              style={StyleSheet.absoluteFill} />
            <LinearGradient colors={look.heroBlend} locations={[0, 0.21, 0.45, 0.69, 1]}
              style={StyleSheet.absoluteFill} />
          </View>

          <View
            testID="login-card"
            onLayout={({ nativeEvent: { layout } }) => {
              const nextWidth = Math.round(layout.width * 100) / 100;
              const nextHeight = Math.round(layout.height * 100) / 100;
              setCardBox((prev) =>
                prev.width === nextWidth && prev.height === nextHeight
                  ? prev
                  : { width: nextWidth, height: nextHeight },
              );
            }}
            style={[styles.loginShell, {
              width: cardWidth, marginTop: artworkScale * 4, backgroundColor: look.card[0], shadowColor: look.shadow,
              borderWidth: colors.isDark ? 0 : 1.5,
              borderColor: colors.isDark ? "transparent" : loginAppearance.light.rim,
            }]}
          >
            <LinearGradient pointerEvents="none" colors={look.card}
              style={[styles.sheetFill, !colors.isDark && styles.sheetFillLight]}
              start={{ x: 0, y: 0 }} end={{ x: 0.9, y: 1 }} />
            <CardHighlight radius={28} />
            {colors.isDark && cardBox.width > 0 && cardBox.height > 0 ? (
              <Svg
                width={cardBox.width}
                height={cardBox.height}
                viewBox={`0 0 ${cardBox.width} ${cardBox.height}`}
                pointerEvents="none"
                style={styles.cardRimOverlay}
                aria-hidden
                accessible={false}
              >
                <Defs>
                  <SvgGradient id="loginCardRim" x1="0%" y1="0%" x2="25%" y2="100%">
                    <Stop offset="0" stopColor={darkRim[0]} />
                    <Stop offset="0.10" stopColor={darkRim[1]} />
                    <Stop offset="0.60" stopColor={darkRim[2]} />
                    <Stop offset="1" stopColor={darkRim[3]} />
                  </SvgGradient>
                </Defs>
                <Rect
                  x={0.75}
                  y={0.75}
                  width={Math.max(0, cardBox.width - 1.5)}
                  height={Math.max(0, cardBox.height - 1.5)}
                  rx={27.25}
                  ry={27.25}
                  fill="none"
                  stroke="url(#loginCardRim)"
                  strokeWidth={1.5}
                />
              </Svg>
            ) : null}

            <View accessibilityRole="tablist" style={[styles.segmented, { backgroundColor: look.rail, borderColor: look.railOutline }]}>
              {([
                { key: "user", testID: "login-user-tab", icon: "profile", label: "USER LOGIN" },
                { key: "plant", testID: "login-plant-tab", icon: "plant-staff", label: "PLANT STAFF" },
              ] as const).map(({ key, testID, icon, label }) => {
                const selected = mode === key;
                const selectedIcon = colors.isDark ? homeArtwork.iconInk : lightQuickAccessArtwork.iconInk;
                const selectedLabel = colors.isDark ? homeArtwork.iconInk : colors.onSurface;
                return (
                  <Pressable key={key} testID={testID}
                    accessibilityRole="tab" accessibilityLabel={label} accessibilityState={{ selected, disabled: loading }} aria-selected={selected} disabled={loading}
                    onPress={() => { if (!selected) resetEntry(key); }}
                    style={styles.segment}>
                    {selected && colors.isDark ? (
                      <LinearGradient pointerEvents="none" colors={homeArtwork.copperEdge}
                        start={{ x: 0, y: 0 }} end={{ x: 1, y: 0 }} style={StyleSheet.absoluteFill}>
                        <LinearGradient colors={homeArtwork.quickFill} start={{ x: 0, y: 0 }} end={{ x: 1, y: 0 }}
                          style={styles.segmentFill} />
                      </LinearGradient>
                    ) : null}
                    {selected && !colors.isDark ? (
                      <View pointerEvents="none" style={StyleSheet.absoluteFill}>
                        <LightArtworkSurface style={styles.segmentArtwork} cornerRadius={14} />
                      </View>
                    ) : null}
                    <View style={styles.segmentContent} pointerEvents="none">
                      <VectorSymbol name={icon} size={18} color={selected ? selectedIcon : look.inactiveIcon} />
                      <AppText style={styles.segmentLabel} color={selected ? selectedLabel : look.inactive}>{label}</AppText>
                    </View>
                  </Pressable>
                );
              })}
            </View>

            {renderForm()}

            {DEMO_LOGIN_ENABLED ? (
              <View style={[styles.demoBox, { backgroundColor: colors.surface, borderColor: colors.border }]}>
                <AppText variant="caption" center>Google Play review demo</AppText>
                <View style={styles.demoRow}>
                  {DEMO_ROLES.map((item) => (
                    <Pressable
                      key={item.role}
                      disabled={loading}
                      onPress={async () => {
                        try {
                          const me = await demoLogin(item.role);
                          router.replace(roleRouteFor(me.role) as any);
                        } catch (e: any) {
                          setError(friendlyLoginError(e, "Demo login is unavailable"));
                        }
                      }}
                      style={[styles.demoChip, { borderColor: colors.border }]}
                    >
                      <AppText variant="caption">{item.label}</AppText>
                    </Pressable>
                  ))}
                </View>
              </View>
            ) : null}

            <View style={[styles.footerDivider, { backgroundColor: look.fieldDivider }]} />
            <View style={styles.loginFooter}>
              <View style={styles.securityNote}>
                <VectorSymbol name="restricted-access" size={14} color={look.securityLock} />
                <AppText variant="caption" color={look.securityText} style={{ flexShrink: 1 }}>Secured with 6-digit OTP verification</AppText>
              </View>

              <View style={styles.reviewerRow}>
                <Pressable
                  testID="login-review-access"
                  accessibilityRole="button"
                  accessibilityLabel="Google Play Reviewer Access"
                  disabled={loading}
                  onPress={() => router.push("/review-access")}
                  style={styles.reviewAccess}
                >
                  <View style={[styles.reviewPill, { backgroundColor: look.reviewerFill, borderColor: look.reviewerOutline }]}>
                    <VectorSymbol name="play-review-access" size={18} color={look.reviewer} />
                    <AppText variant="caption" style={[styles.reviewAccessLabel, { color: look.reviewerLabel }]}>Google Play Reviewer Access</AppText>
                  </View>
                </Pressable>
                <SupportWidgetBridge />
              </View>

              <View style={styles.legalArea}>
                <AppText variant="caption" center color={look.consent}>
                  {"By clicking on Login, I accept the "}
                  <AppText testID="login-terms-link" variant="caption" style={styles.legalLink} color={look.link}
                    accessibilityRole="link" onPress={() => { if (!requestInFlight.current) router.push("/terms"); }}>Terms & Conditions</AppText>
                  {" & "}
                  <AppText testID="login-privacy-link" variant="caption" style={styles.legalLink} color={look.privacy}
                    accessibilityRole="link" onPress={() => { if (!requestInFlight.current) void openExternal(PRIVACY_POLICY_URL); }}>Privacy Policy</AppText>
                </AppText>

                <Pressable testID="login-delete-account" accessibilityRole="link" accessibilityLabel="Delete Account"
                  style={styles.deleteLink} disabled={loading} onPress={() => void openExternal(ACCOUNT_DELETION_URL)}>
                  <VectorSymbol name="account-deletion" size={16} color={look.deleteIcon} />
                  <AppText variant="caption" color={look.delete}>Delete Account</AppText>
                </Pressable>
              </View>

              <AppText testID="login-powered-by" variant="caption" center color={look.footer} style={styles.poweredBy}>Powered by <AppText variant="label" color={look.footerBrand}>Gold e Tech</AppText></AppText>
            </View>
          </View>
        </View>
      </KeyboardAwareScrollView>
    </View>
  );
}

const styles = StyleSheet.create({
  content: { flexGrow: 1, alignItems: "center" },
  hero: {
    width: "100%",
    maxWidth: 760,
    overflow: "hidden",
    alignItems: "center",
    justifyContent: "center",
  },
  heroImage: {
    width: "100%",
    height: "100%",
  },
  backdrop: { width: "100%", flexGrow: 1, alignItems: "center", paddingBottom: spacing.sm },
  heroExtension: { position: "absolute", top: 0, width: "100%", maxWidth: 760, alignSelf: "center" },
  loginShell: {
    borderRadius: 28,
    paddingHorizontal: spacing.lg,
    paddingBottom: spacing.md,
    paddingTop: spacing.md,
    gap: spacing.sm,
    shadowOffset: { width: 0, height: 12 },
    shadowOpacity: 0.14,
    shadowRadius: 28,
    elevation: 8,
  },
  sheetFill: { ...StyleSheet.absoluteFillObject, borderRadius: 28 },
  sheetFillLight: { borderRadius: 26.5 },
  cardRimOverlay: { position: "absolute", top: 0, left: 0 },
  segmented: {
    flexDirection: "row",
    borderWidth: 1,
    borderRadius: 18,
    padding: 5,
    gap: 5,
  },
  segment: {
    flex: 1,
    minHeight: 44,
    borderRadius: 14,
    overflow: "hidden",
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "center",
    gap: spacing.xs,
    paddingHorizontal: spacing.sm,
  },
  segmentContent: { zIndex: 1, flexDirection: "row", alignItems: "center", justifyContent: "center", gap: spacing.xs },
  segmentArtwork: { flex: 1 },
  segmentFill: { ...StyleSheet.absoluteFillObject, top: 1, right: 1, bottom: 1, left: 1, borderRadius: 13 },
  segmentLabel: { flexShrink: 1, textAlign: "center", fontFamily: fonts.semibold, fontSize: fontSize.sm, letterSpacing: 0.2 },
  formGap: { gap: spacing.sm + 4 },
  entryFormBox: { minHeight: 244, justifyContent: "space-between" },
  fieldGroup: { gap: 6 },
  fieldLabel: { fontSize: fontSize.xs, marginLeft: 2 },
  entryHint: { lineHeight: 16, minHeight: 32 },
  footerDivider: { height: StyleSheet.hairlineWidth, width: "100%", opacity: 0.65, marginVertical: 2 },
  headingBlock: { alignItems: "center", gap: spacing.xs, paddingVertical: spacing.xs },
  stepAction: { minHeight: 44, justifyContent: "center", paddingHorizontal: 6 },
  setupKey: { alignSelf: "center", textAlign: "center" },
  recoveryCodes: { flexDirection: "row", flexWrap: "wrap", justifyContent: "center", gap: spacing.md },
  continueButton: {
    minHeight: 48,
    borderWidth: 1,
    borderRadius: 15,
    overflow: "hidden",
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "center",
    gap: 7,
    paddingHorizontal: spacing.md,
  },
  continueLabel: { fontFamily: fonts.semibold, fontSize: fontSize.base },
  iconBubble: {
    width: 48,
    height: 48,
    borderRadius: 24,
    borderWidth: 1,
    backgroundColor: homeArtwork.quickFill[1],
    alignItems: "center",
    justifyContent: "center",
    marginBottom: spacing.xs,
  },
  lightIconBubble: { width: 48, height: 48, marginBottom: spacing.xs },
  phoneInputWrap: {
    height: 56,
    maxHeight: 56,
    borderWidth: 1,
    borderRadius: 16,
    flexDirection: "row",
    alignItems: "center",
    overflow: "hidden",
    flexShrink: 0,
  },
  prefix: {
    height: 56,
    minWidth: 62,
    alignItems: "center",
    justifyContent: "center",
    borderRightWidth: 1,
  },
  prefixText: { fontFamily: fonts.semibold },
  phoneInput: {
    flex: 1,
    height: 56,
    paddingHorizontal: spacing.md,
    fontFamily: fonts.regular,
    fontSize: fontSize.base,
  },
  loginFooter: { gap: 6 },
  poweredBy: { marginTop: 1 },
  securityNote: {
    flexDirection: "row",
    justifyContent: "center",
    alignItems: "center",
    gap: 6,
  },
  onboardingLink: {
    width: "100%",
    minHeight: 54,
    borderRadius: 16,
    borderWidth: 1,
    overflow: "hidden",
    shadowOffset: { width: 0, height: 5 },
    shadowOpacity: 0.12,
    shadowRadius: 12,
    elevation: 2,
  },
  onboardingLinkContent: {
    minHeight: 54,
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "center",
    gap: spacing.sm,
    paddingHorizontal: spacing.md,
    paddingVertical: spacing.sm,
  },
  onboardingLinkLabel: {
    flexShrink: 1,
    fontFamily: fonts.bold,
    fontSize: fontSize.base,
    textAlign: "center",
  },
  altAuthRow: { flexDirection: "row", gap: spacing.sm },
  altAuthCard: {
    flex: 1,
    minHeight: 62,
    borderWidth: 1,
    borderRadius: 15,
    paddingHorizontal: spacing.sm,
    paddingVertical: spacing.sm,
    flexDirection: "row",
    alignItems: "center",
    gap: spacing.sm,
  },
  altAuthText: { flex: 1, gap: 1 },
  linkRow: { flexDirection: "row", justifyContent: "space-between", alignItems: "center", gap: spacing.md, flexWrap: "wrap" },
  onboardingCard: { borderWidth: 1, borderRadius: radius.lg, padding: spacing.md, gap: spacing.sm, alignItems: "center" },
  onboardingTitle: { fontFamily: fonts.bold, fontSize: fontSize.lg },
  demoBox: { borderWidth: 1, borderRadius: radius.lg, padding: spacing.md, gap: spacing.sm },
  demoRow: { flexDirection: "row", flexWrap: "wrap", gap: spacing.sm, justifyContent: "center" },
  demoChip: { borderWidth: 1, borderRadius: radius.pill, paddingHorizontal: spacing.md, paddingVertical: spacing.sm },
  legalArea: { gap: 6 },
  legalLink: { fontFamily: fonts.semibold, textDecorationLine: "underline" },
  deleteLink: { minHeight: 44, alignSelf: "center", paddingHorizontal: 10, flexDirection: "row",
    alignItems: "center", justifyContent: "center", gap: 5 },
  reviewerRow: { flexDirection: "row", alignSelf: "center", alignItems: "center", maxWidth: "100%", gap: spacing.sm },
  reviewAccess: {
    flexShrink: 1,
    alignSelf: "center",
    maxWidth: "100%",
    minHeight: 44,
    justifyContent: "center",
  },
  reviewPill: {
    minHeight: 39.6,
    borderWidth: 1,
    borderRadius: radius.pill,
    paddingHorizontal: spacing.md * 0.9,
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "center",
    gap: spacing.sm,
  },
  reviewAccessLabel: {
    flexShrink: 1,
    fontFamily: fonts.semibold,
    fontSize: fontSize.sm * 0.9,
    lineHeight: 16,
    textAlign: "center",
  },
});
