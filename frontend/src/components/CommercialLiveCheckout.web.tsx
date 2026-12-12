import React, { useEffect, useRef, useState } from "react";
import { Pressable, View } from "react-native";
import { apiErrorDetail, apiGet, apiPost } from "@/src/api/client";
import { useAuth } from "@/src/auth/AuthContext";
import { useGet } from "@/src/hooks/useApi";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Card } from "@/src/components/ui/Card";
import { useTheme } from "@/src/theme/ThemeProvider";
import { spacing } from "@/src/theme/tokens";
import { openRazorpayLive, type RazorpayLiveOrder } from "./RazorpayStandardCheckout.web";

const BASE = "/payments/cashfree/commercial-live";
const WEBSITE = "https://trackmyrmc.com";
type Package = { sku: string; name: string; amount_minor: number };
type Quote = { sku: string; key: string; version: number; amount: number; terms: string };
type Provider = "cashfree" | "razorpay";
type Order = { provider?: Provider; id: string; sku: string; request_key: string; status: string; amount_minor: number; catalog_version: number; terms_version: string; terms_url: string; refund_url: string };
type Refund = { id: string; amount_minor: number; status: string };
type History = { provider?: Provider; id: string; sku: string; amount_minor: number; status: string; invoice_number: string | null; email_status: string | null; refund_review: boolean; refunds: Refund[] };
type Context = { provider?: Provider; can_purchase: boolean; environment: string; plant_id: string; seller: string; seller_address: string; terms_version: string; terms_url: string; refund_url: string; catalog_version: number;
  packages: Package[]; pending: Order | null; other_pending: boolean; promotion_cycle: { cycle_number: number; used_days: number[] }; tax_minor: number; tax_mode: string };
type Created = RazorpayLiveOrder | { provider?: "cashfree"; id: string; environment: string; payment_session_id: string; amount_minor: number };
type Result = { id: string; status: string; environment: string; invoice_number: string | null; email_status: string | null; refund_review: boolean; entitlement_activated: boolean };
type Invoice = { payment_provider?: Provider; provider_order_id?: string; document_type: string; invoice_number: string; issued_at: string; seller_name: string; seller_address: string; buyer_name: string; buyer_address: string; buyer_email: string; sku: string; currency: string; subtotal_minor: number; gst_minor: number; total_minor: number; payment_id: string; gateway_order_id: string; starts_at: string; ends_at: string; catalog_version: number; terms_version: string };
type CashfreeFactory = (options: { mode: "production" }) => { checkout(options: { paymentSessionId: string; redirectTarget: "_modal" }): Promise<unknown> };
let scriptPromise: Promise<CashfreeFactory> | null = null;

export function cashfreeFactory(): Promise<CashfreeFactory> {
  const browser = window as unknown as { Cashfree?: CashfreeFactory };
  if (typeof browser.Cashfree === "function") return Promise.resolve(browser.Cashfree);
  if (scriptPromise) return scriptPromise;
  scriptPromise = new Promise<CashfreeFactory>((resolve, reject) => {
    const script = document.createElement("script");
    script.src = "https://sdk.cashfree.com/js/v3/cashfree.js";
    script.async = true;
    const timer = window.setTimeout(() => fail(), 15000);
    const fail = () => { window.clearTimeout(timer); script.remove(); reject(new Error("Hosted payment could not load. Reconcile your order before retrying.")); };
    script.onload = () => { window.clearTimeout(timer); typeof browser.Cashfree === "function" ? resolve(browser.Cashfree) : fail(); };
    script.onerror = fail;
    document.head.appendChild(script);
  }).catch(error => { scriptPromise = null; throw error; });
  return scriptPromise;
}

function money(minor: number) {
  return "₹" + (minor / 100).toLocaleString("en-IN", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
}
function date(value: string) {
  return new Date(value).toLocaleString("en-IN", { timeZone: "Asia/Kolkata" }) + " IST";
}
function policyUrl(value: string) {
  try { const url = new URL(value); return url.origin === WEBSITE && url.protocol === "https:"; } catch { return false; }
}
function downloadInvoice(invoice: Invoice) {
  if (invoice.document_type !== "COMMERCIAL_INVOICE" || invoice.currency !== "INR" ||
    invoice.gst_minor !== 0 || !/^TMR-\d{2}-\d{8}$/.test(invoice.invoice_number)) {
    throw new Error("Invalid commercial invoice");
  }
  // Text-only rendering prevents invoice fields from becoming executable HTML.
  const doc = document.implementation.createHTMLDocument("TrackMyRMC " + invoice.invoice_number);
  const style = doc.createElement("style");
  style.textContent = "body{font:15px Arial,sans-serif;max-width:780px;margin:50px auto;padding:24px;color:#16232a}h1{font-size:26px}dl{display:grid;grid-template-columns:180px 1fr;gap:12px}dt{font-weight:bold}dd{margin:0;overflow-wrap:anywhere}footer{border-top:1px solid #ddd;padding-top:16px}@media print{body{margin:0;padding:15px}}";
  doc.head.appendChild(style);
  const heading = doc.createElement("h1"); heading.textContent = "TrackMyRMC · Commercial invoice"; doc.body.appendChild(heading);
  const list = doc.createElement("dl");
  const fields = [["Invoice",invoice.invoice_number],["Issued",date(invoice.issued_at)],["Seller",invoice.seller_name],["Seller address",invoice.seller_address],["Buyer",invoice.buyer_name],["Buyer address",invoice.buyer_address],["Billing email",invoice.buyer_email],["Package",invoice.sku],["Service starts",date(invoice.starts_at)],["Service ends",date(invoice.ends_at)],["Subtotal",money(invoice.subtotal_minor)],["GST collected",money(invoice.gst_minor)],["Amount paid",money(invoice.total_minor)],["Provider payment",invoice.payment_id],["Payment provider",invoice.payment_provider??"cashfree"],["Provider order",invoice.provider_order_id??invoice.gateway_order_id],["Price version",String(invoice.catalog_version)],["Terms version",invoice.terms_version]];
  for (const [label,value] of fields) {
    const dt=doc.createElement("dt");dt.textContent=label;const dd=doc.createElement("dd");dd.textContent=value;list.append(dt,dd);
  }
  doc.body.appendChild(list);
  const footer=doc.createElement("footer");footer.textContent="Ordinary commercial invoice — not a GST tax invoice. GST not collected. Payment independently verified. Support: +91 74982 86760 / support@trackmyrmc.com. Print or save as PDF using your browser.";doc.body.appendChild(footer);
  const url=URL.createObjectURL(new Blob(["<!doctype html>"+doc.documentElement.outerHTML],{type:"text/html;charset=utf-8"}));
  const link=document.createElement("a");link.href=url;link.download=invoice.invoice_number+".html";document.body.appendChild(link);link.click();link.remove();
  window.setTimeout(()=>URL.revokeObjectURL(url),1000);
}

// No live button appears in native Android/iOS or on a non-approved origin.
// A release build flag alone does not enable server-side checkout.
export function CommercialLiveCheckout({ plantId }: { plantId: string }) {
  const { token, user } = useAuth();
  if (process.env.EXPO_PUBLIC_COMMERCIAL_LIVE_CHECKOUT !== "true" ||
      typeof window === "undefined" || window.location.origin !== WEBSITE || !token || !user) return null;
  return <Checkout key={user.id + ":" + plantId} plantId={plantId} token={token} />;
}

function Checkout({ plantId, token }: { plantId: string; token: string }) {
  const { colors } = useTheme();
  const { data, refetch } = useGet<Context>(BASE + "/plants/" + encodeURIComponent(plantId));
  const history=useGet<{orders: History[]}>(BASE + "/plants/" + encodeURIComponent(plantId) + "/history");
  const [sku,setSku]=useState("");
  const [accepted,setAccepted]=useState(false);
  const [busy,setBusy]=useState(false);
  const [notice,setNotice]=useState("");
  const [result,setResult]=useState<Result|null>(null);
  const retry=useRef<Quote|null>(null);
  const active=useRef(true);
  const inFlight=useRef(false);
  useEffect(()=>{active.current=true;return()=>{active.current=false;};},[]);
  useEffect(()=>{setAccepted(false);},[data?.catalog_version,data?.terms_version,data?.pending?.id]);
  const context=data?.environment==="production" && data.plant_id===plantId &&
    data.tax_mode==="UNREGISTERED_APPROVED" && data.tax_minor===0 ? data : null;
  const available=(p:Package)=>!p.sku.startsWith("PROMOTION_") ||
    !context?.promotion_cycle.used_days.includes(Number(p.sku.replace("PROMOTION_","").replace("D","")));
  const selected=context?.packages.find(p=>p.sku===(context.pending?.sku||retry.current?.sku||sku))||context?.packages.find(available);
  const pending=context?.pending;
  const amount=pending?.amount_minor??retry.current?.amount??selected?.amount_minor;
  const version=pending?.catalog_version??retry.current?.version??context?.catalog_version;
  const terms=pending?.terms_version??retry.current?.terms??context?.terms_version;
  const termsUrl=pending?.terms_url??context?.terms_url??"";
  const refundUrl=pending?.refund_url??context?.refund_url??"";
  const canPurchase=context?.can_purchase===true && !!selected && (available(selected)||!!pending) && amount!==undefined && version!==undefined && !!terms && policyUrl(termsUrl) && policyUrl(refundUrl);

  const reconcile=async(id:string)=>{
    const res=await apiPost<Result>(BASE+"/orders/"+encodeURIComponent(id)+"/reconcile",token);
    if(res.environment!=="production"||res.id!==id)throw new Error("Unexpected reconciliation response");
    if(active.current){
      setResult(res);
      if(res.status==="VERIFIED"&&res.invoice_number){
        retry.current=null;
        setNotice(res.refund_review?"Verified payment is under financial review.":"Payment verified. Your commercial invoice is available.");
      }else if(res.status==="REFUNDED_UNFULFILLED"){
        retry.current=null;
        setNotice("The provider confirmed the full refund. No package was activated. You may start a new order after refreshing billing.");
      }else setNotice("Payment not yet confirmed. Check the existing order or contact billing support.");
    }
  };
  const run=async(existingId?:string)=>{
    if(inFlight.current||(!existingId&&(!context||context.other_pending||pending?.status==="REVIEW"||!accepted||!canPurchase||!selected||amount===undefined||version===undefined||!terms)))return;
    inFlight.current=true;setBusy(true);setNotice("");
    try{
      if(existingId)await reconcile(existingId);
      else if(selected&&amount!==undefined&&version!==undefined&&terms){
        const key=pending?.request_key||retry.current?.key||window.crypto.randomUUID();
        retry.current={sku:selected.sku,key,version,amount,terms};
        const created=await apiPost<Created>(BASE+"/checkout",token,{plant_id:plantId,sku:selected.sku,idempotency_key:key,catalog_version:version,terms_version:terms,accepted:true});
        if(created.environment!=="production"||created.amount_minor!==amount)throw new Error("Unexpected checkout response");
        if(!active.current)return;
        if(created.provider==="razorpay"){
          const proof=await openRazorpayLive(created,()=>{if(active.current)setNotice("Payment failed. Retry only the same order.");},()=>active.current);
          if(!active.current)return;
          if(proof){
            const verified=await apiPost<{id:string;signature_verified:boolean;payment_verified:boolean}>(
              "/payments/razorpay/commercial-live/verify-payment",token,{id:created.id,...proof});
            if(verified.id!==created.id||!verified.signature_verified)throw new Error("Invalid payment verification result");
          } else setNotice("Checkout closed. Checking the existing payment.");
          await reconcile(created.id);
        }else{
          if(!created.payment_session_id)throw new Error("Unexpected Cashfree session");
          const factory=await cashfreeFactory();
          if(!active.current)return;
          try{await factory({mode:"production"}).checkout({paymentSessionId:created.payment_session_id,redirectTarget:"_modal"});}
          finally{if(active.current)await reconcile(created.id);}
        }
      }
    }catch(error){
      if(active.current)setNotice(apiErrorDetail(error,"Payment status uncertain. Refresh the same order before retrying."));
    }finally{
      inFlight.current=false;
      if(active.current){setBusy(false);setAccepted(false);void refetch();void history.refetch();}
    }
  };
  const download=async(id:string)=>{
    if(inFlight.current)return;
    inFlight.current=true;setBusy(true);
    try{const invoice=await apiGet<Invoice>(BASE+"/orders/"+encodeURIComponent(id)+"/invoice",token);if(active.current)downloadInvoice(invoice);}
    catch(error){if(active.current)setNotice(apiErrorDetail(error,"Invoice unavailable. Please try again."));}
    finally{inFlight.current=false;if(active.current)setBusy(false);}
  };
  const orders=history.data?.orders??[];
  if(!context&&orders.length===0)return null;
  return <Card style={{gap:spacing.sm}} testID="commercial-cashfree-live">
    <AppText variant="heading">Commercial billing</AppText>
    {context?.can_purchase?<View style={{gap:spacing.sm}}>
      <AppText variant="label">Merchant: {context.seller}</AppText>
      <AppText variant="caption">{context.seller_address}</AppText>
      <AppText variant="caption">Manual prepaid purchase · Per plant · INR · No GST collected under the approved billing profile.</AppText>
      {context.other_pending?<AppText variant="bodyMuted">Another authorized payer has an unresolved order for this plant. Contact support before starting a new payment.</AppText>:null}
      {pending?<AppText variant="label">Existing order · {pending.status}</AppText>:null}
      {pending?<AppText variant="caption">Closing checkout does not cancel the provider order. Check or resume the same payment; contact support if you need to change the package.</AppText>:null}
      <AppText variant="caption">Promotion cycle {context.promotion_cycle.cycle_number} · {context.promotion_cycle.used_days.length}/3 packages used</AppText>
      {context.packages.map(p=><Pressable key={p.sku} accessibilityRole="radio"
        accessibilityState={{checked:selected?.sku===p.sku,disabled:busy||!available(p)||!!pending||!!retry.current}}
        disabled={busy||!available(p)||!!pending||!!retry.current}
        onPress={()=>{setSku(p.sku);setAccepted(false);setResult(null);}}
        style={{padding:spacing.sm,borderWidth:1,borderRadius:8,borderColor:selected?.sku===p.sku?colors.brand:colors.border}}>
        <AppText variant="label">{p.name} · {money(p.amount_minor)}</AppText>
        {!available(p)?<AppText variant="caption">Used in this promotion cycle</AppText>:null}
      </Pressable>)}
      {amount!==undefined?<><AppText variant="caption">Total payable · Price version {version}</AppText><AppText variant="title">{money(amount)}</AppText></>:null}
      {policyUrl(termsUrl)?<Button label="Read commercial terms" variant="outline" onPress={()=>{window.open(termsUrl,"_blank","noopener,noreferrer");}}/>:null}
      {policyUrl(refundUrl)?<Button label="Read cancellation and refund policy" variant="outline" onPress={()=>{window.open(refundUrl,"_blank","noopener,noreferrer");}}/>:null}
      <Pressable accessibilityRole="checkbox" accessibilityState={{checked:accepted,disabled:busy}} disabled={busy}
        onPress={()=>setAccepted(v=>!v)} style={{paddingVertical:spacing.sm}}>
        <AppText variant="label">{accepted?"☑":"☐"} I accept the displayed package, price, terms and refund policy ({terms}).</AppText>
      </Pressable>
      <Button label={pending?"Resume secure checkout":(context.provider==="razorpay"?"Pay with Razorpay":"Pay with Cashfree")} disabled={busy||!accepted||!canPurchase||context.other_pending||pending?.status==="REVIEW"} loading={busy} onPress={()=>{void run();}}/>
      {pending?<Button label="Reconcile existing payment" variant="outline" disabled={busy} onPress={()=>{void run(pending.id);}}/>:null}
    </View>:<AppText variant="bodyMuted">{context ? "Only the registered plant owner can purchase packages. Your previous orders remain accessible below." : "New checkout is unavailable. Previously issued invoices remain accessible."}</AppText>}
    <Button label="Refresh billing" variant="ghost" disabled={busy} onPress={()=>{void refetch();void history.refetch();}}/>
    {notice?<AppText variant="bodyMuted">{notice}</AppText>:null}
    {result?.invoice_number?<Button label={"Download "+result.invoice_number} variant="outline" disabled={busy} onPress={()=>{void download(result.id);}}/>:null}
    {orders.map(order=><View key={order.id} style={{gap:spacing.xs,borderTopWidth:1,borderColor:colors.border,paddingTop:spacing.sm}}>
      <AppText variant="label">{order.sku} · {money(order.amount_minor)}</AppText>
      <AppText variant="caption">{order.status} · {order.provider==="razorpay"?"Razorpay":"Cashfree"} · Email: {order.email_status??"Not queued"}{order.refund_review?" · Financial review":""}</AppText>
      {order.refunds.map(refund=><AppText key={refund.id} variant="caption">Refund · {money(refund.amount_minor)} · {refund.status}</AppText>)}
      {order.invoice_number?<Button label={"Download "+order.invoice_number} variant="outline" disabled={busy} onPress={()=>{void download(order.id);}}/>:null}
      {order.status!=="VERIFIED"&&order.status!=="REFUNDED_UNFULFILLED"?<Button label="Check payment" variant="ghost" disabled={busy} onPress={()=>{void run(order.id);}}/>:null}
    </View>)}
    <AppText variant="caption">Billing support: +91 74982 86760 · support@trackmyrmc.com</AppText>
  </Card>;
}
