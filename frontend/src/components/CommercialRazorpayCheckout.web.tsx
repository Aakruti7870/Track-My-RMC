import React, { useEffect, useRef, useState } from "react";
import { Pressable } from "react-native";
import { apiErrorDetail, apiPost } from "@/src/api/client";
import { useAuth } from "@/src/auth/AuthContext";
import { useGet } from "@/src/hooks/useApi";
import { AppText } from "@/src/components/ui/AppText";
import { Button } from "@/src/components/ui/Button";
import { Card } from "@/src/components/ui/Card";
import { useTheme } from "@/src/theme/ThemeProvider";
import { spacing } from "@/src/theme/tokens";

const BASE = "/payments/razorpay/test";
type Package = {sku:string;name:string;amount_minor:number};
type Pending = {id:string;sku:string;request_key:string;catalog_version:number;amount_minor:number;status:string};
type Context = {environment:string;plant_id:string;catalog_version:number;terms_version:string;packages:Package[];pending:Pending|null;verified?:{id:string;amount_minor:number;provider_payment_id:string;refund_verified:boolean}|null};
type Created = {id:string;order_id:string;amount:number;currency:string;key_id:string;environment:string};
type Proof = {razorpay_order_id:string;razorpay_payment_id:string;razorpay_signature:string};
type Result = {id:string;success:boolean;status:string;environment:string;entitlement_activated:boolean};
type Options = {key:string;order_id:string;amount:number;currency:"INR";name:string;description:string;
  handler:(proof:Proof)=>void;modal:{ondismiss:()=>void;confirm_close:boolean};theme:{color:string}};
type Razorpay = new (options:Options)=>{open():void;close():void;on(event:"payment.failed",handler:()=>void):void};
let scriptPromise: Promise<Razorpay>|null=null;
function loadRazorpay():Promise<Razorpay> {
  const browser=window as unknown as {Razorpay?:Razorpay};
  if(typeof browser.Razorpay==="function")return Promise.resolve(browser.Razorpay);
  if(scriptPromise)return scriptPromise;
  scriptPromise=new Promise<Razorpay>((resolve,reject)=>{
    const script=document.createElement("script");
    script.src="https://checkout.razorpay.com/v1/checkout.js";
    script.async=true;
    const timer=window.setTimeout(()=>fail(),15000);
    const fail=()=>{window.clearTimeout(timer);script.remove();reject(new Error("Razorpay Checkout could not load"));};
    script.onload=()=>{window.clearTimeout(timer);typeof browser.Razorpay==="function"?resolve(browser.Razorpay):fail();};
    script.onerror=fail;
    document.head.appendChild(script);
  }).catch(error=>{scriptPromise=null;throw error;});
  return scriptPromise;
}
function money(minor:number) {
  return (minor/100).toLocaleString("en-IN",{style:"currency",currency:"INR"});
}
export function CommercialRazorpayCheckout({plantId}:{plantId:string}) {
  const {token,user}=useAuth();
  if(process.env.EXPO_PUBLIC_COMMERCIAL_RAZORPAY_TEST!=="true"||!token||!user||!["owner","plant_owner"].includes(user.role))return null;
  return <Checkout key={user.id+":"+plantId} plantId={plantId} token={token}/>;
}
function Checkout({plantId,token}:{plantId:string;token:string}) {
  const {colors}=useTheme();
  const {data,refetch}=useGet<Context>(BASE+"/plants/"+encodeURIComponent(plantId));
  const [sku,setSku]=useState("ESSENTIAL_1M");
  const [accepted,setAccepted]=useState(false);
  const [busy,setBusy]=useState(false);
  const [notice,setNotice]=useState("");
  const active=useRef(true),inFlight=useRef(false);
  const retry=useRef<{sku:string;key:string;version:number;amount:number}|null>(null);
  const pendingProof=useRef<{id:string;proof:Proof}|null>(null);
  const modal=useRef<InstanceType<Razorpay>|null>(null);
  useEffect(()=>{active.current=true;return()=>{active.current=false;modal.current?.close();};},[]);
  useEffect(()=>{setAccepted(false);},[data?.catalog_version,data?.pending?.id]);
  if(data?.environment!=="test"||data.plant_id!==plantId)return null;
  const context=data;
  const selected=context.packages.find(p=>p.sku===(context.pending?.sku||retry.current?.sku||sku));
  const amount=context.pending?.amount_minor??retry.current?.amount??selected?.amount_minor;
  const version=context.pending?.catalog_version??retry.current?.version??context.catalog_version;
  const verify=async(id:string,proof:Proof)=>{
    pendingProof.current={id,proof};
    const result=await apiPost<Result>(BASE+"/verify-payment",token,{id,
      razorpay_order_id:proof.razorpay_order_id,razorpay_payment_id:proof.razorpay_payment_id,razorpay_signature:proof.razorpay_signature});
    if(result.environment!=="test"||result.id!==id||result.status!=="VERIFIED"||!result.success||result.entitlement_activated)
      throw new Error("Test payment not confirmed");
    pendingProof.current=null;retry.current=null;
    if(active.current)setNotice("Razorpay test payment captured and signature verified. No real subscription or promotion was activated.");
  };
  const run=async()=>{
    if(inFlight.current||!selected||amount===undefined||!accepted)return;
    inFlight.current=true;setBusy(true);setNotice("");
    try {
      const key=context.pending?.request_key??retry.current?.key??window.crypto.randomUUID();
      retry.current={sku:selected.sku,key,version,amount};
      const order=await apiPost<Created>(BASE+"/create-order",token,{plant_id:plantId,sku:selected.sku,request_key:key,
        catalog_version:version,terms_version:context.terms_version,accepted:true});
      if(order.environment!=="test"||order.currency!=="INR"||order.amount!==amount||
        !order.key_id.startsWith("rzp_test_")||!/^order_[A-Za-z0-9]+$/.test(order.order_id))throw new Error("Unexpected Razorpay test order");
      if(!active.current)return;
      const Razorpay=await loadRazorpay();
      if(!active.current)return;
      await new Promise<void>((resolve,reject)=>{
        let settled=false,verifying=false;
        const finish=(error?:Error)=>{if(settled)return;settled=true;modal.current=null;error?reject(error):resolve();};
        const checkout=new Razorpay({key:order.key_id,order_id:order.order_id,amount:order.amount,currency:"INR",
          name:"TrackMyRMC",description:"TEST ONLY - "+selected.name,theme:{color:"#3B82F6"},
          modal:{confirm_close:true,ondismiss:()=>{if(!verifying){if(active.current)setNotice("Checkout closed. Resume the same test order; no payment has been confirmed.");finish();}}},
          handler:(proof)=>{if(settled||verifying)return;verifying=true;
            if(!active.current){finish();return;}
            void verify(order.id,proof).then(()=>finish()).catch(()=>finish(new Error("Test payment verification pending. Retry verification; do not create a new order.")));
          }});
        modal.current=checkout;
        checkout.on("payment.failed",()=>{if(active.current&&!settled)setNotice("Test payment failed. Retry inside the checkout or close it to resume the same order.");});
        try{checkout.open();}catch{finish(new Error("Unable to open Razorpay test checkout"));}
      });
    }catch(error){if(active.current)setNotice(apiErrorDetail(error,"Test checkout unavailable. Resume the same order."));}
    finally{inFlight.current=false;if(active.current){setBusy(false);setAccepted(false);void refetch();}}
  };
  const recover=async()=>{
    if(inFlight.current||!context.pending)return;
    inFlight.current=true;setBusy(true);
    try{
      const result=await apiPost<Omit<Result,"success">>(BASE+"/orders/"+encodeURIComponent(context.pending.id)+"/reconcile",token);
      if(result.id!==context.pending.id||result.environment!=="test"||result.entitlement_activated)throw new Error("Unexpected test recovery result");
      if(result.status==="VERIFIED"){retry.current=null;pendingProof.current=null;if(active.current)setNotice("Test payment independently confirmed by Razorpay. No live entitlement activated.");}
      else if(active.current)setNotice("Test payment not yet captured. Resume the same order.");
    }catch(error){if(active.current)setNotice(apiErrorDetail(error,"Provider recovery unavailable. Do not create a duplicate order."));}
    finally{inFlight.current=false;if(active.current){setBusy(false);void refetch();}}
  };
  const retryVerification=async()=>{
    if(inFlight.current||!pendingProof.current)return;
    inFlight.current=true;setBusy(true);
    try{await verify(pendingProof.current.id,pendingProof.current.proof);}
    catch(error){if(active.current)setNotice(apiErrorDetail(error,"Test payment is not yet verified."));}
    finally{inFlight.current=false;if(active.current){setBusy(false);void refetch();}}
  };
  const verifyRefund=async()=>{
    const verified=context.verified;
    if(inFlight.current||!verified)return;
    inFlight.current=true;setBusy(true);setNotice("");
    try{
      const result=await apiPost<{id:string;environment:string;refund_verified:boolean;amount_minor:number;entitlement_activated:boolean}>(
        BASE+"/orders/"+encodeURIComponent(verified.id)+"/verify-refund",token);
      if(result.id!==verified.id||result.environment!=="test"||!result.refund_verified||
        result.amount_minor!==verified.amount_minor||result.entitlement_activated)throw new Error("Unexpected refund verification response");
      if(active.current)setNotice("Full test refund independently verified. No real funds or live entitlement were affected.");
    }catch(error){if(active.current)setNotice(apiErrorDetail(error,"Test refund not yet confirmed."));}
    finally{inFlight.current=false;if(active.current){setBusy(false);void refetch();}}
  };
  return <Card variant="muted" style={{gap:spacing.sm}} testID="commercial-razorpay-test">
    <AppText variant="heading">Razorpay Standard Checkout · Test only</AppText>
    <AppText variant="caption" color={colors.warning}>No real funds, invoices, plant approval or entitlement activation. Use Razorpay test payment details only.</AppText>
    {context.pending?<AppText variant="label">Existing test order · {context.pending.status}</AppText>:null}
    {context.packages.map(p=><Pressable key={p.sku} accessibilityRole="radio"
      accessibilityState={{checked:selected?.sku===p.sku,disabled:busy||!!context.pending||!!retry.current}}
      disabled={busy||!!context.pending||!!retry.current} onPress={()=>{setSku(p.sku);setAccepted(false);}}
      style={{padding:spacing.sm,borderWidth:1,borderRadius:8,borderColor:selected?.sku===p.sku?colors.brand:colors.border}}>
      <AppText variant="label">{p.name} · {money(p.amount_minor)}</AppText>
    </Pressable>)}
    {amount!==undefined?<AppText variant="title">Test total {money(amount)}</AppText>:null}
    <Pressable accessibilityRole="checkbox" accessibilityState={{checked:accepted,disabled:busy}}
      disabled={busy} onPress={()=>setAccepted(v=>!v)}>
      <AppText variant="label">{accepted?"☑":"☐"} I accept the test-only payment terms.</AppText>
    </Pressable>
    <Button label={context.pending?"Resume Razorpay test payment":"Pay with Razorpay (test)"} disabled={busy||!accepted||!selected||!!pendingProof.current} loading={busy} onPress={()=>void run()}/>
    {pendingProof.current?<Button label="Retry signature and capture verification" disabled={busy} variant="outline" onPress={()=>void retryVerification()}/>:null}
    {context.pending?<Button label="Check existing test payment" disabled={busy} variant="outline" onPress={()=>void recover()}/>:null}
    {context.verified?<>
      <AppText variant="label">Latest verified test payment · {money(context.verified.amount_minor)}</AppText>
      <AppText variant="caption">Payment ID: {context.verified.provider_payment_id}</AppText>
      <AppText variant="caption">{context.verified.refund_verified?"Full test refund verified.":"In Razorpay Test Mode, refund this test payment in the dashboard, then verify below."}</AppText>
      <Button label="Verify test refund" disabled={busy} variant="outline" onPress={()=>void verifyRefund()}/>
    </>:null}
    <Button label="Refresh test checkout" disabled={busy} variant="ghost" onPress={()=>void refetch()}/>
    {notice?<AppText variant="bodyMuted">{notice}</AppText>:null}
  </Card>;
}
