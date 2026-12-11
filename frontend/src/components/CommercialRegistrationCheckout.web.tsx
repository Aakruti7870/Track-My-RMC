import React, { useEffect, useRef, useState } from "react";
import { Pressable, View } from "react-native";
import { apiPublicPost, apiErrorDetail } from "@/src/api/client";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Card } from "@/src/components/ui/Card";
import { useTheme } from "@/src/theme/ThemeProvider";
import { spacing } from "@/src/theme/tokens";
import { cashfreeFactory } from "./CommercialLiveCheckout.web";
import { openRazorpayLive, type RazorpayLiveOrder } from "./RazorpayStandardCheckout.web";

const BASE = "/payments/cashfree/commercial-registration";
const WEBSITE = "https://trackmyrmc.com";
const names: Record<string,string> = {
  ESSENTIAL_1M:"Essential Monthly",
  PROFESSIONAL_3M:"Professional Quarterly",
  BUSINESS_6M:"Business Plus · 6 months",
  ENTERPRISE_12M:"Enterprise 360 Annual",
};
type Package = {sku:string;amount_minor:number};
type Provider = "cashfree" | "razorpay";
type Order = Package & {provider?:Provider;id:string;status:string;catalog_version:number;terms_version:string;terms_url:string;refund_url:string};
type Context = {provider?:Provider;environment:string;payment_available:boolean;catalog_version:number;packages:Package[];
  merchant:{name:string;address:string;terms_version:string;terms_url:string;refund_url:string}|null;order:Order|null;account_activated:boolean};
type Created = RazorpayLiveOrder | {provider?:"cashfree";id:string;environment:string;amount_minor:number;payment_session_id:string};

function policy(value:string) {
  try { return new URL(value).origin===WEBSITE; } catch { return false; }
}
function money(minor:number) {
  return (minor/100).toLocaleString("en-IN",{style:"currency",currency:"INR"});
}

export function CommercialRegistrationCheckout({token}:{token:string}) {
  if(process.env.EXPO_PUBLIC_COMMERCIAL_LIVE_CHECKOUT!=="true" ||
     typeof window==="undefined" || window.location.origin!==WEBSITE) return null;
  return <Checkout key={token} token={token}/>;
}
function Checkout({token}:{token:string}) {
  const {colors}=useTheme();
  const [context,setContext]=useState<Context|null>(null);
  const [order,setOrder]=useState<Order|null>(null);
  const [sku,setSku]=useState("ESSENTIAL_1M");
  const [accepted,setAccepted]=useState(false);
  const [busy,setBusy]=useState(false);
  const [notice,setNotice]=useState("");
  const active=useRef(true),inFlight=useRef(false);
  useEffect(()=>{active.current=true;return()=>{active.current=false;};},[]);
  const load=async()=>{
    const next=await apiPublicPost<Context>(BASE+"/context",{token});
    if(next.environment!=="production"||next.account_activated)throw new Error("Unexpected registration response");
    if(active.current){setContext(next);setOrder(next.order);setAccepted(false);}
  };
  const refresh=async()=>{
    if(inFlight.current)return;
    inFlight.current=true;setBusy(true);setNotice("");
    try{
      if(order){
        const response=await apiPublicPost<{order:Order|null;account_activated:boolean}>(BASE+"/status",{token});
        if(response.account_activated)throw new Error("Unexpected activation");
      }
      await load();
    }catch(error){if(active.current)setNotice(apiErrorDetail(error,"Registration billing unavailable. Verify your email again or contact support."));}
    finally{inFlight.current=false;if(active.current)setBusy(false);}
  };
  const selected=order??context?.packages.find(p=>p.sku===sku);
  const version=order?.catalog_version??context?.catalog_version;
  const terms=order?.terms_version??context?.merchant?.terms_version;
  const termsUrl=order?.terms_url??context?.merchant?.terms_url??"";
  const refundUrl=order?.refund_url??context?.merchant?.refund_url??"";
  const canPay=!!context?.payment_available && !!selected && typeof version==="number" &&
    !!terms && policy(termsUrl) && policy(refundUrl) && (!order||order.status==="PENDING");
  const pay=async()=>{
    if(inFlight.current||!canPay||!selected||!accepted||!terms||version===undefined)return;
    inFlight.current=true;setBusy(true);setNotice("");
    try{
      const created=await apiPublicPost<Created>(BASE+"/checkout",{token,sku:selected.sku,catalog_version:version,terms_version:terms,accepted:true});
      if(created.environment!=="production"||created.amount_minor!==selected.amount_minor)
        throw new Error("Unexpected payment response");
      if(!active.current)return;
      if(created.provider==="razorpay"){
        const proof=await openRazorpayLive(created,()=>{if(active.current)setNotice("Payment failed. Resume the same registration order.");},()=>active.current);
        if(!active.current)return;
        if(proof){
          const verified=await apiPublicPost<{id:string;signature_verified:boolean;payment_verified:boolean;account_activated:boolean}>(
            "/payments/razorpay/commercial-registration/verify-payment",{token,id:created.id,...proof});
          if(verified.id!==created.id||!verified.signature_verified||verified.account_activated)
            throw new Error("Unexpected registration verification");
        }
      }else{
        if(!created.payment_session_id)throw new Error("Unexpected Cashfree session");
        const factory=await cashfreeFactory();
        if(!active.current)return;
        await factory({mode:"production"}).checkout({paymentSessionId:created.payment_session_id,redirectTarget:"_modal"});
      }
      {
        if(active.current){
          const result=await apiPublicPost<{order:Order|null;account_activated:boolean}>(BASE+"/status",{token});
          if(result.account_activated||result.order?.id!==created.id)throw new Error("Unexpected registration order");
          setOrder(result.order);
          setNotice(result.order.status==="PAID_AWAITING_APPROVAL"?"Payment verified. Your plant is awaiting approval.":"Payment not confirmed or requires review.");
        }
      }
    }catch(error){if(active.current)setNotice(apiErrorDetail(error,"Payment status uncertain. Refresh the existing order before retrying."));}
    finally{
      if(active.current){try{await load();}catch{/* Existing order remains visible. */}}
      inFlight.current=false;if(active.current){setBusy(false);setAccepted(false);}
    }
  };
  return <Card style={{gap:spacing.sm}} testID="commercial-registration-checkout">
    <AppText variant="heading">First subscription payment</AppText>
    <AppText variant="caption">Verified email registration only. One plant subscription, prepaid. Payment does not activate the account or approve the plant.</AppText>
    <Button label={context?"Refresh registration payment":"Check payment availability"} variant="outline" loading={busy} onPress={()=>void refresh()}/>
    {order?<AppText variant="label">{names[order.sku]??order.sku} · {money(order.amount_minor)} · {order.status}</AppText>:null}
    {order?.status==="PAID_AWAITING_APPROVAL"?<AppText variant="body">Payment confirmed. TrackMyRMC must verify and approve your plant. Your subscription period starts after approved fulfillment.</AppText>:null}
    {order?.status==="REVIEW"?<AppText variant="bodyMuted">Financial review required. Do not pay again. Contact support.</AppText>:null}
    {context?.payment_available&&context.merchant&&(!order||order.status==="PENDING")?<View style={{gap:spacing.sm}}>
      <AppText variant="label">{context.merchant.name}</AppText>
      <AppText variant="caption">{context.merchant.address} · INR · GST not collected under the approved billing profile.</AppText>
      {context.packages.map(p=><Pressable key={p.sku} accessibilityRole="radio"
        accessibilityState={{checked:selected?.sku===p.sku,disabled:busy||!!order}} disabled={busy||!!order}
        onPress={()=>{setSku(p.sku);setAccepted(false);}}
        style={{padding:spacing.sm,borderWidth:1,borderRadius:8,borderColor:selected?.sku===p.sku?colors.brand:colors.border}}>
        <AppText variant="label">{names[p.sku]??p.sku} · {money(p.amount_minor)}</AppText>
      </Pressable>)}
      {selected?<AppText variant="title">Total {money(selected.amount_minor)}</AppText>:null}
      {policy(termsUrl)?<Button label="Commercial terms" variant="outline" onPress={()=>{window.open(termsUrl,"_blank","noopener,noreferrer");}}/>:null}
      {policy(refundUrl)?<Button label="Cancellation and refund policy" variant="outline" onPress={()=>{window.open(refundUrl,"_blank","noopener,noreferrer");}}/>:null}
      <Pressable accessibilityRole="checkbox" accessibilityState={{checked:accepted,disabled:busy}} disabled={busy}
        onPress={()=>setAccepted(v=>!v)}>
        <AppText variant="label">{accepted?"☑":"☐"} I accept the package, price, terms and cancellation/refund policy ({terms}).</AppText>
      </Pressable>
      <Button label={order?"Resume secure payment":(context.provider==="razorpay"?"Pay with Razorpay":"Pay with Cashfree")} disabled={!canPay||!accepted||busy} loading={busy} onPress={()=>void pay()}/>
    </View>:null}
    {context&&!context.payment_available?<AppText variant="bodyMuted">New registration payments are not available. Existing records can still be checked.</AppText>:null}
    {notice?<AppText variant="bodyMuted">{notice}</AppText>:null}
    <AppText variant="caption">Support: +91 74982 86760 · support@trackmyrmc.com</AppText>
  </Card>;
}
