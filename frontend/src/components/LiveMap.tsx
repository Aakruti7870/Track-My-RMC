import React, { useEffect, useMemo, useRef } from "react";
import { Platform, StyleSheet, View, ViewStyle } from "react-native";
import { WebView } from "react-native-webview";

import { AppText } from "@/src/components/ui/AppText";
import { radius } from "@/src/theme/tokens";

const MAPS_KEY = process.env.EXPO_PUBLIC_GOOGLE_MAPS_KEY || "";

type LatLng = { lat: number; lng: number };
function serializeInlineJson(value: unknown): string {
  return JSON.stringify(value)
    .replace(/</g, "\\u003c")
    .replace(/>/g, "\\u003e")
    .replace(/&/g, "\\u0026")
    .replace(/\u2028/g, "\\u2028")
    .replace(/\u2029/g, "\\u2029");
}
function sameWindowOrigin(): string {
  if (typeof window === "undefined") return "";
  const origin = window.origin;
  return typeof origin === "string" && origin !== "null" ? origin : "";
}

/**
 * Live Google map for delivery tracking. Renders a real map (mixer marker,
 * site marker, route polyline) via the Maps JS API inside a WebView when a
 * client key is configured. GPS updates move existing markers without reloading
 * the Maps SDK, preserving the viewport and avoiding repeated map-load charges.
 */
export function LiveMap({
  origin,
  destination,
  mixer,
  polyline,
  ended,
  style,
}: {
  origin?: LatLng | null;
  destination?: LatLng | null;
  mixer?: LatLng | null;
  polyline?: string | null;
  ended?: boolean;
  style?: ViewStyle;
}) {
  const canRender = !!MAPS_KEY && !!destination && destination.lat != null && destination.lng != null;
  const native = useRef<WebView | null>(null);
  const frame = useRef<HTMLIFrameElement | null>(null);
  const payload = useMemo(() => ({kind:"tracking-update",destination,mixer,origin,polyline}),[destination,mixer,origin,polyline]);
  const latest = useRef(payload);
  latest.current=payload;
  const targetOrigin = sameWindowOrigin();
  const updateMap = () => {
    if (targetOrigin) frame.current?.contentWindow?.postMessage(latest.current, targetOrigin);
    native.current?.injectJavaScript(`window.updateTracking && window.updateTracking(${serializeInlineJson(latest.current)});true;`);
  };
  useEffect(() => {
    if (targetOrigin) frame.current?.contentWindow?.postMessage(payload, targetOrigin);
    native.current?.injectJavaScript(`window.updateTracking && window.updateTracking(${serializeInlineJson(payload)});true;`);
  },[payload, targetOrigin]);

  const html = useMemo(() => {
    if (!canRender) return "";
    const initial = serializeInlineJson(latest.current);
    const parentOrigin = serializeInlineJson(targetOrigin);
    return `<!DOCTYPE html><html><head><meta name="viewport" content="width=device-width, initial-scale=1">
<style>html,body,#map{height:100%;margin:0;padding:0;background:#eee}</style></head>
<body><div id="map"></div><script>
var map,siteMarker,mixerMarker,plantMarker,line,lastPoly=null,fit=false,lastRouteAt=0,routeBusy=false,latest=${initial},expectedOrigin=${parentOrigin};
function validPoint(p){return p&&typeof p.lat==='number'&&Number.isFinite(p.lat)&&typeof p.lng==='number'&&Number.isFinite(p.lng)}
window.updateTracking=function(data){
 if(!data||typeof data!=='object')return;
 latest=data;if(!map)return;
 if(validPoint(data.destination)){if(!siteMarker)siteMarker=new google.maps.Marker({map:map,title:'Delivery site'});siteMarker.setPosition({lat:data.destination.lat,lng:data.destination.lng})}
 if(validPoint(data.mixer)){if(!mixerMarker)mixerMarker=new google.maps.Marker({map:map,title:'Transit mixer'});mixerMarker.setPosition({lat:data.mixer.lat,lng:data.mixer.lng});mixerMarker.setMap(map)}else if(mixerMarker)mixerMarker.setMap(null);
 if(validPoint(data.origin)){if(!plantMarker)plantMarker=new google.maps.Marker({map:map,title:'Origin plant'});plantMarker.setPosition({lat:data.origin.lat,lng:data.origin.lng});plantMarker.setMap(map)}else if(plantMarker)plantMarker.setMap(null);
 var encoded=typeof data.polyline==='string'&&data.polyline?data.polyline:null;
 if(encoded!==lastPoly){
  if(line){line.setMap(null);line=null;}
  lastPoly=encoded;
  if(encoded&&google.maps.geometry)line=new google.maps.Polyline({path:google.maps.geometry.encoding.decodePath(encoded),map:map,strokeColor:'#F18A20',strokeWeight:5});
 }
 if(validPoint(data.mixer)&&validPoint(data.destination)&&!encoded&&!routeBusy&&Date.now()-lastRouteAt>60000){
  routeBusy=true;lastRouteAt=Date.now();
  new google.maps.DirectionsService().route({origin:{lat:data.mixer.lat,lng:data.mixer.lng},destination:{lat:data.destination.lat,lng:data.destination.lng},travelMode:'DRIVING'},function(result,status){
    routeBusy=false;if(!lastPoly&&status==='OK'&&result.routes[0]){if(line)line.setMap(null);line=new google.maps.Polyline({path:result.routes[0].overview_path,map:map,strokeColor:'#F18A20',strokeWeight:5});}
  });
 }
 if(!fit&&validPoint(data.destination)){var bounds=new google.maps.LatLngBounds();bounds.extend({lat:data.destination.lat,lng:data.destination.lng});if(validPoint(data.origin))bounds.extend({lat:data.origin.lat,lng:data.origin.lng});if(validPoint(data.mixer))bounds.extend({lat:data.mixer.lat,lng:data.mixer.lng});map.fitBounds(bounds,50);fit=true;}
};
window.addEventListener('message',function(event){if(event.source===window.parent&&(!expectedOrigin||event.origin===expectedOrigin)&&event.data&&typeof event.data==='object'&&event.data.kind==='tracking-update')window.updateTracking(event.data)});
function init(){
 map=new google.maps.Map(document.getElementById('map'),{center:latest.destination,zoom:13,gestureHandling:'cooperative'});
 window.updateTracking(latest);
}
function mapFailed(){document.body.innerHTML='<div style="display:flex;height:100%;align-items:center;justify-content:center;font-family:sans-serif;color:#888;padding:16px;text-align:center">The map could not load. Your recorded trip details remain available below.</div>';};
window.gm_authFailure=mapFailed;
setTimeout(function(){if(!map)mapFailed()},15000);
</script>
<script async onerror="mapFailed()" src="https://maps.googleapis.com/maps/api/js?key=${encodeURIComponent(MAPS_KEY)}&libraries=geometry&loading=async&callback=init"></script>
</body></html>`;
  }, [canRender, targetOrigin]);
  const source = useMemo(() => ({html}),[html]);

  if (!canRender) {
    return (
      <View style={[styles.wrap,style,{padding:16,minHeight:80}]}><AppText>{!MAPS_KEY ? "The map is currently unavailable." : "The delivery site has no map coordinates."} {ended ? "Tracking ended." : "Recorded trip details are shown below."}</AppText></View>
    );
  }

  // react-native-web has no WebView — render a real iframe on web, WebView on native.
  if (Platform.OS === "web") {
    return (
      <View style={[styles.wrap, style]}>
        {React.createElement("iframe", {
          ref:frame,
          onLoad:updateMap,
          title:"Live delivery tracking",
          // @ts-ignore — raw DOM element under react-native-web
          "data-testid": "live-map",
          srcDoc: html,
          style: { border: 0, width: "100%", height: "100%", minHeight: 0, flex: 1 },
        })}
      </View>
    );
  }

  return (
    <View style={[styles.wrap, style]}>
      <WebView
        ref={native}
        onLoadEnd={updateMap}
        testID="live-map"
        originWhitelist={["*"]}
        source={source}
        style={{ flex: 1, backgroundColor: "transparent" }}
        scrollEnabled={false}
        javaScriptEnabled
        domStorageEnabled
      />
    </View>
  );
}

const styles = StyleSheet.create({
  wrap: { borderRadius: radius.lg, overflow: "hidden", minHeight: 240 },
});
