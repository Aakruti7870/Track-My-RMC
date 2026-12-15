// Real browser and UI with synthetic API responses; no deployed service access.
import { chromium } from '@playwright/test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';
// HTTP is restricted to the synthetic local fixture; unexpected origins are rejected below.
const origin='http://localhost:4175', api='http://localhost:8000';
const server=spawn(process.execPath,['node_modules/vite/bin/vite.js','--host','localhost','--port','4175','--strictPort'],{
  env:{...process.env,VITE_API_URL:api},stdio:'pipe',
});
let logs='',browser;
server.stdout.on('data',data=>{logs+=data;});server.stderr.on('data',data=>{logs+=data;});
try {
  let ready=false;
  for(let i=0;i<100;i++){
    if(server.exitCode!==null)throw Error(logs);
    try{ready=(await fetch(origin+'/admin/')).ok;}catch{/* starting */}
    if(ready)break;await delay(100);
  }
  assert(ready,'Preview unavailable: '+logs);
  browser=await chromium.launch({headless:true,...(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE?{executablePath:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE}:{})});
  for(const [width,blockedStorage,failedLogout] of [[390,true,true],[1440,false,false]]){
    const context=await browser.newContext({viewport:{width,height:1000},reducedMotion:'reduce'});
    if(blockedStorage)await context.addInitScript(()=>{
      Object.defineProperty(window,'sessionStorage',{get(){throw new DOMException('Storage blocked','SecurityError');}});
    });
    const page=await context.newPage(),errors=[];page.on('pageerror',e=>errors.push(e.message));
    let plantFails=true,delayPlants=false,releasePlants,currentEmail='',rememberedEmail='';
    const sessionPermissions=['user.view','plant.view','plant_owners.manage','order.view','support.manage','payment.view'];
    const channels=[];const importedPhones=new Set();let importCalls=0;let rejectNextBroadcast=true;
    let syntheticRefundRequested=false;
    let registeredManual=false;const addedStaff=[];let stepUpVerified=false;let inviteRecord=null;let driverWrites=0;let locationSearches=0;let pageTwoSearches=0;
    const catalogSkus=['ESSENTIAL_1M','PROFESSIONAL_3M','BUSINESS_6M','ENTERPRISE_12M','PROMOTION_7D','PROMOTION_15D','PROMOTION_30D'];
    let catalogVersion=1,catalogPrices=[999900,2599900,4499900,7999900,49900,89900,149900];
    let catalogReadFails=true,catalogWrites=0;
    const consentByPhone=new Map();
    const campaigns=[{id:'synthetic-campaign',name:'Test Release Campaign',segment:'Regional Builders',
      template:'synthetic_approved_template',status:'DRAFT'}];
    await page.route('**/*',async route=>{
      const url=new URL(route.request().url());if(url.origin===origin)return route.continue();
      assert.equal(url.origin,api,'Unexpected external request');const path=url.pathname;
      const reply=json=>route.fulfill({json});
      if(path.endsWith('/otp/send'))return reply({status:'EMAIL_OTP_SENT'});
      if(path.endsWith('/auth/login')){currentEmail=route.request().postDataJSON().email;return reply({challenge_token:'synthetic-challenge'});}
      if(path.endsWith('/verify-totp'))return reply({token:'synthetic-token-'+currentEmail,user:{id:currentEmail,email:currentEmail,role:'central_admin',full_name:'Fixture Support Account'}});
      if(path.endsWith('/auth/session/remember')) {
        assert.equal(route.request().headers().authorization,'Bearer synthetic-token-'+currentEmail);
        rememberedEmail=currentEmail;
        return reply({success:true});
      }
      if(path.endsWith('/auth/session')) {
        if(!rememberedEmail)return route.fulfill({status:401,json:{message:'Sign in to continue'}});
        return reply({token:'synthetic-token-'+rememberedEmail,user:{id:rememberedEmail,email:rememberedEmail,role:'central_admin'},permissions:sessionPermissions});
      }
      if(path.endsWith('/auth/me'))return reply({permissions:sessionPermissions});
      if(path==='/api/control-center/capabilities')return reply({permissions:sessionPermissions});
      if(path==='/api/plant-plans/launch-catalog'&&route.request().method()==='GET'){
        if(catalogReadFails)return route.fulfill({status:503,json:{message:'Synthetic catalog unavailable'}});
        const items=catalogSkus.map((sku,i)=>({sku,amount_minor:catalogPrices[i]}));
        return reply({catalog_version:catalogVersion,checkout_available:false,plans:items.slice(0,4),promotions:items.slice(4)});
      }
      if(path==='/api/control-center/commercial-catalog'&&route.request().method()==='POST'){
        assert.equal(route.request().headers().authorization,'Bearer synthetic-token-'+currentEmail);
        if(!stepUpVerified)return route.fulfill({status:403,json:{message:'Recent authenticator verification is required for this action'}});
        const body=route.request().postDataJSON();
        assert.equal(body.expected_version,catalogVersion);
        assert.deepEqual(body.prices,[999900,2599900,4499900,7999900,49900,89900,150000]);
        assert.equal(body.reason,'Synthetic promotion price revision');
        catalogPrices=[...body.prices];catalogVersion++;catalogWrites++;
        return reply({catalog_version:catalogVersion,checkout_available:false});
      }
      if(path.endsWith('/summary'))return reply({kpis:[{label:'Onboarding Requests',value:1}]});
      if(path==='/api/control-center/whatsapp/stats')return reply({counts:{conversations:0,unread:0,incoming_today:0},replies_enabled:false});
      if(path==='/api/control-center/whatsapp/chats')return reply({threads:[]});
      if(path==='/api/notifications')return reply({items:[{id:'admin-notice-1',event:'plant_onboarding',title:'Plant onboarding request received',body:'Synthetic approval notice',read:false,created_at:'2026-11-10T01:00:00Z'}],unread:1});
      if(path==='/api/notifications/read-all')return reply({success:true,updated:1});
      if(path==='/api/control-center/plant-onboarding/resolve-map')return reply({query:'Synthetic Concrete'});
      if(path==='/api/control-center/plant-onboarding'){
        if(!stepUpVerified)return route.fulfill({status:403,json:{message:'Recent authenticator verification is required for this action'}});
        const body=route.request().postDataJSON();
        assert.equal(body.plant_name,'Manual CI Plant');assert.equal(body.address,'Synthetic batching plant address');
        assert.equal(body.lat,19.02);assert.equal(body.lng,73.12);assert.equal(body.confirm_location,true);
        assert.equal(body.place_id,undefined);assert.equal(body.email,'manual-owner@example.invalid');
        registeredManual=true;return reply({success:true,plant_id:'manual-ci-plant',owner_id:'manual-ci-owner'});
      }
      if(path==='/api/control-center/plants/manual-ci-plant/master'){
        assert(registeredManual);
        return reply({plant:{id:'manual-ci-plant',name:'Manual CI Plant',code:'MANUAL-CI',city:'Panvel',state:'Maharashtra',
          address:'Synthetic batching plant address',owner_name:'Manual CI Owner',owner_email:'manual-owner@example.invalid',
          owner_active:true,active:true,google_place_id:null,onboarding_approved:true,staff_count:addedStaff.length},staff:addedStaff});
      }
      if(path==='/api/control-center/plants/manual-ci-plant/commercial-payments'){
        assert(registeredManual);
        assert.equal(route.request().headers().authorization,'Bearer synthetic-token-'+currentEmail);
        if(!stepUpVerified)return route.fulfill({status:403,json:{message:'Recent authenticator verification is required for this action'}});
        return reply({orders:[{id:'fixture-commercial-order',sku:'ENTERPRISE_12M',amount_minor:7999900,status:'VERIFIED',
          created_at:'2026-12-11T01:00:00Z',verified_at:'2026-12-11T01:01:00Z',invoice_number:'TMR-26-00000001',
          refund_review:true,email_status:'ACCEPTED',refunds:[{id:'fixture-refund',amount_minor:49900,status:'SUCCESS',last_checked_at:'2026-12-11T01:02:00Z'}]}]});
      }
      if(path==='/api/control-center/commercial-refunds/plant/manual-ci-plant/fixture-commercial-order'){
        assert.equal(route.request().headers().authorization,'Bearer synthetic-token-'+currentEmail);
        if(!stepUpVerified)return route.fulfill({status:403,json:{message:'Recent authenticator verification is required for this action'}});
        if(route.request().method()==='POST'){
          assert.deepEqual(route.request().postDataJSON(),{amount_minor:12345,reason:'Synthetic refund request'});
          syntheticRefundRequested=true;
          return reply({id:'fixture-refund-request',status:'REQUESTED'});
        }
        return reply({verified:true,payment_status:'VERIFIED',paid_minor:7999900,remaining_minor:7950000,
          execution_enabled:false,requests:syntheticRefundRequested?[{id:'fixture-refund-request',
            amount_minor:12345,status:'REQUESTED',reason:'Synthetic refund request',decision_reason:null,
            merchant_refund_id:'fixture-request',provider_refund_id:null,provider_status:null,refund_arn:null,can_decide:false}]:[]});
      }
      if(path==='/api/control-center/plants/manual-ci-plant/commercial-payments/fixture-commercial-order/reconcile'){
        assert.equal(route.request().method(),'POST');
        assert.equal(route.request().headers().authorization,'Bearer synthetic-token-'+currentEmail);
        assert.equal(route.request().postDataJSON().reason,'Synthetic provider review');
        if(!stepUpVerified)return route.fulfill({status:403,json:{message:'Recent authenticator verification is required for this action'}});
        return reply({success:true});
      }
      if(path==='/api/control-center/plants/manual-ci-plant/staff/invitations'){
        const body=route.request().postDataJSON();assert(registeredManual);
        assert.equal(body.role,'dispatcher');assert.equal(body.email,'manual-dispatch@example.invalid');assert(body.reason.length>=10);
        addedStaff.push({user_id:'manual-ci-dispatch',name:body.full_name,email:body.email,role:body.role,active:false,employment_status:'PENDING'});
        return reply({success:true,status:'PENDING'});
      }
      if(path==='/api/control-center/plant-acquisition/invites'){
        if(route.request().method()==='POST'){
          assert.equal(inviteRecord,null);
          assert.deepEqual(route.request().postDataJSON(),{key:'place:ChIJ_synthetic',name:'Synthetic Concrete',phone:'+919000000002',consent_confirmed:true,resume:false});
          inviteRecord={key:'place:ChIJ_synthetic',name:'Synthetic Concrete',status:'prepared',at:'2026-12-15T00:00:00Z'};
          return reply({success:true,key:inviteRecord.key,status:'prepared'});
        }
        const rows=inviteRecord?[inviteRecord]:[];
        return reply({totals:{total:rows.length,confirmed:rows.filter(i=>i.status==='confirmed').length,prepared:rows.filter(i=>i.status==='prepared').length},items:url.searchParams.has('key')?rows.filter(i=>i.key===url.searchParams.get('key')):rows,has_more:false});
      }
      if(decodeURIComponent(path)==='/api/control-center/plant-acquisition/invites/place:ChIJ_synthetic/confirm'){
        assert.equal(route.request().method(),'POST');assert.equal(inviteRecord?.status,'prepared');
        inviteRecord.status='confirmed';return reply({success:true,status:'confirmed'});
      }
      if(path==='/api/control-center/plants/manual-ci-plant/driver-invitations'){
        assert(registeredManual&&stepUpVerified);
        assert.deepEqual(route.request().postDataJSON(),{name:'Fixture Driver',phone:'+919000000001',reason:'Synthetic driver registration'});
        driverWrites++;return reply({success:true,driver_id:'fixture-driver',status:'PENDING'});
      }
      if(path==='/api/maps/geocode')return reply({lat:19.02,lng:73.12});
      if(path==='/api/control-center/plant-acquisition/places'){
        if(url.searchParams.has('lat')){
          assert.equal(url.searchParams.get('lat'),'19.02');assert.equal(url.searchParams.get('lng'),'73.12');locationSearches++;
          const first={place_id:'ChIJ_synthetic',name:'Synthetic Concrete',address:'Synthetic address',city:'Panvel',state:'Maharashtra',pincode:'410206',lat:19.03,lng:73.13};
          if(url.searchParams.get('page_token')==='fixture-next'){pageTwoSearches++;return reply({configured:true,places:[first,{place_id:'ChIJ_second',name:'Second Nearby Concrete',address:'Another nearby address',lat:19.04,lng:73.14}],next_page_token:null});}
          return reply({configured:true,places:[first,{place_id:'ChIJ_far',name:'Far Concrete',address:'Outside selected radius',lat:28.6,lng:77.2}],next_page_token:'fixture-next'});
        }
        return reply({configured:true,places:[{place_id:'ChIJ_synthetic',name:'Synthetic Concrete',address:'Synthetic address',city:'Panvel',state:'Maharashtra',pincode:'410206'}],next_page_token:null});
      }
      if(path==='/api/control-center/plants/master')return reply({items:[{
        id:'synthetic-plant',name:'Synthetic Plant A',code:'PLANT-TEST',city:'Panvel',state:'Maharashtra',
        address:'Example test address',owner_name:'Fixture Owner',owner_email:'fixture-owner@example.invalid',
        owner_active:true,active:true,google_place_id:null,onboarding_approved:true,staff_count:1,
        ...(url.searchParams.get('include_commercial')==='true'?{server_now:'2026-12-15T00:00:00Z',
          subscription:{name:'Fixture Monthly',status:'ACTIVE',starts_at:'2026-11-15T00:00:00Z',ends_at:'2026-12-15T00:02:00Z'},
          promotion:{status:'ACTIVE',radius_km:15,ends_at:'2026-12-15T00:02:00Z'}}:{})
      }],total:1});
      if(path==='/api/control-center/plants/synthetic-plant/governance')return reply({
        plant_id:'synthetic-plant',plant_name:'Synthetic Plant A',active:true,intake_mode:'RFQ_ONLY',
        trust_status:'REVOKED',trust_until:null,trust_current:false
      });
      if(path==='/api/control-center/step-up'){assert.equal(route.request().postDataJSON().code,'123456');stepUpVerified=true;return reply({success:true,verified:true,step_up_fresh:true});}
      if(path==='/api/control-center/whatsapp/templates')return reply({
        templates:[{name:'synthetic_approved_template',language:'en_US',category:'MARKETING'}]
      });
      if(path==='/api/control-center/marketing/overview')return reply({
        segments:channels.map(c=>({id:c.id,name:c.name,members:c.contacts.size})),
        contacts:{all:importedPhones.size,opted_in:importedPhones.size,opted_out:0,unverified:0},
        campaigns,send_enabled:false,sender_phone_id:'123456789',sender_role:'secondary',sender_locale:'en_US'
      });
      if(path==='/api/control-center/marketing/campaigns'&&route.request().method()==='POST'){
        const body=route.request().postDataJSON();
        assert(body.segment_id&&body.template&&body.reason.length>=10);
        campaigns[0]={id:'synthetic-campaign',name:body.name,segment:channels.find(c=>c.id===body.segment_id)?.name||'Channel',template:body.template,status:'DRAFT'};
        return reply({id:'synthetic-campaign',status:'DRAFT',send_enabled:false});
      }
      if(path==='/api/control-center/marketing/contacts'&&route.request().method()==='GET'){
        const selected=channels.find(c=>c.id===url.searchParams.get('segment_id'));
        return reply({contacts:selected?[...selected.contacts].map(phone=>({
          id:'test-contact-'+phone,phone,name:'Synthetic Builder',consent_status:consentByPhone.get(phone)||'UNVERIFIED',
          source:null,consent_recorded_at:null,
        })):[]});
      }
      if(path==='/api/control-center/marketing/contacts/consent'&&route.request().method()==='POST'){
        const body=route.request().postDataJSON();
        assert(importedPhones.has(body.phone),'Only imported contacts can have their consent updated');
        assert(body.reason.length>=10&&body.evidence.length>=12);
        assert(['OPTED_IN','OPTED_OUT'].includes(body.status));
        consentByPhone.set(body.phone,body.status);return reply({success:true,status:body.status});
      }
      if(path==='/api/control-center/marketing/campaigns/synthetic-campaign/approve'){
        const body=route.request().postDataJSON();
        assert.equal(campaigns[0].status,'DRAFT');assert(body.reason.length>=10);
        campaigns[0].status='APPROVED';return reply({success:true,status:'APPROVED',sent:false});
      }
      if(path==='/api/control-center/marketing/campaigns/synthetic-campaign/cancel'){
        assert.equal(campaigns[0].status,'APPROVED');
        campaigns[0].status='CANCELLED';return reply({success:true,status:'CANCELLED'});
      }
      if(path==='/api/control-center/marketing/campaigns/synthetic-campaign/launch')
        throw Error('Production campaign launch must not be exposed while the worker is disabled');
      if(path==='/api/control-center/marketing/broadcasts' && route.request().method()==='POST'){
        const {name,contacts,recipient_permission_confirmed}=route.request().postDataJSON();
        assert(name.length>=3&&recipient_permission_confirmed===true&&contacts.length>0&&contacts.length<=1000);
        if(rejectNextBroadcast){rejectNextBroadcast=false;return route.fulfill({status:400,json:{message:'Synthetic broadcast validation error'}});}
        const channel={id:'channel-'+(channels.length+1),name,contacts:new Set()};
        for(const item of contacts){assert(item.phone&&item.name!==undefined);channel.contacts.add(item.phone);importedPhones.add(item.phone);}
        channels.push(channel);importCalls++;
        return reply({success:true,id:channel.id,channel_members:channel.contacts.size,ready:channel.contacts.size});
      }
      if(path==='/api/control-center/marketing/segments' && route.request().method()==='POST'){
        const {name,reason}=route.request().postDataJSON();
        assert(name.length>=3 && reason.length>=10);
        const channel={id:'channel-'+(channels.length+1),name,contacts:new Set()};
        channels.push(channel);return reply({success:true,id:channel.id,name});
      }
      if(path==='/api/control-center/marketing/contacts/import' && route.request().method()==='POST'){
        const {segment_id,contacts,reason}=route.request().postDataJSON();
        const channel=channels.find(c=>c.id===segment_id);
        assert(channel,'Only an explicitly created channel may receive an import');
        assert(reason.length>=10 && contacts.length<=1000);
        for(const item of contacts){assert(item.phone && item.name!==undefined);channel.contacts.add(item.phone);importedPhones.add(item.phone);}
        assert(channel.contacts.size<=1000,'One channel is bounded at 1000');
        importCalls++;return reply({success:true,processed:contacts.length,added_unique:contacts.length,channel_members:channel.contacts.size,channel_limit:1000});
      }
      if(path==='/api/control-center/plants/synthetic-plant/master')return reply({plant:{
        id:'synthetic-plant',name:'Synthetic Plant A',code:'PLANT-TEST',city:'Panvel',state:'Maharashtra',
        address:'Example test address',owner_name:'Fixture Owner',owner_email:'fixture-owner@example.invalid',
        owner_active:true,active:true,google_place_id:null,onboarding_approved:true,staff_count:1
      },staff:[{user_id:'staff-fixture',name:'Test Supervisor',email:'supervisor@example.invalid',role:'supervisor',active:true,employment_status:'ACTIVE'}],welcome_deliveries:[
        {channel:'email',status:'FAILED',attempts:1,failure:'provider_reported_bounce'},
        {channel:'whatsapp',status:'ACCEPTED',attempts:2,failure:null},
      ]});
      if(path==='/health')return reply({status:'ok',database:'connected',environment:'test'});
      if(path.endsWith('/collections/users'))return reply({items:[{id:'synthetic-user',full_name:'Previous workspace record'}]});
      if(path.endsWith('/collections/orders')){
        if(delayPlants)await new Promise(resolve=>{releasePlants=resolve;});
        if(plantFails)return route.fulfill({status:403,contentType:'text/html',body:'<h1>private-proxy-diagnostic</h1>'});
        return reply({items:[]});
      }
      if(path.endsWith('/plant-discovery/requests'))return reply({requests:[{id:'test-request',name:'Previous account plant',request_number:'TEST-001',applicant_email:'fixture@example.invalid',address:'Test address',city:'Test city',state:'Test state'}]});
      if(path==='/api/control-center/plant-owner-registration/requests')
        return reply({requests:[{id:'test-registration',request_number:'TMRMC-REG-TEST',
          owner_name:'New Applicant',business_name:'Registration Test Concrete',
          business_address:'Test Road Panvel',email:'new@example.invalid',
          whatsapp_number:'919876543210',status:'PENDING',alert_status:'ACCEPTED'}]});
      if(path.endsWith('/auth/logout')){
        if(!failedLogout)rememberedEmail='';
        return route.fulfill(failedLogout?{status:503,json:{message:'Synthetic availability failure'}}:{json:{success:true}});
      }
      throw Error('Unexpected API path: '+path);
    });
    const button=name=>page.getByRole('button',{name,exact:true});
    const nav=page.getByRole('navigation',{name:'Admin bottom navigation'});
    const tab=name=>nav.getByRole('button',{name,exact:true});
    const pageKeys={'Account':'account','Logout All Sessions':'sessions','Approval Queue':'approvals','WhatsApp Chats':'chats','Governance':'governance','Platform KPIs':'overview'};
    const adminNav=name=>page.locator('[data-admin-page="'+pageKeys[name]+'"]');
    const goAdmin=async name=>{
      if(name==='Dashboard')return tab('Dashboard').click();
      if(name==='Plant Acquisition & Onboarding')return tab('Onboarding').click();
      if(name==='Settings')return tab('Setting').click();
      if(name==='Plans & Payments')return tab('Plan & Payment').click();
      if(name==='Marketing CRM')return tab('CRM').click();
      if(name==='Invitation Report'){await tab('CRM').click();return page.getByRole('button',{name:'Invitation Report',exact:true}).click();}
      if(name==='WhatsApp Chats')await tab('CRM').click();
      else if(name==='Approval Queue'||name==='Platform KPIs')await tab('Dashboard').click();
      else await tab('Setting').click();
      await adminNav(name).click();
    };
    const checkViewportFit=()=>page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth);
    const signIn=async email=>{
      await page.getByLabel('Approved administrator email').fill(email);
      await button('Send email verification code').click();
      await page.locator('.tm-signin-steps [aria-current="step"]').filter({hasText:'Email code'}).waitFor();
      await page.getByLabel('Email verification code',{exact:true}).fill('123456');await button('Verify email code').click();
      await page.locator('.tm-signin-steps [aria-current="step"]').filter({hasText:'Authenticator'}).waitFor();
      await page.getByLabel('Authenticator code',{exact:true}).fill('123456');await button('Verify authenticator and sign in').click();
      await page.getByRole('heading',{name:'TrackMyRMC Admin',exact:true}).waitFor();
      assert.equal(await page.locator('.tm-sidebar').count(),0,'Sidebar removed');
      assert.deepEqual(await nav.getByRole('button').allTextContents(),['Dashboard','Onboarding','Plan & Payment','CRM','Setting']);
      assert.equal(await nav.locator('[aria-current="page"]').count(),1);
      if(width===390){
        const appearance=await nav.locator('[aria-current="page"]').evaluate(el=>({height:el.getBoundingClientRect().height,color:getComputedStyle(el).color,background:getComputedStyle(el).backgroundColor,gradient:getComputedStyle(el).backgroundImage}));
        assert(appearance.height>=48,'Mobile Admin navigation retains a 48px target');
        assert.equal(appearance.gradient,'none');
        assert.notEqual(appearance.color,appearance.background);
      }
    };
    await page.goto(origin+'/admin/');
    if(width===390)await page.setViewportSize({width:320,height:700});
    await page.getByRole('heading',{name:'Central Admin sign in',exact:true}).waitFor();
    const officialLogo=page.getByRole('img',{name:'TrackMyRMC official logo'});
    const signInLogoSource=await officialLogo.evaluate(async img=>{
      await img.decode();
      return img.currentSrc;
    });
    assert.match(signInLogoSource,/trackmyrmc-mark\.svg(?:\?|$)/,'Sign-in uses the public login brand mark');
    await button('Switch to light theme').click();
    assert.equal(await page.locator('main').evaluate(el=>getComputedStyle(el).colorScheme),'light');
    assert.equal(await checkViewportFit(),true,'Light sign-in fits the viewport');
    await button('Switch to dark theme').click();
    assert.equal(await page.locator('main').evaluate(el=>getComputedStyle(el).colorScheme),'dark');
    assert.equal(await checkViewportFit(),true,'Dark sign-in fits the viewport');
    await page.setViewportSize({width,height:1000});
    await signIn('first@example.invalid');
    assert.equal(await page.getByText('Signed in as',{exact:true}).count(),0,'Dashboard omits account identity');
    assert.equal(await page.getByText('Fixture Support Account',{exact:true}).count(),0,'Dashboard omits account name');
    await goAdmin('Account');
    await page.getByRole('region',{name:'Account details',exact:true}).getByText('Fixture Support Account',{exact:true}).waitFor();
    await page.getByText('One-hour web session with authenticator verification',{exact:true}).waitFor();
    await goAdmin('Logout All Sessions');
    await page.waitForURL(url=>url.hash==='#/admin/sessions');
    await goAdmin('Account');
    await page.reload();
    await page.getByRole('region',{name:'Account details',exact:true}).getByText('first@example.invalid',{exact:true}).waitFor();
    assert.equal(await tab('Setting').getAttribute('aria-current'),'page','Account route survives session restoration');
    const sidebarLogo=page.locator('.tm-app-header').getByRole('img',{name:'TrackMyRMC official logo'});
    assert.equal(await sidebarLogo.evaluate(async img=>{
      await img.decode();
      return img.currentSrc;
    }),signInLogoSource,'The dashboard header uses the same brand mark as sign-in');
    await goAdmin('Dashboard');
    await page.getByLabel('Dashboard overview').waitFor();
    assert.equal(await page.locator('.tm-dashboard .tm-module-card').count(),0,'Dashboard does not duplicate navigation modules');
    await goAdmin('Settings');
    const search=page.getByLabel('Find a workspace');
    await search.fill('account');
    await adminNav('Account').waitFor();
    await search.fill('governance');
    await page.getByText('No matching workspaces.',{exact:true}).waitFor();
    assert.equal(await adminNav('Governance').count(),0,'Search cannot expose restricted modules');
    await search.fill('KYC');
    await adminNav('Approval Queue').waitFor();
    await button('Clear search').click();
    const labels=await nav.getByRole('button').allTextContents();
    assert.equal(new Set(labels).size,labels.length,'Each navigation destination appears once');
    assert.equal(await checkViewportFit(),true,'Simplified dashboard fits viewport');
    assert.match(await page.locator('main').getAttribute('class')||'',/tm-dark/,'graphite theme should be the default');
    await goAdmin('Plant Acquisition & Onboarding');
    assert.equal(await tab('Onboarding').getAttribute('aria-current'), 'page');
    await page.getByLabel('Plant Master search').waitFor();
    await page.getByRole('button',{name:'Select location',exact:true}).click();
    await page.getByLabel('City or area').fill('Panvel');
    await button('Search location').click();
    const nearby=page.locator('article').filter({hasText:'Synthetic Concrete'});
    await nearby.waitFor();assert.equal(await page.getByText('Far Concrete',{exact:true}).count(),0);
    assert(locationSearches>0);
    await button('Load more Google plants').click();
    await page.getByText('Second Nearby Concrete',{exact:true}).waitFor();
    assert.equal(pageTwoSearches,1);assert.equal(await nearby.count(),1,'Repeated Google Place ID renders once');
    assert.equal(await nearby.getByRole('button',{name:'Invite Plant',exact:true}).count(),1);
    assert.equal(await nearby.getByRole('button',{name:'Onboard Plant',exact:true}).count(),1);
    assert.equal(await nearby.getByRole('button',{name:'Plant Profile',exact:true}).count(),1);
    await page.getByRole('button',{name:'Select location',exact:true}).click();
    await button('Clear location').click();
    await goAdmin('Plant Acquisition & Onboarding');
    await goAdmin('Plans & Payments');
    const paymentDirectory=page.getByRole('region',{name:'Plans and payments'});
    const expiryCard=paymentDirectory.locator('article').filter({hasText:'Fixture Monthly'});
    await expiryCard.getByText(/\d+m remaining/).first().waitFor();
    await expiryCard.getByRole('button',{name:'View plant payments',exact:true}).click();
    await paymentDirectory.getByRole('region',{name:'Plant commercial payments'}).waitFor();
    // Simulate time spent in payment details without changing browser wall-clock time.
    await page.evaluate(()=>{const read=performance.now.bind(performance);Object.defineProperty(performance,'now',{configurable:true,value:()=>read()+180000});});
    await paymentDirectory.getByRole('button',{name:'Back to payment plants'}).click();
    await expiryCard.getByText('Period ended — refresh status',{exact:true}).first().waitFor();
    assert.equal(await expiryCard.getByText('Period ended — refresh status',{exact:true}).count(),2);
    await page.evaluate(()=>{delete performance.now;});
    await page.getByText('Commercial plan catalog',{exact:true}).click();
    const catalog=page.getByRole('region',{name:'Commercial plan pricing'});
    await catalog.getByText('Could not load commercial catalog. Refresh before editing.').waitFor();
    assert.equal(await catalog.getByRole('button',{name:'Publish price version'}).count(),0,'Unavailable catalog cannot be published');
    catalogReadFails=false;
    await catalog.getByRole('button',{name:'Refresh pricing'}).click();
    await catalog.getByText('Catalog version 1',{exact:true}).waitFor();
    const planCard=paymentDirectory.locator('article').filter({hasText:'Synthetic Plant A'});
    await planCard.getByText('Select plan',{exact:true}).click();
    const choices=planCard.getByRole('group',{name:'Published subscription plans'});
    await choices.getByRole('button',{name:/Enterprise 360 Annual/}).click();
    assert.equal(await choices.getByRole('button',{name:/Enterprise 360 Annual/}).getAttribute('aria-pressed'),'true');
    assert.equal(await planCard.getByRole('button',{name:'Copy selected plan information'}).isEnabled(),true);
    assert.equal(await planCard.getByRole('button',{name:'Generate payment link'}).count(),0,'No fabricated payment action');
    const promotionPrice=catalog.getByLabel('Promotion · 30 days (INR)',{exact:true});
    const revisionReason=catalog.getByLabel('Reason for revision (10–500 characters)',{exact:true});
    const publishPrice=catalog.getByRole('button',{name:'Publish price version',exact:true});
    assert.equal(await promotionPrice.inputValue(),'1499.00');
    assert.equal(await publishPrice.isDisabled(),true,'Catalog changes require an audit reason');
    await revisionReason.fill('Synthetic promotion price revision');
    await promotionPrice.fill('1500.001');
    assert.equal(await publishPrice.isDisabled(),true,'Reject fractional paise');
    await promotionPrice.fill('1500.00');
    await publishPrice.click();
    await page.getByLabel('Step-up authenticator code',{exact:true}).fill('123456');
    assert.equal(catalogWrites,0,'No pricing publication before MFA');
    await button('Verify and continue').click();
    await catalog.getByText('Catalog version 2',{exact:true}).waitFor();
    assert.equal(catalogWrites,1,'Publish one version only');
    assert.equal(await promotionPrice.inputValue(),'1500.00');
    assert.equal(await revisionReason.inputValue(),'');
    await promotionPrice.fill('1600.00');
    await revisionReason.fill('Unpublished synthetic edit');
    stepUpVerified=false;
    await goAdmin('Settings');
    await button('Light').click();
    assert.match(await page.locator('main').getAttribute('class')||'',/tm-light/,'light theme should use warm app tokens');
    await goAdmin('Plant Acquisition & Onboarding');
    await goAdmin('Settings');
    for (const mode of ['Light','Dark']) {
      await button(mode).click();
      const selected=await button(mode).evaluate(el=>{
        const {color,backgroundColor}=getComputedStyle(el);
        return [color,backgroundColor];
      });
      assert.deepEqual(selected,['rgb(7, 8, 13)', mode === 'Light' ? 'rgb(255, 130, 1)' : 'rgb(255, 120, 0)'],'selected theme uses readable graphite on orange');
    }
    await page.reload();
    await page.getByRole('heading',{name:'TrackMyRMC Admin',exact:true}).waitFor();
    assert.equal(await tab('Setting').getAttribute('aria-current'),'page');
    await page.goBack();
    await page.waitForURL(url=>url.hash==='#/admin/plants');
    await page.waitForFunction(()=>document.querySelector('.tm-app-bottom-nav [aria-current="page"]')?.textContent?.trim()==='Onboarding');
    await goAdmin('Dashboard');
    await page.waitForURL(url=>url.hash==='#/admin/dashboard');
    await goAdmin('WhatsApp Chats');
    await page.getByText('No incoming WhatsApp conversations recorded.').waitFor();
    assert.equal(await page.getByRole('button',{name:'Send WhatsApp reply'}).count(),0,'WhatsApp sending must remain gated off');
    await page.getByRole('button',{name:'Review admin notifications'}).click();
    await page.getByText('Synthetic approval notice').waitFor();
    await goAdmin('Plant Acquisition & Onboarding');
    await page.getByLabel('Plant Master search').fill('Panvel');
    await button('Find plants').click();
    const googleCard=page.locator('article').filter({hasText:'Synthetic Concrete'});
    await googleCard.getByRole('button',{name:'Invite Plant',exact:true}).click();
    await googleCard.getByLabel('Recipient WhatsApp number').fill('9000000002');
    assert.equal(await googleCard.getByRole('button',{name:'Open WhatsApp',exact:true}).isDisabled(),true);
    await googleCard.getByLabel('Recipient agreed to this invitation; I checked that they have not opted out.').check();
    await page.evaluate(()=>{window.open=()=>null;});
    await googleCard.getByRole('button',{name:'Open WhatsApp',exact:true}).click();
    const whatsapp=googleCard.getByRole('link',{name:'Open WhatsApp (prepared invitation)',exact:true});
    await whatsapp.waitFor();
    const href=new URL(await whatsapp.getAttribute('href'));
    assert.equal(href.origin,'https://wa.me');assert.equal(href.pathname,'/919000000002');assert.match(href.searchParams.get('text'),/Synthetic Concrete/);
    // No external message sent; backend preparation alone is not a confirmed send.
    assert.equal(inviteRecord.status,'prepared');
    page.once('dialog',dialog=>dialog.accept());
    await googleCard.getByRole('button',{name:'Mark invitation sent'}).click();
    await googleCard.getByText('Invitation manually confirmed. No repeat invitation needed.').waitFor();
    assert.equal(inviteRecord.status,'confirmed');
    await goAdmin('Plant Acquisition & Onboarding');
    await goAdmin('Invitation Report');
    await page.getByRole('region',{name:'Invitation report'}).getByText('Synthetic Concrete',{exact:true}).waitFor();
    await goAdmin('Plant Acquisition & Onboarding');
    await page.getByLabel('Google Maps location link').fill('https://maps.app.goo.gl/example');
    await button('Locate RMC Plant').click();
    await page.getByText('Choose the exact plant from the matching Google listings.',{exact:true}).waitFor();
    await page.locator('article').filter({hasText:'Synthetic Concrete'}).getByRole('button',{name:'Onboard Plant',exact:true}).click();
    await page.getByLabel('Official owner email').waitFor();
    await button('Plant not on Google Maps? Add by address').click();
    await page.getByLabel('Plant name',{exact:true}).fill('Manual CI Plant');
    await page.getByLabel('Complete plant address').fill('Synthetic batching plant address');
    await page.getByLabel('Latitude',{exact:true}).fill('19.02');
    await page.getByLabel('Longitude',{exact:true}).fill('73.12');
    await page.getByLabel('Owner full name').fill('Manual CI Owner');
    await page.getByLabel('Official owner email').fill('manual-owner@example.invalid');
    await page.getByLabel('Owner mobile number').fill('9876543210');
    await page.getByLabel('Plant city').fill('Panvel');
    await page.getByLabel('Plant state').fill('Maharashtra');
    await page.getByLabel('Plant PIN code').fill('410206');
    await page.getByLabel('I confirmed these coordinates belong to this plant.').check();
    await page.getByLabel('Owner authorization and onboarding reason').fill('Synthetic confirmed owner authorization');
    page.once('dialog',dialog=>dialog.accept());
    await button('Register Plant & Owner').click();
    await page.getByLabel('Step-up authenticator code',{exact:true}).fill('123456');
    await button('Verify and continue').click();
    await page.getByRole('heading',{name:'Manual CI Plant · Plant record'}).waitFor();
    assert.equal(stepUpVerified,true,'Step-up MFA dialog must verify authenticator and retry action');
    await page.getByText('Plant profile, owner assignment, billing & advanced controls',{exact:true}).click();
    await button('View plant payments').click();
    const commercialPayments=page.getByRole('region',{name:'Plant commercial payments'});
    await commercialPayments.getByRole('button',{name:'Load or refresh payments'}).click();
    await commercialPayments.getByText(/TMR-26-00000001/).waitFor();
    await commercialPayments.getByText(/Financial review required/).waitFor();
    await commercialPayments.getByText(/fixture-refund/).waitFor();
    await commercialPayments.getByRole('button',{name:'Reconcile with provider'}).click();
    await commercialPayments.getByLabel('Reason for provider reconciliation').fill('Synthetic provider review');
    await commercialPayments.getByRole('button',{name:'Confirm provider reconciliation'}).click();
    await commercialPayments.getByText(/Provider reconciliation completed/).waitFor();
    const refundControls=commercialPayments.getByRole('region',{name:'Commercial refund controls'});
    await refundControls.getByRole('button',{name:'Load refund controls'}).click();
    await refundControls.getByText(/Live refund execution is disabled/).waitFor();
    await refundControls.getByRole('button',{name:'Request full or partial refund'}).click();
    await refundControls.getByLabel('Refund amount (INR)').fill('123.45');
    await refundControls.getByLabel('Reason for refund').fill('Synthetic refund request');
    await refundControls.getByRole('button',{name:'Submit refund request'}).click();
    await refundControls.getByText(/Refund requested. A different administrator/).waitFor();
    assert(syntheticRefundRequested);
    assert.equal(await refundControls.getByRole('button',{name:'Approve actual refund'}).count(),0);
    await goAdmin('Plant Acquisition & Onboarding');
    await page.getByRole('heading',{name:'Manual CI Plant · Plant record'}).waitFor();
    await page.getByLabel('Staff role',{exact:true}).selectOption('dispatcher');
    await page.getByLabel('Staff full name').fill('Manual CI Dispatcher');
    await page.getByLabel('Staff work email').fill('manual-dispatch@example.invalid');
    await page.getByLabel('Staff registration reason').fill('Synthetic employee onboarding');
    page.once('dialog',dialog=>dialog.accept());
    await button('Register Plant Staff').click();
    await page.getByText('Manual CI Dispatcher · manual-dispatch@example.invalid',{exact:true}).waitFor();
    assert.equal(addedStaff.length,1);
    const reservedRole=page.getByLabel('Staff role',{exact:true}).locator('option[value="dispatcher"][disabled]');
    await reservedRole.waitFor({state:'attached'});
    assert.equal(await reservedRole.evaluate(option=>option.disabled),true,'Pending invitation reserves role');
    await page.locator('summary').filter({hasText:/^Register Driver$/}).click();
    await page.getByLabel('Driver name').fill('Fixture Driver');
    await page.getByLabel('Driver WhatsApp number').fill('+919000000001');
    await page.getByLabel('Registration reason',{exact:true}).fill('Synthetic driver registration');
    await button('Register Driver').click();
    await page.getByText(/Driver registered. WhatsApp OTP verification/).waitFor();
    assert.equal(driverWrites,1);
    await page.getByText('Advanced registered plant filters',{exact:true}).click();
    await button('Refresh registered plants').click();
    assert.equal(await button('Open registered plants').count(),0,'Plant Master opens directly');
    await page.getByText('Fixture Owner').first().waitFor();
    await page.locator('article').filter({hasText:'Synthetic Plant A'}).getByRole('button',{name:'Onboard Plant',exact:true}).click();
    await page.getByText('Test Supervisor').waitFor();
    const advanced=page.locator('summary').filter({hasText:'Plant profile, owner assignment, billing & advanced controls'});
    if(await advanced.locator('xpath=..').getAttribute('open')===null)await advanced.click();
    const welcomeDelivery=page.getByRole('region',{name:'Owner welcome delivery'});
    await welcomeDelivery.getByText(/Recipient mail server bounced the message/).waitFor();
    await welcomeDelivery.getByText(/Accepted by provider/).waitFor();
    await button('Review plant governance').click();
    await page.getByText('Not verified or expired').waitFor();
    await goAdmin('Marketing CRM');
    assert.equal(await button('Open Marketing CRM').count(),0,'Marketing opens directly');
    await page.getByText('No broadcasts yet. Create a channel using CSV or VCF above.').waitFor();
    assert.equal(await page.getByLabel('Fresh 6-Digit MFA Code').count(),0,'Fresh 6-Digit MFA Code must be removed from Marketing CRM');
    await page.getByLabel('Channel Name').fill('My Panvel Builders');
    await page.getByLabel('Channel contact file').setInputFiles({
      name:'my_contacts.vcf',mimeType:'text/vcard',
      buffer:Buffer.from('BEGIN:VCARD\nVERSION:4.0\nFN:One Builder\nTEL;VALUE=uri:tel:+919876543210\nEND:VCARD\nBEGIN:VCARD\nVERSION:3.0\nFN:Two Builder\nTEL:+919876543211\nEND:VCARD\n')
    });
    await button('Create Broadcast Channel').click();
    await page.getByRole('alert').filter({hasText:'Synthetic broadcast validation error'}).waitFor();
    assert.equal(channels.length,0,'Rejected broadcasts must not create a channel');
    await button('Create Broadcast Channel').click();
    await page.getByRole('heading',{name:'Broadcast: My Panvel Builders'}).waitFor();
    await page.getByText('2 / 1,000 contacts').waitFor();
    assert.equal(channels.length,1,'Only the user-created channel exists');
    assert.equal(importCalls,1);
    assert(channels[0].contacts.has('+919876543210'),'vCard telephone URI must retain the contact');
    const templatePicker=page.getByLabel('Select approved WhatsApp template');
    await templatePicker.waitFor();
    assert.equal(await templatePicker.inputValue(),'','Template selection must be explicit after refresh');
    await templatePicker.selectOption('synthetic_approved_template');
    await button('Start Messaging').click();
    await page.getByText('Live sending is currently paused by backend release policy',{exact:false}).waitFor();
    await button('Cancel').click();
    await page.getByText('Campaign cancelled. Messages already accepted by Meta cannot be recalled.').waitFor();
    assert.equal(campaigns[0].status,'CANCELLED');
    await page.getByLabel('Channel Name').fill('Second Custom Channel');
    await page.getByLabel('Channel contact file').setInputFiles({
      name:'second.csv',mimeType:'text/csv',
      buffer:Buffer.from('name,mobile\n"Three, Builder",+919876543212\n"Duplicate",+919876543212\n"Invalid",abc\n')
    });
    await button('Create Broadcast Channel').click();
    await page.getByRole('heading',{name:'Broadcast: Second Custom Channel'}).waitFor();
    assert.equal(channels.length,2,'Multiple user-created channels are supported');
    await goAdmin('Approval Queue');
    await button('users').click();await page.getByText('Previous workspace record',{exact:true}).waitFor();
    delayPlants=true;await button('orders').click();await page.getByRole('status').filter({hasText:'Loading records'}).waitFor();
    assert.equal(await page.getByText('Previous workspace record',{exact:true}).count(),0);
    for(let i=0;!releasePlants&&i<50;i++)await delay(20);assert(releasePlants);releasePlants();delayPlants=false;
    await button('Retry loading records').waitFor();
    assert.equal(await page.getByText('No records on this page.',{exact:true}).count(),0);
    assert.equal(await page.getByText(/private-proxy-diagnostic/).count(),0);
    plantFails=false;await button('Retry loading records').click();await page.getByText('No records on this page.',{exact:true}).waitFor();
    assert.equal(await button('Retry loading records').count(),0);
    await button('Plant Owner approvals and access').click();await page.getByText('Previous account plant · TEST-001',{exact:true}).waitFor();
    assert.equal(await page.getByText('No records on this page.',{exact:true}).count(),0,'Only the active approval workflow is displayed');
    await page.getByRole('heading',{name:'Registration Test Concrete · TMRMC-REG-TEST'}).waitFor();
    await page.getByLabel('Registered Plant Owner account ID',{exact:true}).fill('previous-account-id');
    await page.getByLabel('Reason for privileged change',{exact:true}).fill('Unsent private account reason');
    assert.equal(await page.getByLabel('Fresh authenticator code',{exact:true}).count(),0,'Fresh authenticator code must be removed from admin settings');
    await goAdmin('Settings');
    await button('Sign out').click();await page.getByRole('heading',{name:'Central Admin sign in',exact:true}).waitFor();
    await page.getByText(failedLogout?'Signed out locally. Server revocation could not be confirmed; the session expires automatically.':'Signed out and server session revoked.',{exact:true}).waitFor();
    await page.reload();
    await page.getByRole('heading',{name:'Central Admin sign in',exact:true}).waitFor();
    assert.equal(await page.getByLabel('Approved administrator email').inputValue(),'');
    await signIn('second@example.invalid');
    assert.equal(await page.getByLabel('Plant Owner access controls').count(),0);
    assert.equal(await page.getByText('Previous account plant · TEST-001',{exact:true}).count(),0);
    assert.equal(await page.getByText('Test Supervisor',{exact:true}).count(),0);
    assert.equal(await page.getByText('My Panvel Builders',{exact:true}).count(),0);
    assert.equal(await page.getByText('Second Custom Channel',{exact:true}).count(),0);
    assert.equal(await page.getByRole('heading',{name:/Step 2 — Channel Created:/}).count(),0);
    assert.equal(await button('Close plant record').count(),0);
    await goAdmin('Plant Acquisition & Onboarding');
    await goAdmin('Invitation Report');
    await page.getByRole('region',{name:'Invitation report'}).getByText('Synthetic Concrete',{exact:true}).waitFor();
    assert.equal(await page.getByText('Recipient WhatsApp number',{exact:true}).count(),0,'Invitation recipient is not persisted in report');
    await goAdmin('Plant Acquisition & Onboarding');
    await goAdmin('Plans & Payments');
    await page.getByText('Commercial plan catalog',{exact:true}).click();
    await catalog.getByText('Catalog version 2',{exact:true}).waitFor();
    assert.equal(await promotionPrice.inputValue(),'1500.00','Only saved catalog prices survive account switch');
    assert.equal(await revisionReason.inputValue(),'','Unpublished pricing reasons do not survive sign-out');
    assert.equal(catalogWrites,1,'Navigation or session changes cannot publish prices');
    await goAdmin('Approval Queue');
    await button('Plant Owner approvals and access').click();
    for(const label of ['Registered Plant Owner account ID','Reason for privileged change'])assert.equal(await page.getByLabel(label,{exact:true}).inputValue(),'');
    assert.deepEqual(errors,[]);await context.close();
    console.log(`PASS ${width}px: storage policy, loading/failure/empty/retry, private errors and sign-out isolation (${failedLogout?'unconfirmed':'confirmed'} revocation)`);
  }
}finally{await browser?.close();server.kill('SIGTERM');}
