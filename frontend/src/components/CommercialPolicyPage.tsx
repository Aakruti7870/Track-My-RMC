import React from "react";
import { ScrollView, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { Link } from "expo-router";
import { AppText } from "@/src/components/ui/AppText";
import { Card } from "@/src/components/ui/Card";
import { useTheme } from "@/src/theme/ThemeProvider";
import { spacing } from "@/src/theme/tokens";

export function CommercialPolicyPage({refund}:{refund:boolean}) {
  const {colors}=useTheme();
  const insets=useSafeAreaInsets();
  const sections = refund ? [
    ["Scope","This policy applies to TrackMyRMC prepaid software subscriptions and plant visibility promotions, not physical concrete or delivery orders supplied by an RMC plant."],
    ["Cancellation requests","Email support@trackmyrmc.com with your registered email, plant or registration reference, payment reference and reason. Do not send card numbers, CVV, OTP or UPI PIN. Cancelling a request does not itself reverse a payment."],
    ["Refund eligibility","If a verified payment cannot be fulfilled, a registration is declined, or a duplicate or incorrect charge is confirmed, the support and finance team will assess the refund due. For an activated subscription or promotion, assessment includes the service already provided, the applicable accepted terms and applicable law. Nothing here limits statutory rights."],
    ["Approval and processing","Authorized financial reviewers verify the original payment and determine any full or partial refund. Approved payment provider refunds are sent back to the original payment method, not an alternate account. A request or provider acknowledgement is not proof of bank credit."],
    ["Processing time","The time for review depends on the facts and available payment evidence. Once initiated, standard provider refunds typically take several business days; the payment method and bank determine the final credit time. Contact support if the refund is delayed."],
    ["Disputes and service access","An unresolved refund or chargeback can place the affected commercial entitlement under review. Existing operational records are retained. Support can review the outcome with the payment provider. Do not initiate duplicate payments while an earlier payment is unresolved."],
  ] : [
    ["Commercial scope","TrackMyRMC offers prepaid software subscriptions and plant visibility promotions. These are separate from orders for physical RMC and delivery. The merchant identity, package, price, currency and applicable tax treatment are shown in checkout before acceptance."],
    ["Payment and renewal","Prices are quoted per plant in INR. Purchases are manual prepaid payments, not automatic recurring debits. The displayed package duration, price and terms version are recorded at checkout. A browser response alone is not proof of payment."],
    ["First registration","A verified registration payment does not approve a plant or activate an account. Plant approval and verified ownership are required. The purchased service period starts after approved fulfillment, not merely on payment submission."],
    ["Subscriptions and promotions","Package access and visibility are subject to the published package limits, plant eligibility and the accepted service period. The annual package is required for paid multi-role access. Promotional exposure is not a guarantee of enquiries, orders or revenue."],
    ["Invoices and records","Verified payments are recorded with the applicable merchant and tax profile. Invoices and refund records remain available as applicable. Never pay twice for an unresolved order."],
    ["Cancellation and refunds","Read the cancellation and refund policy before payment. Any request is reviewed against the original transaction, service delivery and applicable law. No term excludes mandatory legal rights."],
    ["Support","For commercial billing, contact support@trackmyrmc.com or +91 74982 86760."],
  ];
  return <View style={{flex:1,backgroundColor:colors.surface,paddingTop:insets.top}}>
    <ScrollView contentContainerStyle={{padding:spacing.lg,paddingBottom:96,gap:spacing.md}}>
      <Card style={{gap:spacing.sm}}>
        <AppText variant="caption" color={colors.brand}>TRACKMYRMC · COMMERCIAL BILLING</AppText>
        <AppText variant="title">{refund?"Cancellation and refund policy":"Commercial terms and conditions"}</AppText>
        <AppText variant="caption">Policy version 1.0.0</AppText>
      </Card>
      {sections.map(([title,body])=><Card key={title} style={{gap:spacing.sm}}><AppText variant="heading">{title}</AppText><AppText variant="bodyMuted">{body}</AppText></Card>)}
      <Link href={refund?"/commercial-terms":"/refund-policy"}><AppText color={colors.brand}>{refund?"Commercial terms":"Cancellation and refund policy"}</AppText></Link>
      <Link href="/terms"><AppText color={colors.brand}>General terms and conditions</AppText></Link>
      <Link href="/privacy"><AppText color={colors.brand}>Privacy policy</AppText></Link>
    </ScrollView>
  </View>;
}
