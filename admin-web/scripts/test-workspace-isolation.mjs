// Real browser and UI with synthetic API responses; no deployed service access.
import { chromium } from '@playwright/test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';
const origin='http://127.0.0.1:4175', api='http://127.0.0.1:8000';
const server=spawn(process.execPath,['node_modules/vite/bin/vite.js','--host','127.0.0.1','--port','4175','--strictPort'],{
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
    const sessionPermissions=['user.view','plant.view','plant_owners.manage','order.view','support.manage'];
    const channels=[];const importedPhones=new Set();let importCalls=0;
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
      if(path.endsWith('/summary'))return reply({kpis:[{label:'Onboarding Requests',value:1}]});
      if(path==='/api/control-center/whatsapp/stats')return reply({counts:{conversations:0,unread:0,incoming_today:0},replies_enabled:false});
      if(path==='/api/control-center/whatsapp/chats')return reply({threads:[]});
      if(path==='/api/notifications')return reply({items:[{id:'admin-notice-1',event:'plant_onboarding',title:'Plant onboarding request received',body:'Synthetic approval notice',read:false,created_at:'2026-11-10T01:00:00Z'}],unread:1});
      if(path==='/api/notifications/read-all')return reply({success:true,updated:1});
      if(path==='/api/control-center/plants/master')return reply({items:[{
        id:'synthetic-plant',name:'Synthetic Plant A',code:'PLANT-TEST',city:'Panvel',state:'Maharashtra',
        address:'Example test address',owner_name:'Fixture Owner',owner_email:'fixture-owner@example.invalid',
        owner_active:true,active:true,google_place_id:null,onboarding_approved:true,staff_count:1
      }],total:1});
      if(path==='/api/control-center/plants/synthetic-plant/governance')return reply({
        plant_id:'synthetic-plant',plant_name:'Synthetic Plant A',active:true,intake_mode:'RFQ_ONLY',
        trust_status:'REVOKED',trust_until:null,trust_current:false
      });
      if(path==='/api/control-center/step-up')return reply({success:true,verified:true,step_up_fresh:true});
      if(path==='/api/control-center/whatsapp/templates')return reply({
        templates:[{name:'synthetic_approved_template',language:'en_US',category:'MARKETING'}]
      });
      if(path==='/api/control-center/marketing/overview')return reply({
        segments:channels.map(c=>({id:c.id,name:c.name,members:c.contacts.size})),
        contacts:{all:importedPhones.size,opted_in:importedPhones.size,opted_out:0,unverified:0},
        campaigns,send_enabled:false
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
      },staff:[{user_id:'staff-fixture',name:'Test Supervisor',email:'supervisor@example.invalid',role:'supervisor',active:true,employment_status:'ACTIVE'}]});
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
    const adminNav=name=>page.locator('.tm-sidebar nav .tm-sidebar-link')
      .filter({hasText:new RegExp('^'+name+'\\b')});
    const goAdmin=async name=>{
      const toggle=page.locator('.tm-mobile-menu-toggle');
      if(await toggle.isVisible() && await toggle.getAttribute('aria-expanded')==='false')await toggle.click();
      await adminNav(name).click();
      if(await toggle.isVisible())assert.equal(await toggle.getAttribute('aria-expanded'),'false','Mobile menu closes after navigation');
    };
    const checkViewportFit=()=>page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth);
    const signIn=async email=>{
      await page.getByLabel('Approved administrator email').fill(email);
      await button('Send email verification code').click();
      await page.locator('.tm-signin-steps [aria-current="step"]').filter({hasText:'Email code'}).waitFor();
      await page.getByLabel('Email verification code',{exact:true}).fill('123456');await button('Verify email code').click();
      await page.locator('.tm-signin-steps [aria-current="step"]').filter({hasText:'Authenticator'}).waitFor();
      await page.getByLabel('Authenticator code',{exact:true}).fill('123456');await button('Verify authenticator and sign in').click();
      await page.getByRole('heading',{name:'Command Center',exact:true}).waitFor();
      if (width === 390) {
        const toggle=page.locator('.tm-mobile-menu-toggle');
        assert.equal(await toggle.getAttribute('aria-expanded'),'false','Mobile menu initially collapsed');
        await toggle.click();
        const currentNav = page.locator('.tm-sidebar nav [aria-current="page"]');
        const appearance = await currentNav.evaluate(el => ({
          height: el.getBoundingClientRect().height,
          color: getComputedStyle(el).color,
          background: getComputedStyle(el).backgroundColor,
          gradient: getComputedStyle(el).backgroundImage,
        }));
        assert(appearance.height >= 48, 'Mobile Admin navigation must retain a 48px target');
        assert.equal(appearance.gradient, 'none', 'Selected navigation uses a flat surface');
        assert.notEqual(appearance.color, appearance.background, 'Selected navigation label must remain visible');
        await toggle.click();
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
    await button('Manage sessions').click();
    await page.waitForURL(url=>url.hash==='#/admin/sessions');
    await goAdmin('Account');
    await page.reload();
    await page.getByRole('region',{name:'Account details',exact:true}).getByText('first@example.invalid',{exact:true}).waitFor();
    assert.equal(await adminNav('Account').getAttribute('aria-current'),'page','Account route survives session restoration');
    const sidebarLogo=page.getByRole('complementary',{name:'Super Admin sidebar'}).getByRole('img',{name:'TrackMyRMC official logo'});
    assert.equal(await sidebarLogo.evaluate(async img=>{
      await img.decode();
      return img.currentSrc;
    }),signInLogoSource,'The dashboard sidebar uses the same brand mark as sign-in');
    await goAdmin('Dashboard');
    await page.getByLabel('Dashboard module cards').waitFor();
    const cards=page.getByLabel('Dashboard module cards');
    assert.equal(await cards.locator('.tm-module-card').count(),4,'Only permitted daily tasks appear by default');
    const search=page.getByLabel('Find a workspace');
    await search.fill('settings');
    await button('Open Settings').waitFor();
    assert.equal(await cards.locator('.tm-module-card').count(),1);
    await search.fill('governance');
    await page.getByText('No matching workspaces. Try another term.',{exact:true}).waitFor();
    assert.equal(await button('Open Governance').count(),0,'Search cannot expose a restricted module');
    await search.fill('KYC');
    await button('Open Approval Queue').waitFor();
    await button('Clear search').click();
    assert.equal(await cards.locator('.tm-module-card').count(),4);
    assert.equal(await checkViewportFit(),true,'Simplified dashboard fits viewport');
    assert.match(await page.locator('main').getAttribute('class')||'',/tm-dark/,'graphite theme should be the default');
    const workspace = button('Open Plant Master');
    await page.mouse.move(0, 0);
    const visual = await workspace.evaluate(el => ({
      width: el.getBoundingClientRect().width,
      right: el.getBoundingClientRect().right,
      gradient: getComputedStyle(el).backgroundImage,
      blur: getComputedStyle(el).backdropFilter,
      surface: getComputedStyle(el).backgroundColor,
      icon: el.querySelector('svg')?.getAttribute('width'),
      iconInk: getComputedStyle(el.querySelector('.tm-module-icon')).color,
    }));
    assert(visual.width > 0 && visual.right <= width + 1, 'Workspace rows fit the viewport');
    assert.match(visual.gradient, /radial-gradient.*208, 165, 110.*220, 156, 82.*rgb\(56, 49, 41\)/,
      'Dark workspace cards have a localized amber highlight into charcoal');
    assert.equal(visual.iconInk, 'rgb(255, 240, 226)', 'Copper tiles use cream icon ink');
    assert.equal(visual.blur, 'none', 'Workspace rows do not blur their backdrop');
    assert.equal(visual.surface, 'rgb(18, 18, 18)', 'Workspace rows use opaque graphite');
    assert.equal(visual.icon, '20', 'Workspace icons use a consistent small size');
    await workspace.click();
    assert.equal(await adminNav('Plant Master').getAttribute('aria-current'), 'page');
    await goAdmin('Settings');
    await button('Light').click();
    assert.match(await page.locator('main').getAttribute('class')||'',/tm-light/,'light theme should use warm app tokens');
    await goAdmin('Dashboard');
    assert.equal(await workspace.evaluate(el=>getComputedStyle(el).backgroundColor),'rgb(250, 249, 245)','Light workspace cards use a light surface');
    const lightArtwork = await workspace.evaluate(el=>{
      const tile = el.querySelector('.tm-module-icon');
      return {
        highlight: getComputedStyle(el).backgroundImage,
        rim: getComputedStyle(tile).borderTopColor,
        ink: getComputedStyle(tile).color,
        gradient: getComputedStyle(tile, '::before').backgroundImage,
      };
    });
    assert.equal(lightArtwork.highlight, 'none', 'Light workspace cards omit the corner highlight');
    assert.equal(lightArtwork.rim, 'rgb(42, 42, 44)');
    assert.equal(lightArtwork.ink, 'rgb(254, 248, 239)');
    assert.match(lightArtwork.gradient, /rgb\(232, 151, 10\).*rgb\(198, 121, 13\) 50%.*rgb\(179, 101, 14\)/);
    assert.match(lightArtwork.gradient, /rgb\(173, 108, 36\).*rgb\(204, 121, 38\) 50%.*rgb\(246, 142, 45\)/);
    await goAdmin('Plant Master');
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
    await page.getByRole('heading',{name:'Command Center',exact:true}).waitFor();
    assert.equal(await adminNav('Settings').getAttribute('aria-current'),'page');
    await page.goBack();
    await page.waitForURL(url=>url.hash==='#/admin/plants');
    await page.waitForFunction(()=>document.querySelector('.tm-sidebar [aria-current="page"]')?.textContent?.trim()==='Plant Master');
    await button('Back to dashboard').click();
    await page.waitForURL(url=>url.hash==='#/admin/dashboard');
    await goAdmin('Chats');
    await page.getByText('No incoming WhatsApp conversations recorded.').waitFor();
    assert.equal(await page.getByRole('button',{name:'Send WhatsApp reply'}).count(),0,'WhatsApp sending must remain gated off');
    await page.getByRole('button',{name:'Review admin notifications'}).click();
    await page.getByText('Synthetic approval notice').waitFor();
    await goAdmin('Plant Master');
    await page.getByLabel('Google Maps location link').fill('https://maps.app.goo.gl/example');
    await button('Locate RMC Plant').click();
    await page.getByText('Automatic short-link resolution is not available yet.',{exact:false}).waitFor();
    await button('Open registered plants').click();
    await page.getByText('Fixture Owner').first().waitFor();
    await button('Open plant record').click();
    await page.getByText('Test Supervisor').waitFor();
    await button('Review plant governance').click();
    await page.getByText('Not verified or expired').waitFor();
    await goAdmin('Marketing CRM');
    await button('Open Marketing CRM').click();
    await page.getByText('No channels created yet. Use Step 1 above to create your first channel and import a .vcf file.').waitFor();
    assert.equal(await page.getByLabel('Fresh 6-Digit MFA Code').count(),0,'Fresh 6-Digit MFA Code must be removed from Marketing CRM');
    await page.getByLabel('Channel Name').fill('My Panvel Builders');
    await page.getByLabel('Channel contact file').setInputFiles({
      name:'my_contacts.vcf',mimeType:'text/vcard',
      buffer:Buffer.from('BEGIN:VCARD\nVERSION:3.0\nFN:One Builder\nTEL:+919876543210\nEND:VCARD\nBEGIN:VCARD\nVERSION:3.0\nFN:Two Builder\nTEL:+919876543211\nEND:VCARD\n')
    });
    await button('Create Channel & Import 2 Contacts').click();
    await page.getByRole('heading',{name:'Step 2 — Channel Created: My Panvel Builders → Start Messaging'}).waitFor();
    await page.getByText('2 / 1,000 contacts').waitFor();
    assert.equal(channels.length,1,'Only the user-created channel exists');
    assert.equal(importCalls,1);
    await button('Start Messaging').click();
    await page.getByText('Live sending is currently paused by backend release policy',{exact:false}).waitFor();
    await button('Cancel').click();
    await page.getByText('Campaign cancelled. Messages already accepted by Meta cannot be recalled.').waitFor();
    assert.equal(campaigns[0].status,'CANCELLED');
    await page.getByLabel('Channel Name').fill('Second Custom Channel');
    await page.getByLabel('Channel contact file').setInputFiles({
      name:'second.csv',mimeType:'text/csv',
      buffer:Buffer.from('phone,name\n+919876543212,Three Builder\n')
    });
    await button('Create Channel & Import 1 Contacts').click();
    await page.getByRole('heading',{name:'Step 2 — Channel Created: Second Custom Channel → Start Messaging'}).waitFor();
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
    await page.getByRole('heading',{name:'Registration Test Concrete · TMRMC-REG-TEST'}).waitFor();
    await page.getByLabel('Registered Plant Owner account ID',{exact:true}).fill('previous-account-id');
    await page.getByLabel('Reason for privileged change',{exact:true}).fill('Unsent private account reason');
    assert.equal(await page.getByLabel('Fresh authenticator code',{exact:true}).count(),0,'Fresh authenticator code must be removed from admin settings');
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
    await goAdmin('Approval Queue');
    await button('Plant Owner approvals and access').click();
    for(const label of ['Registered Plant Owner account ID','Reason for privileged change'])assert.equal(await page.getByLabel(label,{exact:true}).inputValue(),'');
    assert.deepEqual(errors,[]);await context.close();
    console.log(`PASS ${width}px: storage policy, loading/failure/empty/retry, private errors and sign-out isolation (${failedLogout?'unconfirmed':'confirmed'} revocation)`);
  }
}finally{await browser?.close();server.kill('SIGTERM');}
