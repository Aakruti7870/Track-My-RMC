import React, { useEffect, useRef, useState } from 'react';
import ReactDOM from 'react-dom/client';
import './admin-theme.css';
import trackMyRmcMark from './trackmyrmc-mark.svg?no-inline';
import orderStages from '../../frontend/src/domain/order-status-colors.json';
import { ChevronRight } from 'lucide-react';
import { AuthenticatorQr } from './AuthenticatorQr';
import { TrackIcon } from './TrackIcon';
import { PlantVisibility } from './PlantVisibility';
import { WhatsAppChats } from './WhatsAppChats';
import { MarketingVcfChannel } from './MarketingVcfChannel';
import { AdminSecurity } from './AdminSecurity';
import apiClient, { markCentralSignedOut, rememberCentralSession, restoreCentralSession, setAccessToken } from './api';

function GooglePlantName({ requestId }: { requestId: string }) {
  const [name, setName] = useState<string>();
  const [loading, setLoading] = useState(false);
  const [failed, setFailed] = useState(false);

  async function loadName() {
    setLoading(true);
    setFailed(false);
    try {
      const { data } = await apiClient.get<{ plant_name: string }>(`/api/control-center/plant-order-requests/${encodeURIComponent(requestId)}/place-name`);
      setName(data.plant_name);
    } catch {
      setFailed(true);
    } finally {
      setLoading(false);
    }
  }

  return name ? <>{name} <span translate="no" style={{fontSize:12,whiteSpace:'nowrap'}}>Google Maps</span></> : <>
    <button type="button" disabled={loading} onClick={() => void loadName()}>
      {loading ? 'Loading plant name…' : 'Show plant name'}
    </button>
    {failed && <p role="status">Plant name unavailable. Try again or view on Google Maps.</p>}
  </>;
}

function orderStatusColor(status: string, dark: boolean) {
  const normalized = status.trim().toUpperCase().replace(/[\s-]+/g, '_');
  const stage = Object.values(orderStages).find(({ aliases }) => aliases.includes(normalized));
  return stage?.[dark ? 'dark' : 'light'];
}

type Stage = 'checking-session' | 'central-login' | 'central-otp' | 'central-mfa' | 'central-recover' | 'central-recovery-codes' | 'authority-login' | 'authority-password' | 'email' | 'otp' | 'mfa-enroll' | 'mfa-login' | 'authenticated';

type StaffUser = {
  id?: string;
  email?: string | null;
  phone?: string;
  full_name?: string;
  role: string;
};

type Health = {
  status?: string;
  database?: string;
  environment?: string;
  timestamp?: string;
};

type PortalKpi = { label: string; value: string | number };
type Governance = { plant_id:string;plant_name:string;active:boolean;
  intake_mode:string;trust_status:string;trust_until:string|null;trust_current:boolean };
type MarketingStats = {
  segments:Array<{id:string;name:string;members:number}>;
  contacts:{all:number;opted_in:number;opted_out:number;unverified:number};
  campaigns:Array<{id:string;name:string;segment:string;template:string;status:string}>;
  send_enabled:boolean;
};
type ImportedContact = { phone:string;name:string };
type MarketingContact = { id:string;phone:string;name:string|null;consent_status:string;source:string|null;consent_recorded_at:string|null };
type PlantMasterItem = {
  id: string; name: string; code: string; city: string; state: string;
  address: string; owner_name: string; owner_email: string | null;
  owner_active: boolean; active: boolean; google_place_id: string | null;
  onboarding_approved: boolean; staff_count: number;
};
type PlantMasterStaff = {
  user_id: string; name: string; email: string | null; role: string;
  active: boolean; employment_status: string; invitation_expires_at?: string | null;
};
type PlantMasterDetail = { plant: PlantMasterItem & {
  pincode?: string; contact_phone?: string; contact_email?: string;
  capacity_m3_per_hr?: number; owner_verified?: boolean;
}; staff: PlantMasterStaff[] };
type AdminNotice = { id: string; event: string; title: string; body: string; read: boolean; created_at: string };
type GooglePlace = { place_id: string; name: string; address: string; business_status?: string };
type AuthorityAccount = {
  id: string; email: string; full_name: string; enabled: boolean;
  mfa_enrolled: boolean; permissions: string[];
};
const AUTHORITY_GRANTS = [
  { key:'user.view', label:'Customer and role directory' },
  { key:'plant.view', label:'Plant directory' },
  { key:'order.view', label:'Order status' },
  { key:'support.view', label:'Service, RFQ and marketing lead monitoring' },
  { key:'support.reply', label:'Support replies and internal follow-up alerts (requires support.view)' },
  { key:'kyc.view', label:'Customer KYC review queue' },
  { key:'kyc.review', label:'Approve/reject customer KYC with recent MFA' },
];

type NativeAutomationTemplate = {
  key: string;
  label: string;
  event_type: string;
  action_type: string;
  version: number;
  published: boolean;
  globally_paused: boolean;
  enabled_plants: number;
  conditions: {
    min_quantity_m3?: number | null;
    max_quantity_m3?: number | null;
    grade_in?: string[];
  };
};
type NativeAutomationHealth = {
  worker_enabled: boolean;
  heartbeat: { recent: boolean; last_seen_at: string } | null;
  job_counts: { status: string; count: number }[];
};
type NativeAutomationJob = {
  id: string; template_key: string; status: string; attempts: number;
  updated_at: string;
};

type Enrollment = {
  account: string;
  manual_key: string;
  otpauth_uri: string;
  recovery_codes: string[];
};

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error && typeof error === 'object') {
    const value = error as { message?: unknown; error?: unknown; detail?: unknown };
    for (const candidate of [value.message, value.error, value.detail]) {
      if (typeof candidate === 'string' && candidate.trim()) return candidate;
    }
  }
  return 'The request could not be completed. Please try again.';
}

const PLANT_ENQUIRY_LABELS: Record<string,string> = {
  PLANT_SUPPLIER: 'Material Suppliers',
  PLANT_WEBSITE_DESIGN: 'Website Design',
  PLANT_BUY_DOMAIN: 'Buy Domain',
  PLANT_DIGITAL_MARKETING: 'Digital Marketing Setup',
  PLANT_ACCESSORIES: 'Plant Accessories Supplier',
};

function plantEnquiryDetails(value: unknown): string {
  if (!value || typeof value !== 'object') return '';
  const details = value as Record<string,unknown>;
  return [details.plant_name, details.domain, details.requirements, details.other_material,
    ...(Array.isArray(details.accessories) ? details.accessories : []),
    ...(Array.isArray(details.materials) ? details.materials : []),
  ].filter((part): part is string => typeof part === 'string' && part.trim().length > 0).join(' · ');
}

const SCREENS = ['dashboard','overview','plants','visibility','approvals','marketing','automation','governance','chats','reviewer','admin-access','unowned','assign-owner','diagnostics','capabilities','sessions','settings','account'] as const;
type AdminScreen = typeof SCREENS[number];
function currentScreen(): AdminScreen {
  const value = window.location.hash.replace(/^#\/admin\//,'');
  return SCREENS.find(item=>item===value)||'dashboard';
}
const ADMIN_MENU = [
  {page:'dashboard',label:'Dashboard',caption:'Operations overview',icon:'admin-dashboard',permissions:[]},
  {page:'overview',label:'Platform KPIs',caption:'Live metrics and service health',icon:'platform-kpis',permissions:['system.view']},
  {page:'plants',label:'Plant Master',caption:'Plant owner, staff and verification',icon:'plants',permissions:['plant.view','user.view']},
  {page:'visibility',label:'Plant Visibility',caption:'Hold and restore app discovery',icon:'plant-visibility',permissions:['plant.view','plant_owners.manage','user.view']},
  {page:'approvals',label:'Approval Queue',caption:'Onboarding, plant order requests, KYC and RFQs',icon:'pending-approval',permissions:[]},
  {page:'marketing',label:'Marketing CRM',caption:'Channels, contacts and campaigns',icon:'marketing-crm',permissions:['support.manage']},
  {page:'chats',label:'Chats',caption:'Verified inbound Meta WhatsApp inbox',icon:'whatsapp-chats',permissions:['support.manage']},
  {page:'automation',label:'Automation',caption:'Native workflow and execution health',icon:'automation',permissions:['system.view']},
  {page:'governance',label:'Governance',caption:'Authority, permissions and audit',icon:'governance',permissions:['admin_access.manage']},
  {page:'reviewer',label:'Reviewer Access',caption:'Google Play reviewer test access',icon:'reviewer-access',permissions:['reviewer_access.manage']},
  {page:'admin-access',label:'Admin Access',caption:'Existing Central Admin accounts',icon:'admin-access',permissions:['admin_access.manage']},
  {page:'unowned',label:'Unowned Plants',caption:'View plants without eligible owners',icon:'unowned-plants',permissions:['plant.view']},
  {page:'assign-owner',label:'Assign Plant Owner',caption:'Audited owner assignment',icon:'assign-owner',permissions:['owner.assign','plant.view']},
  {page:'diagnostics',label:'AI Command',caption:'Database connectivity check',icon:'diagnostics',permissions:['ai.diagnose']},
  {page:'capabilities',label:'Capabilities',caption:'Authorized feature permissions',icon:'capabilities',permissions:[]},
  {page:'sessions',label:'Logout All Sessions',caption:'Revoke my Super Admin sessions',icon:'logout-all-sessions',permissions:[]},
  {page:'settings',label:'Settings',caption:'Portal appearance',icon:'settings',permissions:[]},
  {page:'account',label:'Account',caption:'Identity and session',icon:'profile',permissions:[]},
] as const;
const ADMINISTRATION_PAGES: ReadonlySet<AdminScreen> = new Set(['governance','reviewer','admin-access','diagnostics','capabilities','sessions','settings','account']);
const ADMIN_SECURITY_SCREENS: AdminScreen[]=['reviewer','admin-access','unowned','assign-owner','diagnostics','capabilities','sessions'];
const CENTRAL_STEP: Partial<Record<Stage, { label: string; step: number }>> = {
  'central-login': {label:'Use your approved administrator email.',step:1},
  'central-otp': {label:'Enter the six-digit code sent to your email.',step:2},
  'central-mfa': {label:'Use your authenticator to finish signing in.',step:3},
  'central-recover': {label:'Enter one unused recovery code.',step:3},
  'central-recovery-codes': {label:'Save your new recovery codes before continuing.',step:3},
};

function CommandCenter({ initialNotice, onSignedOut }: { initialNotice: string; onSignedOut: (message: string) => void }) {
  const [stage, setStage] = useState<Stage>(initialNotice ? 'central-login' : 'checking-session');
  const [sessionCheck, setSessionCheck] = useState(0);
  const heading = useRef<HTMLHeadingElement>(null);
  const workspaceHeading = useRef<HTMLHeadingElement>(null);
  const currentNavItem = useRef<HTMLButtonElement>(null);
  const [adminScreen,setAdminScreen]=useState<AdminScreen>(currentScreen);
  const [appearance,setAppearance]=useState<'dark'|'light'|'system'>(()=>{
    try { const saved = localStorage.getItem('tmrmc-admin-appearance'); if (saved==='dark'||saved==='light'||saved==='system') return saved; } catch { /* Preference storage is optional. */ }
    return 'dark';
  });
  const [systemDark,setSystemDark]=useState(()=>typeof window==='undefined'||window.matchMedia('(prefers-color-scheme: dark)').matches);
  useEffect(()=>{const q=window.matchMedia('(prefers-color-scheme: dark)');const update=()=>setSystemDark(q.matches);q.addEventListener('change',update);return()=>q.removeEventListener('change',update);},[]);
  useEffect(()=>{
    try { localStorage.setItem('tmrmc-admin-appearance',appearance); } catch { /* Preference storage is optional. */ }
  },[appearance]);
  const [chatStats,setChatStats]=useState<{unread:number;conversations:number;incoming_today:number}|null>(null);
  const [chatUnread,setChatUnread]=useState(0);
  function navigateAdmin(page:AdminScreen) {
    if (currentScreen() === page) { setAdminScreen(page); return; }
    window.location.hash='#/admin/'+page;
    setAdminScreen(page);
  }
  useEffect(()=>{
    const update=()=>setAdminScreen(currentScreen());
    window.addEventListener('hashchange',update);
    return ()=>window.removeEventListener('hashchange',update);
  },[]);
  const [email, setEmail] = useState('');
  const [otp, setOtp] = useState('');
  const [mfaCode, setMfaCode] = useState('');
  const [privilegedPassword, setPrivilegedPassword] = useState('');
  const [newAuthorityPassword, setNewAuthorityPassword] = useState('');
  const [confirmAuthorityPassword, setConfirmAuthorityPassword] = useState('');
  const [authorityEnrollment, setAuthorityEnrollment] = useState(false);
  const [oldWebPassword, setOldWebPassword] = useState('');
  const [newWebPassword, setNewWebPassword] = useState('');
  const [newWebPasswordConfirm, setNewWebPasswordConfirm] = useState('');
  const [rotationCode, setRotationCode] = useState('');
  const [rotationReason, setRotationReason] = useState('');
  const [challengeToken, setChallengeToken] = useState('');
  const [enrollment, setEnrollment] = useState<Enrollment | null>(null);
  const [recoveryCodesSaved, setRecoveryCodesSaved] = useState(false);
  const [centralRecoveryCodes, setCentralRecoveryCodes] = useState<string[]>([]);
  const [user, setUser] = useState<StaffUser | null>(null);
  const [health, setHealth] = useState<Health | null>(null);
  const [adminKpis, setAdminKpis] = useState<PortalKpi[]>([]);
  const [adminOverviewError, setAdminOverviewError] = useState('');
  const [adminNotices,setAdminNotices]=useState<AdminNotice[]>([]);
  const [adminUnread,setAdminUnread]=useState(0);
  const [adminNoticeError,setAdminNoticeError]=useState('');
  const [showAdminNotices,setShowAdminNotices]=useState(false);
  const [showPlantMaster,setShowPlantMaster]=useState(false);
  const [masterSearch,setMasterSearch]=useState('');
  const [masterCity,setMasterCity]=useState('');
  const [masterState,setMasterState]=useState('');
  const [masterStatus,setMasterStatus]=useState('all');
  const [masterItems,setMasterItems]=useState<PlantMasterItem[]>([]);
  const [masterTotal,setMasterTotal]=useState(0);
  const [masterOffset,setMasterOffset]=useState(0);
  const [masterLoading,setMasterLoading]=useState(false);
  const [masterError,setMasterError]=useState('');
  const [masterDetail,setMasterDetail]=useState<PlantMasterDetail | null>(null);
  const [masterDetailError,setMasterDetailError]=useState('');
  const [governance,setGovernance]=useState<Governance|null>(null);
  const [govMode,setGovMode]=useState('DIRECT');
  const [govTrust,setGovTrust]=useState('REVOKED');
  const [govExpiry,setGovExpiry]=useState('');
  const [govReason,setGovReason]=useState('');
  const [govCode,setGovCode]=useState('');
  const [govError,setGovError]=useState('');
  const [govBusy,setGovBusy]=useState(false);
  const [marketing,setMarketing]=useState<MarketingStats|null>(null);
  const [marketingError,setMarketingError]=useState('');
  const [marketingReason,setMarketingReason]=useState('');
  const [marketingCode,setMarketingCode]=useState('');
  const [marketingGroup,setMarketingGroup]=useState('');
  const [marketingSegment,setMarketingSegment]=useState('');
  const [marketingCsv,setMarketingCsv]=useState<ImportedContact[]>([]);
  const [marketingCampaign,setMarketingCampaign]=useState('');
  const [marketingTemplate,setMarketingTemplate]=useState('');
  const [marketingContacts,setMarketingContacts]=useState<MarketingContact[]>([]);
  const [marketingContactsLoading,setMarketingContactsLoading]=useState(false);
  const [marketingConsentPhone,setMarketingConsentPhone]=useState('');
  const [marketingConsentStatus,setMarketingConsentStatus]=useState<'OPTED_IN'|'OPTED_OUT'>('OPTED_OUT');
  const [marketingConsentSource,setMarketingConsentSource]=useState('customer_opt_out');
  const [marketingConsentEvidence,setMarketingConsentEvidence]=useState('');
  const [marketingBusy,setMarketingBusy]=useState(false);
  const [showMarketing,setShowMarketing]=useState(false);
  const [placesQuery,setPlacesQuery]=useState('');
  const [googlePlaces,setGooglePlaces]=useState<GooglePlace[]>([]);
  const [placesLoading,setPlacesLoading]=useState(false);
  const [placesError,setPlacesError]=useState('');
  const [permissions,setPermissions]=useState<string[]>([]);
  useEffect(()=>{
    if(stage!=='authenticated'||user?.role!=='central_admin'||!permissions.includes('support.manage'))return;
    let active=true;
    apiClient.get('/api/control-center/whatsapp/stats').then(r=>{
      if(!active)return;
      const counts=r.data?.counts||{};
      setChatStats({unread:Number(counts.unread||0),conversations:Number(counts.conversations||0),
        incoming_today:Number(counts.incoming_today||0)});
      setChatUnread(Number(counts.unread||0));
    }).catch(()=>{if(active)setChatStats(null);});
    return ()=>{active=false;};
  },[stage,user?.role,permissions.join(',')]);
  const [workspace,setWorkspace]=useState('');
  const [records,setRecords]=useState<Array<Record<string,unknown>>>([]);
  const [workspaceOffset,setWorkspaceOffset]=useState(0);
  const [workspaceLoading,setWorkspaceLoading]=useState(false);
  const [workspaceError,setWorkspaceError]=useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState(initialNotice);
  const [rfqOutreachCode, setRfqOutreachCode] = useState('');
  const [rfqOutreachNotes, setRfqOutreachNotes] = useState<Record<string,string>>({});
  const [ownerRequests,setOwnerRequests]=useState<Array<Record<string,any>>>([]);
  const [registrationRequests,setRegistrationRequests]=useState<Array<Record<string,any>>>([]);
  const [ownerCode,setOwnerCode]=useState('');
  const [ownerReason,setOwnerReason]=useState('');
  const [ownerId,setOwnerId]=useState('');
  const [ownerFields,setOwnerFields]=useState<Record<string,{city:string;state:string;pincode:string}>>({});
  const [showOwners,setShowOwners]=useState(false);
  const [showPlantProfiles,setShowPlantProfiles]=useState(false);
  const [showNativeAutomation,setShowNativeAutomation]=useState(false);
  const [automationTemplates,setAutomationTemplates]=useState<NativeAutomationTemplate[]>([]);
  const [automationHealth,setAutomationHealth]=useState<NativeAutomationHealth | null>(null);
  const [automationJobs,setAutomationJobs]=useState<NativeAutomationJob[]>([]);
  const [automationCode,setAutomationCode]=useState('');
  const [automationMin,setAutomationMin]=useState('');
  const [automationMax,setAutomationMax]=useState('');
  const [automationGrades,setAutomationGrades]=useState('');
  const [automationKey,setAutomationKey]=useState('');
  const [plantProfileQueue,setPlantProfileQueue]=useState<Array<Record<string,any>>>([]);
  const [plantProfileCode,setPlantProfileCode]=useState('');
  const [plantProfileReason,setPlantProfileReason]=useState('');
  const [authorityAccounts,setAuthorityAccounts]=useState<AuthorityAccount[]>([]);
  const [showAuthorityAccounts,setShowAuthorityAccounts]=useState(false);
  const [authorityEmail,setAuthorityEmail]=useState('');
  const [authorityName,setAuthorityName]=useState('');
  const [authorityEnabled,setAuthorityEnabled]=useState(true);
  const [authorityGrants,setAuthorityGrants]=useState<string[]>(['support.view','kyc.view']);
  const [authorityReason,setAuthorityReason]=useState('');
  const [authorityAdminCode,setAuthorityAdminCode]=useState('');
  const [authorityReviewCode,setAuthorityReviewCode]=useState('');
  const [authorityReviewReason,setAuthorityReviewReason]=useState('');
  const [centralKycReason,setCentralKycReason]=useState('');
  const [centralKycCode,setCentralKycCode]=useState('');
  const [supportCase,setSupportCase]=useState<Record<string,any>|null>(null);
  const [supportAlerts,setSupportAlerts]=useState<Array<Record<string,any>>>([]);
  const [supportAlertsLoaded,setSupportAlertsLoaded]=useState(false);
  const [supportReply,setSupportReply]=useState('');
  const [supportInternal,setSupportInternal]=useState(false);
  const [supportStepUp,setSupportStepUp]=useState('');
  const [orderReviewNote,setOrderReviewNote]=useState('');
  const [orderReviewCode,setOrderReviewCode]=useState('');
  const [orderReviewSelection,setOrderReviewSelection]=useState('');
  const [serviceAssignees,setServiceAssignees]=useState<{id:string;name:string}[]>([]);
  const [serviceAssignment,setServiceAssignment]=useState<Record<string,string>>({});
  const [serviceReason,setServiceReason]=useState('');
  const [serviceStepUp,setServiceStepUp]=useState('');


  useEffect(() => {
    if (initialNotice) return;
    let active = true;
    restoreCentralSession().then(session => {
      if (!active) return;
      if (!session) { setStage('central-login'); return; }
      setAccessToken(session.token);
      setPermissions(session.permissions || []);
      setUser(session.user);
      setStage('authenticated');
    }).catch(failure => {
      if (!active) return;
      setError(errorMessage(failure));
    });
    return () => { active = false; };
  }, [initialNotice, sessionCheck]);

  useEffect(() => {
    if (stage !== 'checking-session' && stage !== 'authenticated') heading.current?.focus();
  }, [stage]);

  useEffect(() => {
    if (stage === 'authenticated' && user?.role === 'central_admin') {
      workspaceHeading.current?.focus();
      if (window.matchMedia('(max-width: 760px)').matches) {
        currentNavItem.current?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      }
      window.scrollTo(0, 0);
    }
  }, [adminScreen, stage, user?.role]);

  useEffect(() => {
    if (stage !== 'authenticated') return;
    let active = true;
    apiClient.get('/health')
      .then((response) => { if (active) setHealth(response.data as Health); })
      .catch(() => { if (active) setHealth(null); });
    return () => { active = false; };
  }, [stage]);

  useEffect(() => {
    if (stage !== 'authenticated' || user?.role !== 'central_admin') {
      setAdminKpis([]);
      setAdminOverviewError('');
      return;
    }
    let active = true;
    apiClient.get('/api/control-center/summary')
      .then((response) => {
        if (!active) return;
        const kpis: unknown = response.data?.kpis;
        setAdminKpis(Array.isArray(kpis) ? kpis.filter((item): item is PortalKpi =>
          typeof item?.label === 'string' &&
          (typeof item?.value === 'number' || typeof item?.value === 'string')
        ) : []);
        setAdminOverviewError('');
      })
      .catch((requestError) => {
        if (!active) return;
        setAdminKpis([]);
        setAdminOverviewError(errorMessage(requestError));
      });
    return () => { active = false; };
  }, [stage, user?.role]);


  async function loadAdminNotices() {
    if(user?.role!=='central_admin')return;
    try{
      const response=await apiClient.get('/api/notifications',{params:{limit:20}});
      setAdminNotices(response.data?.items||[]);
      setAdminUnread(Number(response.data?.unread||0));
      setAdminNoticeError('');
    }catch(e){setAdminNoticeError(errorMessage(e));}
  }

  useEffect(()=>{
    if(stage!=='authenticated'||user?.role!=='central_admin')return;
    let active=true;
    apiClient.get('/api/notifications',{params:{limit:20}})
      .then(response=>{
        if(!active)return;
        setAdminNotices(response.data?.items||[]);
        setAdminUnread(Number(response.data?.unread||0));
      })
      .catch(e=>{if(active)setAdminNoticeError(errorMessage(e));});
    return()=>{active=false;};
  },[stage,user?.role]);


  async function openAdminApproval(event:string) {
    if((event==='plant_onboarding'||event==='plant_owner_registration') && permissions.includes('plant_owners.manage')){
      await loadOwnerRequests();
    }else if(event==='plant_order_review' && permissions.includes('order.view')){
      await loadWorkspace('plant_order_requests');
    }else if(event==='rmc_rfq_lead' && permissions.includes('support.view')){
      await loadWorkspace('rmc_rfq_leads');
    }else if(event==='plant_profile' && permissions.includes('plant.view')){
      await loadPlantProfileQueue();
    }else if(event==='kyc' && permissions.includes('kyc.view')){
      await loadWorkspace('kyc');
    }else{return;}
    // One existing approval workspace, not a second copy embedded in the bell.
    navigateAdmin('approvals');
  }

  async function markAdminNoticesRead() {
    try{
      await apiClient.post('/api/notifications/read-all');
      await loadAdminNotices();
    }catch(e){setAdminNoticeError(errorMessage(e));}
  }

  async function loadPlantMaster(offset=0) {
    if(!permissions.includes('plant.view')||!permissions.includes('user.view')){
      setMasterError('Plant and user directory permissions are required.');return;
    }
    setShowPlantMaster(true);setMasterLoading(true);setMasterError('');
    setMasterDetail(null);setMasterDetailError('');setMasterItems([]);
    try{
      const response=await apiClient.get('/api/control-center/plants/master',{params:{
        q:masterSearch,city:masterCity,state:masterState,status:masterStatus,limit:20,offset
      }});
      setMasterItems(response.data?.items||[]);
      setMasterTotal(Number(response.data?.total||0));
      setMasterOffset(offset);
    }catch(e){setMasterError(errorMessage(e));}
    finally{setMasterLoading(false);}
  }

  async function openPlantMaster(id:string) {
    setMasterDetail(null);setMasterDetailError('');
    try{
      const response=await apiClient.get('/api/control-center/plants/'+encodeURIComponent(id)+'/master');
      setMasterDetail(response.data as PlantMasterDetail);
    }catch(e){setMasterDetailError(errorMessage(e));}
  }

  async function searchGooglePlaces(event:React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if(placesQuery.trim().length<3){setPlacesError('Enter at least three characters.');return;}
    setPlacesLoading(true);setPlacesError('');setGooglePlaces([]);
    try{
      const response=await apiClient.get('/api/plant-onboarding/places',{params:{q:placesQuery.trim()}});
      if(response.data?.configured===false)throw new Error('Google Places is not configured on this backend.');
      setGooglePlaces(response.data?.places||[]);
    }catch(e){setPlacesError(errorMessage(e));}
    finally{setPlacesLoading(false);}
  }


  async function openPlantGovernance(plantId:string) {
    setGovError('');setGovernance(null);
    try{
      const response=await apiClient.get('/api/control-center/plants/'+encodeURIComponent(plantId)+'/governance');
      const data=response.data as Governance;
      setGovernance(data);setGovMode(data.intake_mode);
      setGovTrust(data.trust_status==='VERIFIED'?'VERIFIED':'REVOKED');setGovExpiry(data.trust_until||'');
    }catch(e){setGovError(errorMessage(e));}
  }
  async function savePlantGovernance(kind:'intake'|'trust') {
    if(!governance||govReason.trim().length<10||!(/^[0-9]{6}$/).test(govCode.trim())){
      setGovError('Provide a reason of 10 or more characters and a current six-digit authenticator code.');return;
    }
    const id=governance.plant_id;
    if(!window.confirm('Apply this audited decision to '+governance.plant_name+'?'))return;
    setGovBusy(true);setGovError('');
    try{
      await apiClient.post('/api/control-center/step-up',{code:govCode.trim()});
      await apiClient.post('/api/control-center/plants/'+encodeURIComponent(id)+'/governance',{
        kind,value:kind==='intake'?govMode:govTrust,
        valid_until:kind==='trust'&&govTrust==='VERIFIED'?govExpiry:null,reason:govReason.trim()
      });
      setGovCode('');setGovReason('');
      await openPlantGovernance(id);
      setNotice('Plant decision saved and audited.');
    }catch(e){setGovCode('');setGovError(errorMessage(e));}
    finally{setGovBusy(false);}
  }
  async function loadMarketing() {
    setShowMarketing(true);setMarketingBusy(true);setMarketingError('');
    try{
      const response=await apiClient.get('/api/control-center/marketing/overview');
      const value=response.data as MarketingStats;setMarketing(value);
      setMarketingSegment(current=>value.segments.some(s=>s.id===current)?current:'');
    }catch(e){setMarketingError(errorMessage(e));}
    finally{setMarketingBusy(false);}
  }
  async function parseMarketingCsv(file?:File) {
    setMarketingCsv([]);setMarketingError('');
    if(!file)return;
    const lowerName=file.name.toLowerCase();
    const isVcf=lowerName.endsWith('.vcf')||lowerName.endsWith('.vcard');
    const isCsv=lowerName.endsWith('.csv');
    if((!isVcf&&!isCsv)||(isCsv&&file.size>256000)||(isVcf&&file.size>5*1024*1024)){
      setMarketingError('Choose a vCard (.vcf) file (max 5 MB) or CSV file (max 250 KB) with phone,name columns.');return;
    }
    try{
      const source=(await file.text()).replace(/^\uFEFF/,'');
      if(isVcf){
        const unfolded=source.replace(/\r\n[ \t]/g,'').replace(/\n[ \t]/g,'');
        const blocks=unfolded.split(/BEGIN:VCARD/i).slice(1);
        const seen=new Set<string>();
        const parsed:ImportedContact[]=[];
        for(const block of blocks){
          let fn='';let org='';const phones:string[]=[];
          for(const rawLine of block.split(/\r?\n/)){
            const line=rawLine.trim();
            if(!line||/^END:VCARD$/i.test(line))continue;
            const colon=line.indexOf(':');
            if(colon<0)continue;
            const key=line.slice(0,colon).toUpperCase();
            const val=line.slice(colon+1).trim();
            if(!val)continue;
            if(key==='FN'||key.startsWith('FN;'))fn=val;
            else if(key==='ORG'||key.startsWith('ORG;'))org=val.replace(/;/g,' ').trim();
            else if(key==='TEL'||key.startsWith('TEL;'))phones.push(val);
          }
          const displayName=(fn||org||'Contact').slice(0,120);
          for(const rawPhone of phones){
            let digits=rawPhone.replace(/[^\d]/g,'');
            if(digits.startsWith('00'))digits=digits.slice(2);
            if(digits.length===11&&digits.startsWith('0'))digits=digits.slice(1);
            if(digits.length===10&&/^[6-9]/.test(digits))digits='91'+digits;
            if(digits.length<8||digits.length>15||digits.startsWith('0'))continue;
            const e164='+'+digits;
            if(seen.has(e164))continue;
            seen.add(e164);
            parsed.push({phone:e164,name:displayName});
            if(parsed.length>=1000)break;
          }
          if(parsed.length>=1000)break;
        }
        if(parsed.length===0)throw new Error('No valid phone numbers found in this vCard (.vcf) file.');
        setMarketingCsv(parsed);
        return;
      }
      const records:string[][]=[];let record:string[]=[];let field='';let quoted=false;
      for(let i=0;i<source.length;i++){
        const char=source[i];
        if(char==='"'){
          if(quoted&&source[i+1]==='"'){field+='"';i++;}else{quoted=!quoted;}
        }else if(char===','&&!quoted){record.push(field);field='';}
        else if((char==='\n'||char==='\r')&&!quoted){
          record.push(field);field='';
          if(record.some(v=>v.trim()))records.push(record);
          record=[];if(char==='\r'&&source[i+1]==='\n')i++;
        }else{field+=char;}
      }
      if(quoted)throw new Error('CSV contains an unclosed quoted field.');
      record.push(field);if(record.some(v=>v.trim()))records.push(record);
      const headers=records.shift()?.map(v=>v.trim().toLowerCase())||[];
      if(headers.length!==2||headers[0]!=='phone'||headers[1]!=='name')
        throw new Error('CSV headers must be exactly phone,name.');
      if(records.length===0||records.length>1000)throw new Error('Use between 1 and 1,000 contact rows per file.');
      if(records.some(r=>r.length!==2||!r[0].trim()||r[0].length>40||r[1].length>120))
        throw new Error('Every row must contain a valid phone field and an optional name.');
      setMarketingCsv(records.map(r=>({phone:r[0].trim(),name:r[1].trim()})));
    }catch(e){setMarketingError(errorMessage(e));}
  }
  async function saveMarketing(action:'segment'|'contacts'|'draft') {
    if(!(/^[0-9]{6}$/).test(marketingCode.trim())||marketingReason.trim().length<10){
      setMarketingError('A six-digit authenticator code and 10-character audit reason are required.');return;
    }
    if(action!=='segment'&&!marketingSegment){
      setMarketingError('Create a channel and open it before uploading contacts or saving drafts.');return;
    }
    if(action==='contacts'&&!marketingCsv.length){
      setMarketingError('Import a validated vCard (.vcf) or CSV file before submitting.');return;
    }
    setMarketingBusy(true);setMarketingError('');
    try{
      await apiClient.post('/api/control-center/step-up',{code:marketingCode.trim()});
      if(action==='segment'){
        const created=await apiClient.post('/api/control-center/marketing/segments',{name:marketingGroup,reason:marketingReason});
        setMarketingSegment(String(created.data.id));setMarketingCsv([]);setMarketingGroup('');
      }else if(action==='contacts'){
        await apiClient.post('/api/control-center/marketing/contacts/import',{
          segment_id:marketingSegment,contacts:marketingCsv,reason:marketingReason
        });
        setMarketingCsv([]);
      }else{
        await apiClient.post('/api/control-center/marketing/campaigns',{
          segment_id:marketingSegment,name:marketingCampaign,
          template:marketingTemplate,reason:marketingReason
        });
        setMarketingCampaign('');setMarketingTemplate('');
      }
      setMarketingCode('');setMarketingReason('');
      setNotice(action==='segment'
        ? 'Channel created. You can now upload a contact file into this channel.'
        : action==='contacts'
          ? 'Contact file imported into your channel. No messages sent or consent granted.'
          : 'Campaign draft saved. No messages sent.');
      await loadMarketing();
      if(action==='contacts')await refreshMarketingContacts();
    }catch(e){setMarketingCode('');setMarketingError(errorMessage(e));}
    finally{setMarketingBusy(false);}
  }

  // The contact list is private to the signed-in administrator and selected
  // channel. Ignore old in-flight responses on role/session/channel changes.
  useEffect(()=>{
    let active=true;
    setMarketingContacts([]);
    setMarketingConsentPhone('');
    if(stage!=='authenticated'||user?.role!=='central_admin'||!showMarketing||!marketingSegment)return ()=>{active=false;};
    setMarketingContactsLoading(true);
    apiClient.get('/api/control-center/marketing/contacts?segment_id='+encodeURIComponent(marketingSegment))
      .then(response=>{if(active)setMarketingContacts(response.data?.contacts||[]);})
      .catch(e=>{if(active)setMarketingError(errorMessage(e));})
      .finally(()=>{if(active)setMarketingContactsLoading(false);});
    return ()=>{active=false;};
  },[stage,user?.role,showMarketing,marketingSegment]);

  async function refreshMarketingContacts(){
    if(!marketingSegment)return;
    const response=await apiClient.get('/api/control-center/marketing/contacts?segment_id='+encodeURIComponent(marketingSegment));
    setMarketingContacts(response.data?.contacts||[]);
  }
  async function recordMarketingConsent(){
    if(!marketingConsentPhone||!marketingContacts.some(item=>item.phone===marketingConsentPhone)){
      setMarketingError('Select a contact from this channel.');return;
    }
    if(!/^[0-9]{6}$/.test(marketingCode.trim())||marketingReason.trim().length<10||marketingConsentEvidence.trim().length<12){
      setMarketingError('A fresh six-digit authenticator code, 10-character reason, and 12-character independent consent evidence are required.');return;
    }
    if(marketingConsentStatus==='OPTED_IN'&&marketingConsentSource==='customer_opt_out'){
      setMarketingError('An opt-out source cannot establish consent.');return;
    }
    setMarketingBusy(true);setMarketingError('');
    try{
      await apiClient.post('/api/control-center/step-up',{code:marketingCode.trim()});
      await apiClient.post('/api/control-center/marketing/contacts/consent',{
        phone:marketingConsentPhone,status:marketingConsentStatus,source:marketingConsentSource,
        evidence:marketingConsentEvidence.trim(),reason:marketingReason.trim()
      });
      setMarketingCode('');setMarketingReason('');setMarketingConsentEvidence('');
      setNotice('Contact consent decision saved with audit evidence. No messages sent.');
      await loadMarketing();await refreshMarketingContacts();
    }catch(e){setMarketingCode('');setMarketingError(errorMessage(e));}
    finally{setMarketingBusy(false);}
  }
  async function decideMarketingCampaign(id:string,action:'approve'|'launch'|'cancel'){
    if(!/^[0-9]{6}$/.test(marketingCode.trim())||marketingReason.trim().length<10){
      setMarketingError('Enter a fresh six-digit authenticator code and audit reason (at least 10 characters).');return;
    }
    if(action==='launch'){
      if(!marketing?.send_enabled){setMarketingError('Production campaign sending is disabled on this backend.');return;}
      if(!window.confirm('Send this approved campaign only to independently opted-in contacts? Queued messages cannot be recalled after Meta accepts them.'))return;
    }
    setMarketingBusy(true);setMarketingError('');
    try{
      await apiClient.post('/api/control-center/step-up',{code:marketingCode.trim()});
      await apiClient.post('/api/control-center/marketing/campaigns/'+encodeURIComponent(id)+'/'+action,{
        reason:marketingReason.trim()
      });
      setMarketingCode('');setMarketingReason('');
      setNotice(action==='approve'?'Meta-approved template confirmed; no messages sent.'
        :action==='launch'?'Campaign queued for independently consented contacts; delivery not yet confirmed.'
        :'Campaign cancellation recorded. Messages already accepted by Meta cannot be recalled.');
      await loadMarketing();
    }catch(e){setMarketingCode('');setMarketingError(errorMessage(e));}
    finally{setMarketingBusy(false);}
  }

  async function loadNativeAutomation() {
    setShowNativeAutomation(true);setBusy(true);setError('');
    try {
      // List/health use system.view. Cross-plant private records are intentionally
      // absent from the global monitoring response.
      const [catalog,health,history] = await Promise.all([
        apiClient.get('/api/control-center/automation/templates'),
        apiClient.get('/api/control-center/automation/health'),
        permissions.includes('audit.view')
          ? apiClient.get('/api/control-center/automation/jobs') : Promise.resolve(null),
      ]);
      const items:NativeAutomationTemplate[]=catalog.data?.templates||[];
      setAutomationTemplates(items);
      setAutomationHealth(health.data as NativeAutomationHealth);
      setAutomationJobs(history?.data?.jobs||[]);
      setAutomationKey(current => items.some(item => item.key === current) ? current : items[0]?.key||'');
    } catch(err) {setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  async function updateAutomationPolicy(template:NativeAutomationTemplate,published:boolean,paused:boolean) {
    if (!permissions.includes('automation.manage') || !automationCode.trim()) {
      setError('Automation management permission and a fresh authenticator code are required.');
      return;
    }
    if (!paused && !window.confirm('Resume this workflow for all opted-in plants?')) return;
    setBusy(true);setError('');setNotice('');
    try {
      await apiClient.post('/api/control-center/step-up',{code:automationCode.trim()});
      setAutomationCode('');
      await apiClient.post('/api/control-center/automation/templates/'+encodeURIComponent(template.key)+'/policy',
        {published,globally_paused:paused});
      setNotice('Automation policy updated and audited.');
      await loadNativeAutomation();
    } catch(err) {setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  async function updateAutomationConditions() {
    if (!permissions.includes('automation.manage') || !automationCode.trim()) {
      setError('Automation management permission and a fresh authenticator code are required.');
      return;
    }
    const selected=automationTemplates.find(item=>item.key===automationKey);
    if (!selected?.globally_paused) {
      setError('Pause the selected workflow before changing its conditions.');
      return;
    }
    const min=automationMin.trim() === '' ? null : Number(automationMin);
    const max=automationMax.trim() === '' ? null : Number(automationMax);
    if ([min,max].some(value=>value!==null && (!Number.isFinite(value) || value<0 || value>100000))
      || (min!==null && max!==null && min>max)) {
      setError('Quantity limits must be between 0 and 100000 m³, minimum no greater than maximum.');
      return;
    }
    const grades=automationGrades.split(',').map(value=>value.trim()).filter(Boolean);
    if (grades.length>16 || grades.some(value=>!/^[A-Za-z0-9-]{1,24}$/.test(value))) {
      setError('Use at most 16 valid concrete grades, separated by commas.');
      return;
    }
    setBusy(true);setError('');setNotice('');
    try {
      await apiClient.post('/api/control-center/step-up',{code:automationCode.trim()});
      setAutomationCode('');
      await apiClient.put('/api/control-center/automation/templates/'+encodeURIComponent(automationKey)+'/conditions',{
        conditions:{min_quantity_m3:min,max_quantity_m3:max,grade_in:grades}
      });
      setNotice('Versioned rule conditions saved; workflow remains paused.');
      await loadNativeAutomation();
    } catch(err) {setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  async function retryNativeAutomationJob(job:string) {
    if (!permissions.includes('automation.manage') || !automationCode.trim()) {
      setError('Automation management permission and a fresh authenticator code are required.');
      return;
    }
    if (!window.confirm('Requeue this dead-letter job under current live security rules?')) return;
    setBusy(true);setError('');setNotice('');
    try {
      await apiClient.post('/api/control-center/step-up',{code:automationCode.trim()});
      setAutomationCode('');
      await apiClient.post('/api/control-center/automation/jobs/'+encodeURIComponent(job)+'/requeue');
      setNotice('Dead-letter job requeued for authorization checks.');
      await loadNativeAutomation();
    } catch(err) {setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  useEffect(()=>{
    const item=automationTemplates.find(template=>template.key===automationKey);
    if (!item) {setAutomationMin('');setAutomationMax('');setAutomationGrades('');return;}
    setAutomationMin(item.conditions?.min_quantity_m3?.toString()??'');
    setAutomationMax(item.conditions?.max_quantity_m3?.toString()??'');
    setAutomationGrades((item.conditions?.grade_in||[]).join(', '));
  },[automationKey,automationTemplates]);

  async function loadWorkspace(kind:string,offset=0) {
    setBusy(true);setError('');setWorkspace(kind);setRecords([]);setWorkspaceOffset(offset);
    setOrderReviewSelection('');setOrderReviewCode('');setOrderReviewNote('');
    setWorkspaceLoading(true);setWorkspaceError('');
    setSupportCase(null);setSupportAlerts([]);setSupportAlertsLoaded(false);
    setSupportReply('');setSupportInternal(false);setSupportStepUp('');
    setServiceAssignees([]);setServiceAssignment({});
    try {
      const prefix=user?.role==='authority'?'/api/authority/collections/':'/api/control-center/collections/';
      const response=await apiClient.get(prefix+encodeURIComponent(kind),{params:{limit:25,offset}});
      setRecords(response.data.items || []);setWorkspaceOffset(offset);
      if(kind==='service_enquiries' && permissions.includes('support.manage')){
        try {
          const assignees=await apiClient.get('/api/control-center/service-enquiries/assignees');
          setServiceAssignees(assignees.data.items||[]);
        } catch (err) {setError(errorMessage(err));}
      }
      if(kind==='support' && permissions.includes('support.reply')) {
        try {
          const alerts=await apiClient.get('/api/assistant/support/staff/alerts');
          setSupportAlerts(alerts.data?.alerts||[]);setSupportAlertsLoaded(true);
        } catch (alertError) {
          setError('Support alerts unavailable: '+errorMessage(alertError));
        }
      }
    } catch(error) {setRecords([]);setWorkspaceError(errorMessage(error));}
    finally {setBusy(false);setWorkspaceLoading(false);}
  }


  async function loadPlantProfileQueue(){
    setBusy(true);setError('');setShowPlantProfiles(true);
    try{
      const result=await apiClient.get('/api/control-center/plant-profile/pending');
      setPlantProfileQueue(result.data.items||[]);
    }catch(e){setError(errorMessage(e));}
    finally{setBusy(false);}
  }
  async function decidePlantProfile(plant:string,section:string,approve:boolean){
    if(!plantProfileCode.trim()||(!approve && plantProfileReason.trim().length<10)){
      setError('Enter a current authenticator code and a reason of at least 10 characters for rejection.');
      return;
    }
    setBusy(true);setError('');
    try{
      await apiClient.post('/api/control-center/step-up',{code:plantProfileCode.trim()});
      setPlantProfileCode('');
      await apiClient.post('/api/control-center/plants/'+encodeURIComponent(plant)+'/profile/'+encodeURIComponent(section)+'/decision',
        {approve,reason:plantProfileReason.trim()||'Certificate and plant details checked by administrator.'});
      setNotice(approve?'Published after admin review.':'Revision rejected with feedback.');
      setPlantProfileReason('');
      await loadPlantProfileQueue();
    }catch(e){setError(errorMessage(e));}
    finally{setBusy(false);}
  }
  async function reviewPlantCertificate(plant:string,cert:string){
    setError('');
    try{
      const result=await apiClient.get('/api/control-center/plants/'+encodeURIComponent(plant)+'/profile/document/'+encodeURIComponent(cert),
        {responseType:'blob'});
      const url=URL.createObjectURL(result.data);
      window.open(url,'_blank','noopener,noreferrer');
      window.setTimeout(()=>URL.revokeObjectURL(url),60000);
    }catch(e){setError(errorMessage(e));}
  }
  async function loadOwnerRequests(){
    setBusy(true);setError('');setShowOwners(true);
    try{
      const [onboarding,registrations]=await Promise.all([
        apiClient.get('/api/plant-discovery/requests'),
        apiClient.get('/api/control-center/plant-owner-registration/requests')
      ]);
      setOwnerRequests(onboarding.data.requests||[]);
      setRegistrationRequests(registrations.data.requests||[]);
    }
    catch(e){setError(errorMessage(e));}finally{setBusy(false);}
  }
  async function ownerAction(path:string,body:Record<string,unknown>){
    if(ownerReason.trim().length<10 || !ownerCode.trim()){setError('Enter a reason and a fresh authenticator code.');return;}
    setBusy(true);setError('');
    try{
      await apiClient.post('/api/control-center/step-up',{code:ownerCode.trim()});setOwnerCode('');
      await apiClient.post(path,{...body,reason:ownerReason.trim()});
      setNotice('Plant Owner action recorded and audited.');setOwnerReason('');await loadOwnerRequests();
    }catch(e){setError(errorMessage(e));}finally{setBusy(false);}
  }

  async function recordRfqOutreach(id:string, status:'INVITATION_SHARED'|'CONTACTED'|'DECLINED') {
    if (!rfqOutreachCode.trim()) {
      setError('Enter a fresh authenticator code before recording supplier outreach.');
      return;
    }
    setBusy(true); setError(''); setNotice('');
    try {
      await apiClient.post('/api/control-center/step-up', { code:rfqOutreachCode.trim() });
      setRfqOutreachCode('');
      await apiClient.patch('/api/control-center/rmc-rfq-leads/'+encodeURIComponent(id)+'/outreach',{
        outreach_status:status, notes:rfqOutreachNotes[id]||null
      });
      setNotice('Supplier outreach activity recorded and audited.');
      await loadWorkspace('rmc_rfq_leads', workspaceOffset);
    } catch(err) { setError(errorMessage(err)); }
    finally { setBusy(false); }
  }
  async function shareRmcOnboardingLink() {
    const url='https://trackmyrmc.com/plant-onboarding';
    const message='Join TrackMyRMC to receive and manage RMC quotation requests. Register your plant: '+url;
    try {
      if (navigator.share) {
        await navigator.share({title:'TrackMyRMC Plant Onboarding',text:message,url});
      } else {
        await navigator.clipboard.writeText(message);
        setNotice('Onboarding message copied. Share only with consented supplier contacts.');
      }
    } catch(err) { setError(errorMessage(err)); }
  }

  async function openSupportCase(caseId:string,alertId?:string) {
    setBusy(true);setError('');setSupportReply('');setSupportInternal(false);setSupportStepUp('');
    try {
      const response=await apiClient.get('/api/assistant/support/staff/cases/'+encodeURIComponent(caseId));
      setSupportCase(response.data?.case||null);
      if(alertId) {
        await apiClient.post('/api/assistant/support/staff/alerts/'+encodeURIComponent(alertId)+'/read');
        const remaining=await apiClient.get('/api/assistant/support/staff/alerts');
        setSupportAlerts(remaining.data?.alerts||[]);setSupportAlertsLoaded(true);
      }
    } catch(err) {setError(errorMessage(err));setSupportCase(null);}
    finally {setBusy(false);}
  }

  async function sendSupportReply() {
    if(!supportCase?.id||!supportReply.trim()||!permissions.includes('support.reply'))return;
    setBusy(true);setError('');
    try {
      await apiClient.post('/api/assistant/support/staff/cases/'+encodeURIComponent(String(supportCase.id))+'/replies',{
        message:supportReply.trim(),internal:supportInternal,
      });
      setSupportReply('');setNotice('Support response recorded.');
      const response=await apiClient.get('/api/assistant/support/staff/cases/'+encodeURIComponent(String(supportCase.id)));
      setSupportCase(response.data?.case||null);
    } catch(err){setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  async function updateSupportStatus(status:string) {
    if(!supportCase?.id||!permissions.includes('support.manage'))return;
    setBusy(true);setError('');
    try {
      if(!/^[0-9]{6}$/.test(supportStepUp.trim()))throw new Error('Enter a current authenticator code.');
      await apiClient.post('/api/control-center/step-up',{code:supportStepUp.trim()});
      await apiClient.post('/api/assistant/support/staff/cases/'+encodeURIComponent(String(supportCase.id))+'/status',{status});
      setSupportStepUp('');setNotice('Support case status updated and audited.');
      const response=await apiClient.get('/api/assistant/support/staff/cases/'+encodeURIComponent(String(supportCase.id)));
      setSupportCase(response.data?.case||null);
    } catch(err){setError(errorMessage(err));setSupportStepUp('');}
    finally {setBusy(false);}
  }

  async function decidePlantOrderRequest(outcome: 'await_plant' | 'approve_quotation' | 'decline') {
    if (!orderReviewSelection || orderReviewNote.trim().length < 10 || !/^[0-9]{6}$/.test(orderReviewCode)) return;
    setBusy(true);setError('');
    try {
      await apiClient.post('/api/control-center/step-up',{code:orderReviewCode});
      await apiClient.post('/api/control-center/plant-order-requests/'+encodeURIComponent(orderReviewSelection)+'/decision',{
        outcome, note:orderReviewNote.trim(),
      });
      await loadWorkspace('plant_order_requests',workspaceOffset);
      setNotice('Plant order request updated.');
    } catch (err) {setError(errorMessage(err));}
    finally {setOrderReviewCode('');setBusy(false);}
  }

  async function assignServiceEnquiry(id:string, assignee:string) {
    if(serviceReason.trim().length<10||!/^[0-9]{6}$/.test(serviceStepUp.trim())) return;
    setBusy(true);setError('');
    try {
      await apiClient.post('/api/control-center/step-up',{code:serviceStepUp.trim()});
      await apiClient.patch('/api/control-center/service-enquiries/'+encodeURIComponent(id)+'/assignment',{
        assignee:assignee||null, reason:serviceReason.trim(),
      });
      await loadWorkspace('service_enquiries',workspaceOffset);
      setServiceReason('');setNotice('Service enquiry assignment updated.');
    } catch(err){setError(errorMessage(err));}
    finally {setServiceStepUp('');setBusy(false);}
  }

  async function updateServiceEnquiry(id:string,status:string) {
    if(!permissions.includes('support.manage'))return;
    setBusy(true);setError('');
    try {
      if(serviceReason.trim().length<10||!/^[0-9]{6}$/.test(serviceStepUp.trim()))
        throw new Error('Enter an audit reason (10+ characters) and a fresh authenticator code.');
      await apiClient.post('/api/control-center/step-up',{code:serviceStepUp.trim()});
      await apiClient.patch('/api/admin/service-enquiries/'+encodeURIComponent(id)+'/status',{
        status,reason:serviceReason.trim(),
      });
      setServiceStepUp('');setServiceReason('');setNotice('Service enquiry status updated.');
      const response=await apiClient.get('/api/control-center/collections/service_enquiries',{params:{limit:25,offset:workspaceOffset}});
      setRecords(response.data?.items||[]);
    }catch(err){setError(errorMessage(err));setServiceStepUp('');}
    finally{setBusy(false);}
  }

  async function loadAuthorityAccounts() {
    setBusy(true); setError(''); setShowAuthorityAccounts(true);
    try {
      const response=await apiClient.get('/api/control-center/authority-access');
      setAuthorityAccounts(response.data?.accounts||[]);
    } catch(err) { setError(errorMessage(err)); }
    finally { setBusy(false); }
  }

  async function saveAuthorityAccount(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();setBusy(true);setError('');
    try {
      if (!authorityEmail.trim() || !authorityName.trim() || authorityReason.trim().length<10
        || !/^[0-9]{6}$/.test(authorityAdminCode.trim())) {
        throw new Error('Provide approved email, full name, an audit reason (10+ characters), and a current six-digit authenticator code.');
      }
      await apiClient.post('/api/control-center/step-up',{code:authorityAdminCode.trim()});
      await apiClient.post('/api/control-center/authority-access',{
        email:authorityEmail.trim().toLowerCase(), full_name:authorityName.trim(),
        enabled:authorityEnabled,permissions:authorityGrants,reason:authorityReason.trim(),
      });
      setAuthorityAdminCode('');setAuthorityReason('');
      setNotice('Authority access saved. Previous sessions were revoked.');
      const response=await apiClient.get('/api/control-center/authority-access');
      setAuthorityAccounts(response.data?.accounts||[]);
    } catch(err) {setError(errorMessage(err));setAuthorityAdminCode('');}
    finally {setBusy(false);}
  }

  async function reviewCentralKyc(customerId:string, decision:'approve'|'reject'|'reset') {
    setBusy(true);setError('');
    try {
      if (!/^[0-9]{6}$/.test(centralKycCode.trim()) || centralKycReason.trim().length<10) {
        throw new Error('A current six-digit authenticator code and specific reason (10+ characters) are required.');
      }
      await apiClient.post('/api/control-center/step-up',{code:centralKycCode.trim()});
      await apiClient.post('/api/control-center/customers/'+encodeURIComponent(customerId)+'/kyc/'+decision,
        {reason:centralKycReason.trim()});
      setCentralKycCode('');setCentralKycReason('');
      setNotice('Central Admin KYC decision recorded in the audit log.');
      const response=await apiClient.get('/api/control-center/collections/kyc',{params:{limit:25,offset:0}});
      setRecords(response.data?.items||[]);setWorkspaceOffset(0);
    } catch(err) {setError(errorMessage(err));setCentralKycCode('');}
    finally {setBusy(false);}
  }

  async function reviewAuthorityKyc(customerId:string, approve:boolean) {
    setBusy(true);setError('');
    try {
      if (!/^[0-9]{6}$/.test(authorityReviewCode.trim()) || authorityReviewReason.trim().length<10 || authorityReviewReason.trim().length>500)
        throw new Error('Enter a fresh six-digit authenticator code and a specific reason (10-500 characters).');
      await apiClient.post('/api/authority/auth/step-up',{code:authorityReviewCode.trim()});
      await apiClient.post('/api/staff/customers/'+encodeURIComponent(customerId)+'/kyc/'+(approve?'approve':'reject'),
        {reason:authorityReviewReason.trim()});
      setAuthorityReviewCode('');setAuthorityReviewReason('');
      setNotice('KYC decision recorded in the audit log.');
      const response=await apiClient.get('/api/authority/collections/kyc',{params:{limit:25,offset:0}});
      setRecords(response.data?.items||[]);setWorkspaceOffset(0);
    } catch(err) {setError(errorMessage(err));setAuthorityReviewCode('');}
    finally {setBusy(false);}
  }

  function restartCentralLogin() {
    setOtp(''); setMfaCode(''); setChallengeToken(''); setEnrollment(null);
    setError(''); setNotice(''); setStage('central-login');
  }

  async function sendCentralOtp(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault(); setBusy(true); setError(''); setNotice('');
    try {
      await apiClient.post('/api/admin/auth/otp/send', { email: email.trim() });
      setStage('central-otp');

    } catch (error) {
      setError(errorMessage(error));
    } finally { setBusy(false); }
  }

  async function verifyCentralOtp(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault(); setBusy(true); setError(''); setNotice('');
    try {
      const {data} = await apiClient.post('/api/admin/auth/login', {
        email: email.trim(), otp: otp.trim(),
      });
      if (!data?.challenge_token) throw new Error('The server did not return a valid MFA challenge.');
      setChallengeToken(data.challenge_token);
      setEnrollment(data.enrollment || null);
      setOtp(''); setStage('central-mfa');
    } catch (error) {
      setError(errorMessage(error));
    } finally { setBusy(false); }
  }

  async function verifyCentralMfa(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault(); setBusy(true); setError(''); setNotice('');
    try {
      if (stage === 'central-recover') {
        const {data} = await apiClient.post('/api/admin/auth/recover', {
          challenge_token: challengeToken, code: mfaCode.trim(),
        });
        if (!data?.challenge_token || !data.enrollment) throw new Error('The server did not return authenticator setup.');
        setChallengeToken(data.challenge_token); setEnrollment(data.enrollment);
        setMfaCode(''); setStage('central-mfa');
        return;
      }

      const {data} = await apiClient.post('/api/admin/auth/verify-totp', {
        challenge_token: challengeToken, code: mfaCode.trim(),
      });
      if (!data?.token || data?.user?.role !== 'central_admin') throw new Error('Central Admin session was not established.');
      setAccessToken(data.token);
      setChallengeToken(''); setMfaCode(''); setEnrollment(null);
      if (data.recovery_codes?.length) {
        setUser(data.user); setCentralRecoveryCodes(data.recovery_codes);
        setRecoveryCodesSaved(false); setStage('central-recovery-codes');
      } else {
        const session = await apiClient.get('/api/admin/auth/me');
        setPermissions(session.data?.permissions || []);
        await rememberCentralSession().catch(() => setNotice('Signed in. Session restoration is unavailable in this browser.'));
        setUser(data.user); setStage('authenticated');
      }
    } catch (error) {
      setAccessToken(null);
      setError(errorMessage(error));
    } finally { setBusy(false); }
  }

  async function finishCentralEnrollment(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault(); setBusy(true); setError('');
    try {
      const session = await apiClient.get('/api/admin/auth/me');
      setPermissions(session.data?.permissions || []);
      await rememberCentralSession().catch(() => setNotice('Signed in. Session restoration is unavailable in this browser.'));
      setCentralRecoveryCodes([]); setRecoveryCodesSaved(false); setStage('authenticated');
    } catch (error) {
      setError(errorMessage(error));
    } finally { setBusy(false); }
  }

  async function authorityLogin(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault(); setBusy(true); setError('');
    try {
      const prefix = '/api/authority/auth';
      const response = await apiClient.post(prefix+'/verify-totp', {
        identifier: email.trim(), password: privilegedPassword, code: mfaCode.trim(),
      });
      if (!response.data?.token || response.data?.user?.role !== 'authority') throw new Error('Privileged web session was not established.');
      setAccessToken(response.data.token);
      const session=await apiClient.get(prefix+'/me');
      setPermissions(session.data?.permissions || []);
      setUser(response.data.user); setMfaCode(''); setPrivilegedPassword(''); setStage('authenticated');
    } catch (error) {
      setAccessToken(null);
      setPrivilegedPassword('');
      setError(errorMessage(error));
    } finally { setBusy(false); }
  }

  async function sendEmailOtp(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    // The reserved Central Admin identity must never use Plant Staff OTP:
    // its initial inactive state is expected until email OTP + TOTP enrollment.
    // Reuse the existing dedicated web challenge instead of adding credentials.
    if (email.trim().toLowerCase() === 'support@trackmyrmc.com') {
      await sendCentralOtp(event);
      return;
    }
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await apiClient.post('/api/auth/otp/email/send', { email: email.trim().toLowerCase() });
      setStage('otp');
      setNotice('If this address belongs to an active staff account, a verification code has been sent.');
    } catch (requestError) {
      setError(errorMessage(requestError));
    } finally {
      setBusy(false);
    }
  }

  async function verifyEmailOtp(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const response = await apiClient.post('/api/auth/otp/email/verify', {
        email: email.trim().toLowerCase(),
        otp: otp.trim(),
      });
      const result = response.data;
      if (!result?.challenge_token) throw new Error('The server did not return a valid MFA challenge.');
      setChallengeToken(result.challenge_token);

      if (result.mfa_setup_required || result.status === 'MFA_ENROLLMENT_REQUIRED') {
        const setupResponse = await apiClient.post('/api/auth/staff/mfa/enroll/start', {
          challenge_token: result.challenge_token,
        });
        setEnrollment(setupResponse.data as Enrollment);
        setRecoveryCodesSaved(false);
        setStage('mfa-enroll');
        setNotice('First-time setup required. Add this account to your authenticator and store the recovery codes before continuing.');
      } else {
        setStage(authorityEnrollment ? 'authority-password' : 'mfa-login');
        setNotice(authorityEnrollment
          ? 'Email verified. Set your Authority password using your authenticator code.'
          : 'Email verified. Enter the current authenticator code or an unused recovery code.');
      }
    } catch (requestError) {
      setError(errorMessage(requestError));
    } finally {
      setBusy(false);
    }
  }

  async function confirmEnrollment(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!recoveryCodesSaved) {
      setError('Confirm that you have saved the recovery codes before enabling the authenticator.');
      return;
    }
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const response = await apiClient.post('/api/auth/staff/mfa/enroll/confirm', {
        challenge_token: challengeToken,
        code: mfaCode.trim(),
      });
      if (!response.data?.challenge_token) throw new Error('The server did not return the next MFA challenge.');
      setChallengeToken(response.data.challenge_token);
      setEnrollment(null);
      setMfaCode('');
      setStage(authorityEnrollment ? 'authority-password' : 'mfa-login');
      setNotice(authorityEnrollment
        ? 'Authenticator enabled. Set a distinct Authority password to finish enrollment.'
        : 'Authenticator enabled. Complete staff sign-in with MFA.');
    } catch (requestError) {
      setError(errorMessage(requestError));
    } finally {
      setBusy(false);
    }
  }

  async function completeAuthorityEnrollment(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();setBusy(true);setError('');setNotice('');
    try {
      if (newAuthorityPassword.length < 16 || newAuthorityPassword.length > 128 ||
        newAuthorityPassword !== confirmAuthorityPassword || !/^[0-9]{6}$/.test(mfaCode.trim()))
        throw new Error('Use a distinct 16-128 character password, matching confirmation, and a six-digit authenticator code.');
      await apiClient.post('/api/authority/auth/set-initial-password',{
        challenge_token:challengeToken,password:newAuthorityPassword,code:mfaCode.trim(),
      });
      setNewAuthorityPassword('');setConfirmAuthorityPassword('');
      setMfaCode('');setChallengeToken('');setAuthorityEnrollment(false);
      setStage('authority-login');
      setNotice('Authority credentials enrolled. Sign in with your password and authenticator.');
    } catch(requestError) {setError(errorMessage(requestError));}
    finally{setBusy(false);}
  }

  async function verifyMfa(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const response = await apiClient.post('/api/auth/staff/mfa/verify-totp', {
        challenge_token: challengeToken,
        code: mfaCode.trim(),
      });
      const auth = response.data;
      const signedInUser = auth?.user as StaffUser | undefined;
      if (!auth?.token || !signedInUser?.role) {
        throw new Error('The server response did not contain a valid authenticated session.');
      }
      const allowedRoles = ['plant_owner','dispatcher', 'operator', 'supervisor', 'quality_engineer', 'store_manager', 'accountant', 'fleet_manager', 'owner', 'admin'];
      if (!allowedRoles.includes(signedInUser.role)) {
        throw new Error('This account is not authorized for staff portal access.');
      }
      setAccessToken(auth.token);
      setUser(signedInUser);
      setMfaCode('');
      setChallengeToken('');
      setStage('authenticated');
    } catch (requestError) {
      setError(errorMessage(requestError));
    } finally {
      setBusy(false);
    }
  }

  async function rotateWebPassword(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();setBusy(true);setError('');setNotice('');
    try {
      if(user?.role !== 'authority'
        || newWebPassword.length<16 || newWebPassword.length>128
        || newWebPassword!==newWebPasswordConfirm || newWebPassword===oldWebPassword
        || !/^[0-9]{6}$/.test(rotationCode.trim()) || rotationReason.trim().length<10) {
        throw new Error('Current password, distinct 16-128 character new password, matching confirmation, current authenticator code and audit reason are required.');
      }
      await apiClient.post('/api/authority/auth/change-password',{
        current_password:oldWebPassword,new_password:newWebPassword,
        code:rotationCode.trim(),reason:rotationReason.trim(),
      });
      setOldWebPassword('');setNewWebPassword('');setNewWebPasswordConfirm('');
      setRotationCode('');setRotationReason('');
      await logout('Password rotated. All existing privileged sessions were revoked; sign in again.');
    }catch(err){setError(errorMessage(err));}
    finally{setBusy(false);}
  }

  async function logout(message?: string) {
    setBusy(true);
    if (user?.role === 'central_admin') markCentralSignedOut();
    let revokedOnServer = false;
    try {
      await apiClient.post(user?.role === 'central_admin' ? '/api/admin/auth/logout' : user?.role === 'authority' ? '/api/authority/auth/logout' : '/api/auth/logout', {}, {withCredentials:user?.role === 'central_admin'});
      revokedOnServer = true;
    } catch {
      // Always clear this browser session, even if the server is temporarily unreachable.
    } finally {
      setAccessToken(null);
      window.history.replaceState(null,'',window.location.pathname + window.location.search);
      // Remount the entire workspace: every record, password, MFA code and
      // unsent draft belongs to one authenticated account only.
      onSignedOut(message || (revokedOnServer
        ? 'Signed out and server session revoked.'
        : 'Signed out locally. Server revocation could not be confirmed; the session expires automatically.'));
    }
  }

  const visibleMenu=ADMIN_MENU.filter(item=>item.permissions.every(permission=>permissions.includes(permission)));
  const centralStep = CENTRAL_STEP[stage];
  const activeWorkspace = visibleMenu.find(item=>item.page===adminScreen);
  useEffect(()=>{
    if (stage==='authenticated' && user?.role==='central_admin' && !activeWorkspace) {
      window.history.replaceState(null,'','#/admin/dashboard');
      setAdminScreen('dashboard');
    }
  }, [activeWorkspace, stage, user?.role]);
  const isDark=appearance==='dark'||(appearance==='system'&&systemDark);
  const isCentral = stage === 'authenticated' && user?.role === 'central_admin';
  const menuGroups = [
    {label:'Operations',items:visibleMenu.filter(item=>!ADMINISTRATION_PAGES.has(item.page))},
    {label:'Administration',items:visibleMenu.filter(item=>ADMINISTRATION_PAGES.has(item.page))},
  ];
  const inputStyle: React.CSSProperties = {
    width: '100%', boxSizing: 'border-box', padding: '12px 14px', marginTop: 7,
    borderRadius: 9, border: '1px solid var(--tm-control-outline)', background: 'var(--tm-panel)', color: 'var(--tm-text)',
    fontSize: 16, outlineOffset: 2,
  };
  const buttonStyle: React.CSSProperties = {
    width: '100%', padding: '12px 16px', border: 0, borderRadius: 9, marginTop: 16,
    background: busy ? 'var(--tm-raised)' : 'var(--tm-orange-action)', color: busy ? 'var(--tm-text)' : 'var(--tm-on-action)', fontWeight: 700,
    fontSize: 15, cursor: busy ? 'wait' : 'pointer',
  };

  const workspaceFeedback = workspaceLoading
    ? <p role="status">Loading records…</p>
    : workspaceError
      ? <div role="alert"><p>{workspaceError}</p><button type="button" disabled={busy}
          onClick={()=>void loadWorkspace(workspace,workspaceOffset)}>Retry loading records</button></div>
      : records.length === 0 ? <p>No records on this page.</p> : null;

  const supportWorkspace = workspace === 'support' && permissions.includes('support.view') && (
                  <section aria-label="Support case management" style={{border:'1px solid var(--tm-border)',borderRadius:12,padding:14,marginTop:14}}>
                    <h3 style={{fontSize:16}}>Customer Support Operations</h3>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>Open a case to view its conversation. Replies and status changes use dedicated server-enforced permissions.</p>
                    {permissions.includes('support.reply') && (
                      <div role="region" aria-label="Internal support follow-up alerts" style={{padding:12,margin:'8px 0',border:'1px solid var(--tm-border)',borderRadius:8}}>
                        <strong>Support follow-up inbox</strong>
                        <p style={{fontSize:12,color:'var(--tm-muted)'}}>Staff-only reminders. Opening an alert marks it read, but does not resolve the case or alter its SLA.</p>
                        {supportAlerts.filter(alert=>!alert.is_read).map(alert=>(
                          <button type="button" key={String(alert.id)} disabled={busy}
                            onClick={()=>void openSupportCase(String(alert.case_id),String(alert.id))}
                            style={{...buttonStyle,width:'auto',background:'var(--tm-raised)',color:'var(--tm-text)',marginRight:8,marginTop:5}}>
                            Review due case · {String(alert.case_id).slice(0,8)}
                          </button>
                        ))}
                        {supportAlertsLoaded && !supportAlerts.some(alert=>!alert.is_read) && <p aria-live="polite" style={{fontSize:12}}>No unread follow-up reminders.</p>}
                      </div>
                    )}
                    <div style={{display:'flex',gap:8,flexWrap:'wrap'}}>
                      {records.map(row=><button type="button" key={String(row.id)} disabled={busy}
                        style={{...buttonStyle,width:'auto',background:'var(--tm-raised)',color:'var(--tm-text)',marginTop:0}}
                        onClick={()=>void openSupportCase(String(row.id))}>Open {String(row.subject||row.id)}</button>)}
                    </div>
                    {supportCase && <div style={{borderTop:'1px solid var(--tm-border)',paddingTop:12,marginTop:12,display:'grid',gap:8}}>
                      <strong>{String(supportCase.case_number||'Support case')} · {String(supportCase.status||'')}</strong>
                      <p>{String(supportCase.subject||'')}</p>
                      <div style={{maxHeight:360,overflowY:'auto',display:'grid',gap:7}}>
                        {((supportCase.messages||[]) as Array<Record<string,unknown>>).map((entry,i)=>
                          <div key={String(entry.id||i)} style={{background:'var(--tm-raised)',borderRadius:8,padding:10,fontSize:13}}>
                            <strong>{entry.internal?'Internal note':'Conversation'}</strong><div>{String(entry.message||'')}</div>
                          </div>)}
                      </div>
                      {permissions.includes('support.reply') && <>
                        <label>Reply or note<textarea rows={3} maxLength={1000} value={supportReply} onChange={e=>setSupportReply(e.target.value)}
                          style={inputStyle} disabled={busy}/></label>
                        <label style={{display:'flex',alignItems:'center',gap:8}}><input type="checkbox" checked={supportInternal}
                          onChange={e=>setSupportInternal(e.target.checked)} disabled={busy}/>Internal note (not visible to customer)</label>
                        <button type="button" disabled={busy||!supportReply.trim()} onClick={()=>void sendSupportReply()} style={{...buttonStyle,width:'auto'}}>
                          {supportInternal?'Save internal note':'Send support reply'}</button>
                      </>}
                      {permissions.includes('support.manage') && <>
                        <label>Fresh authenticator code for status change<input type="password" inputMode="numeric" maxLength={6}
                          value={supportStepUp} onChange={e=>setSupportStepUp(e.target.value)} style={inputStyle} disabled={busy}/></label>
                        <div style={{display:'flex',gap:8,flexWrap:'wrap'}}>
                          {['OPEN','IN_PROGRESS','RESOLVED','CLOSED'].filter(x=>x!==supportCase.status).map(status=>
                            <button type="button" key={status} disabled={busy||supportStepUp.length!==6}
                              style={{...buttonStyle,width:'auto',background:'var(--tm-raised)',color:'var(--tm-text)'}} onClick={()=>void updateSupportStatus(status)}>{status.replace('_',' ')}</button>)}
                        </div>
                      </>}
                    </div>}
                  </section>
                );

  return (
    <main className={`tm-admin-root ${isDark?'tm-dark':'tm-light'} ${stage==='authenticated'?'tm-portal':'tm-auth-page'}`}>
      <section className={stage==='authenticated'?'tm-authenticated-shell':'tm-login-shell'} aria-labelledby="portal-title">
        {!isCentral && <>
          {stage!=='authenticated' && <div className="tm-login-toolbar">
            <button type="button" className="tm-theme-button"
              aria-label={isDark?'Switch to light theme':'Switch to dark theme'}
              onClick={()=>setAppearance(isDark?'light':'dark')}>
              {isDark?<TrackIcon name="theme-light" size={19} />:<TrackIcon name="theme-dark" size={19} />}
            </button>
          </div>}
          <header className="tm-titlebar">
            <img src={trackMyRmcMark} alt="TrackMyRMC official logo" className="tm-brand-logo"/>
            <div className="tm-titlecopy">
              <h1 id="portal-title" tabIndex={-1} ref={heading}>
                {stage === 'checking-session' ? 'Control Center' : stage === 'authenticated' ? 'Command Center' : centralStep ? 'Central Admin sign in' : stage === 'authority-login' ? 'Delegated Authority sign in' : 'Verified email sign in'}
              </h1>
              {centralStep && <p>{stage==='central-mfa' && enrollment?'Scan the QR code to set up your authenticator.':centralStep.label}</p>}
            </div>
          </header>
        </>}

        {centralStep && stage !== 'central-recovery-codes' && <ol className="tm-signin-steps" aria-label="Sign-in progress">
          {([{label:'Email',icon:'staff-email'},{label:'Email code',icon:'otp'},{label:'Authenticator',icon:'authenticator'}] as const).map(({label,icon},index)=>
            <li key={label} aria-current={centralStep.step===index+1?'step':undefined}>
              {centralStep.step>index+1?<TrackIcon name="success" size={16} />:<TrackIcon name={icon} size={16} />}
              <span>{label}</span>
            </li>)}
        </ol>}
        {stage === 'checking-session' && <div className="tm-session-check">
          {error ? <><button type="button" style={buttonStyle} onClick={()=>{setError('');setSessionCheck(value=>value+1);}}>Retry session check</button><button className="tm-auth-back" type="button" onClick={()=>{setError('');setStage('central-login');}}>Go to sign in</button></>
            : <p role="status">Checking your session…</p>}
        </div>}
        {!isCentral && error && <div className="tm-feedback tm-feedback-error" role="alert">{error}</div>}
        {!isCentral && notice && <div className="tm-feedback tm-feedback-success" role="status">{notice}</div>}

        {stage === 'central-login' && (
          <>
            <form onSubmit={sendCentralOtp}>
              <label htmlFor="central-email">Approved administrator email</label>
              <input id="central-email" type="email" autoComplete="username" required value={email} onChange={e => setEmail(e.target.value)} style={inputStyle} disabled={busy} />
              <button type="submit" disabled={busy} style={buttonStyle}>{busy?'Sending…':'Send email verification code'}</button>
            </form>
            <div className="tm-signin-alternatives">
              <button type="button" disabled={busy} onClick={() => {setStage('authority-login');setError('');setMfaCode('');}}>Delegated Authority sign in</button>
              <button type="button" disabled={busy} onClick={() => {setAuthorityEnrollment(false);setStage('email');setError('');setMfaCode('');}}>Plant staff / approved MFA setup</button>
            </div>
          </>
        )}

        {stage === 'central-otp' && (
          <form onSubmit={verifyCentralOtp}>
            <label htmlFor="central-otp">Email verification code</label>
            <input id="central-otp" inputMode="numeric" autoComplete="one-time-code" required pattern="[0-9]{6}" maxLength={6}
              value={otp} onChange={e=>setOtp(e.target.value)} style={inputStyle} disabled={busy} />
            <button type="submit" disabled={busy} style={buttonStyle}>{busy?'Verifying…':'Verify email code'}</button>
            <button type="button" disabled={busy} onClick={restartCentralLogin}
              className="tm-auth-back"><TrackIcon name="back" size={16} />Start over or request a new code</button>
          </form>
        )}

        {((stage === 'central-mfa' && !enrollment) || stage === 'central-recover') && (
          <form onSubmit={verifyCentralMfa}>
            <label htmlFor="central-code">{stage === 'central-recover' ? 'Unused recovery code' : 'Authenticator code'}</label>
            <input id="central-code" autoComplete="one-time-code" required
              inputMode={stage === 'central-recover' ? 'text' : 'numeric'} maxLength={stage === 'central-recover' ? 9 : 6}
              pattern={stage === 'central-recover' ? '[A-Za-z0-9]{4}-?[A-Za-z0-9]{4}' : '[0-9]{6}'}
              value={mfaCode} onChange={e=>setMfaCode(e.target.value)} style={inputStyle} disabled={busy} />
            <button type="submit" disabled={busy} style={buttonStyle}>
              {busy?'Verifying…':stage==='central-recover'?'Verify recovery code':'Verify authenticator and sign in'}
            </button>
            {stage === 'central-mfa' && (
              <button type="button" disabled={busy} onClick={()=>{setMfaCode('');setError('');setStage('central-recover');}}
                style={{...buttonStyle,background:'transparent',color:'var(--tm-focus)',border:'1px solid var(--tm-border)'}}>Recover with a saved code</button>
            )}
            <button type="button" disabled={busy} onClick={stage==='central-recover' ? ()=>{setMfaCode('');setError('');setStage('central-mfa');} : restartCentralLogin}
              className="tm-auth-back"><TrackIcon name="back" size={16} />{stage==='central-recover'?'Back to authenticator':'Start over'}</button>
          </form>
        )}

        {stage === 'central-recovery-codes' && (
          <form onSubmit={finishCentralEnrollment}>
            <h2 style={{fontSize:19}}>Save your recovery codes</h2>
            <p style={{color:'var(--tm-muted)'}}>Store these codes securely. Each code can be used once with a verified email to enroll a replacement authenticator.</p>
            <ul className="tm-recovery-codes">
              {centralRecoveryCodes.map(code=><li key={code}><code>{code}</code></li>)}
            </ul>
            <label className="tm-recovery-confirm"><input type="checkbox" checked={recoveryCodesSaved} onChange={e=>setRecoveryCodesSaved(e.target.checked)} />
              I have saved the recovery codes
            </label>
            <button type="submit" disabled={busy || !recoveryCodesSaved} style={buttonStyle}>Continue to Control Center</button>
          </form>
        )}

        {stage === 'authority-login' && (
          <form onSubmit={authorityLogin}>
            <label htmlFor="authority-login-email">Approved Authority email</label>
            <input id="authority-login-email" type="email" autoComplete="username" required value={email} onChange={e=>setEmail(e.target.value)} style={inputStyle} disabled={busy}/>
            <label htmlFor="authority-login-password" style={{display:'block',marginTop:18}}>Account password</label>
            <input id="authority-login-password" type="password" autoComplete="current-password" required minLength={12} maxLength={128}
              value={privilegedPassword} onChange={e=>setPrivilegedPassword(e.target.value)} style={inputStyle} disabled={busy}/>
            <label htmlFor="authority-login-code" style={{display:'block',marginTop:18}}>Authenticator code</label>
            <input id="authority-login-code" inputMode="numeric" autoComplete="one-time-code" required pattern="[0-9]{6}" maxLength={6} value={mfaCode} onChange={e=>setMfaCode(e.target.value)} style={inputStyle} disabled={busy}/>
            <button type="submit" disabled={busy} style={buttonStyle}>Sign in with password + authenticator</button>
            <button type="button" onClick={()=>{setAuthorityEnrollment(true);setStage('email');setError('');setMfaCode('');}} style={{...buttonStyle,background:'transparent',color:'var(--tm-focus)',border:'1px solid var(--tm-border)'}}>First sign-in: verify email and enroll authenticator</button>
            <button type="button" onClick={()=>{setStage('central-login');setError('');setMfaCode('');}} style={{...buttonStyle,background:'transparent',color:'var(--tm-focus)',border:'1px solid var(--tm-border)'}}>Central Admin sign in</button>
          </form>
        )}

        {stage === 'email' && (
          <form onSubmit={sendEmailOtp}>
            <label htmlFor="email" style={{ display: 'block', marginTop: 18, fontWeight: 650 }}>Registered work email</label>
            <input id="email" name="email" type="email" autoComplete="username" required value={email}
              onChange={(event) => setEmail(event.target.value)} style={inputStyle} disabled={busy} />
            <button type="submit" disabled={busy} style={buttonStyle}>{busy ? 'Sending…' : 'Send email verification code'}</button>
          </form>
        )}

        {stage === 'otp' && (
          <form onSubmit={verifyEmailOtp}>
            <p style={{ color: 'var(--tm-muted)' }}>Verification for <strong>{email}</strong></p>
            <label htmlFor="email-otp" style={{ display: 'block', marginTop: 18, fontWeight: 650 }}>Email verification code</label>
            <input id="email-otp" name="otp" type="text" inputMode="numeric" autoComplete="one-time-code" required
              maxLength={12} value={otp} onChange={(event) => setOtp(event.target.value)} style={inputStyle} disabled={busy} />
            <button type="submit" disabled={busy} style={buttonStyle}>{busy ? 'Verifying…' : 'Verify email code'}</button>
            <button type="button" disabled={busy} onClick={() => { setStage('email'); setOtp(''); setError(''); setNotice(''); }}
              style={{ ...buttonStyle, background:'transparent',color:'var(--tm-focus)', border: '1px solid var(--tm-border)' }}>Use another email</button>
          </form>
        )}

        {(stage === 'mfa-enroll' || stage === 'central-mfa') && enrollment && (
          <form onSubmit={stage === 'central-mfa' ? verifyCentralMfa : confirmEnrollment}>
            <h2 style={{ fontSize: 19 }}>Set up your authenticator</h2>
            <p style={{ color: 'var(--tm-muted)', lineHeight: 1.6 }}>Open Google Authenticator or another compatible app, choose <strong>Add account → Scan a QR code</strong>, and scan the code below. The issuer <strong>TrackMyRMC</strong> and account <strong>{enrollment.account}</strong> are included automatically.</p>
            <AuthenticatorQr uri={enrollment.otpauth_uri} />
            <p style={{ color: 'var(--tm-muted)', fontSize: 13, lineHeight: 1.6 }}>If setup and the authenticator are on the same device, select <strong>Enter a setup key</strong> instead. Name the entry <strong>TrackMyRMC ({enrollment.account})</strong>, use <strong>Time-based</strong> and the key below. A standalone manual key cannot auto-fill the account name.</p>
            <label htmlFor="manual-key" style={{ display: 'block', fontWeight: 650 }}>Authenticator setup key</label>
            <textarea id="manual-key" readOnly value={enrollment.manual_key} rows={2}
              style={{ ...inputStyle, resize: 'vertical', fontFamily: 'monospace' }} />
            <p style={{color:'var(--tm-warning-text)',fontSize:13,lineHeight:1.6}}>Use only the QR code or key from this current email-verified setup. Restarting or requesting another email challenge invalidates an unfinished earlier key. Turn on automatic date and time on the authenticator device, then submit a fresh six-digit code before the challenge expires. Codes used for an earlier successful action cannot be reused.</p>
            <details style={{ marginTop: 12 }}>
              <summary style={{ cursor: 'pointer', color: 'var(--tm-focus)' }}>Show otpauth URI</summary>
              <textarea readOnly value={enrollment.otpauth_uri} rows={3} style={{ ...inputStyle, resize: 'vertical', fontFamily: 'monospace' }} />
            </details>
            {stage === 'mfa-enroll' && (
            <div style={{ marginTop: 16, padding: 14, borderRadius: 10, border: '1px solid var(--tm-control-outline)', background: 'var(--tm-selected-surface)' }}>
              <strong style={{ color: 'var(--tm-warning-text)' }}>Save these recovery codes now</strong>
              <p style={{ margin: '6px 0 10px', color: 'var(--tm-warning-text)', fontSize: 13 }}>Each code is single-use. This screen will not show them again after setup.</p>
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(2, minmax(0, 1fr))', gap: 8 }}>
                {enrollment.recovery_codes.map((recoveryCode) => (
                  <code key={recoveryCode} style={{ padding: 8, background: 'var(--tm-raised)', color: 'var(--tm-text)', borderRadius: 6, textAlign: 'center' }}>{recoveryCode}</code>
                ))}
              </div>
              <label style={{ display: 'flex', gap: 9, alignItems: 'flex-start', marginTop: 12, lineHeight: 1.4 }}>
                <input type="checkbox" checked={recoveryCodesSaved} onChange={(event) => setRecoveryCodesSaved(event.target.checked)} />
                I have saved these recovery codes in a secure place.
              </label>
            </div>
            )}
            <label htmlFor="enroll-code" style={{ display: 'block', marginTop: 18, fontWeight: 650 }}>6-digit authenticator code</label>
            <input id="enroll-code" type="text" inputMode="numeric" autoComplete="one-time-code" required maxLength={6} pattern="[0-9]{6}"
              value={mfaCode} onChange={(event) => setMfaCode(event.target.value)} style={inputStyle} disabled={busy} />
            <button type="submit" disabled={busy || (stage === 'mfa-enroll' && !recoveryCodesSaved)} style={buttonStyle}>{busy ? 'Enabling…' : 'Confirm authenticator setup'}</button>
            {stage === 'central-mfa' && (
              <button type="button" disabled={busy} onClick={restartCentralLogin}
                style={{...buttonStyle,background:'transparent',color:'var(--tm-focus)',border:'1px solid var(--tm-border)'}}>Start over</button>
            )}
          </form>
        )}

        {stage === 'authority-password' && (
          <form onSubmit={completeAuthorityEnrollment}>
            <h2 style={{fontSize:19}}>Set your private Authority password</h2>
            <p style={{color:'var(--tm-muted)'}}>This one-time step requires your approved work-email challenge and enrolled authenticator. It never signs you into Expo.</p>
            <label htmlFor="authority-initial-password">New password (16-128 characters)</label>
            <input id="authority-initial-password" type="password" autoComplete="new-password" required minLength={16}
              maxLength={128} value={newAuthorityPassword} onChange={e=>setNewAuthorityPassword(e.target.value)}
              style={inputStyle} disabled={busy}/>
            <label htmlFor="authority-confirm-password" style={{display:'block',marginTop:14}}>Confirm password</label>
            <input id="authority-confirm-password" type="password" autoComplete="new-password" required minLength={16}
              maxLength={128} value={confirmAuthorityPassword} onChange={e=>setConfirmAuthorityPassword(e.target.value)}
              style={inputStyle} disabled={busy}/>
            <label htmlFor="authority-enrollment-code" style={{display:'block',marginTop:14}}>Current authenticator code</label>
            <input id="authority-enrollment-code" inputMode="numeric" autoComplete="one-time-code" required
              pattern="[0-9]{6}" maxLength={6} value={mfaCode} onChange={e=>setMfaCode(e.target.value)}
              style={inputStyle} disabled={busy}/>
            <button type="submit" disabled={busy} style={buttonStyle}>Finish Authority enrollment</button>
          </form>
        )}

        {stage === 'mfa-login' && (
          <form onSubmit={verifyMfa}>
            <label htmlFor="mfa-code" style={{ display: 'block', marginTop: 18, fontWeight: 650 }}>Authenticator or recovery code</label>
            <input id="mfa-code" type="text" autoComplete="one-time-code" required maxLength={16}
              value={mfaCode} onChange={(event) => setMfaCode(event.target.value)} style={inputStyle} disabled={busy} />
            <button type="submit" disabled={busy} style={buttonStyle}>{busy ? 'Verifying…' : 'Verify MFA and sign in'}</button>
            <button type="button" onClick={()=>{setStage('authority-login');setMfaCode('');setChallengeToken('');setError('');}}
              style={{...buttonStyle,background:'transparent',color:'var(--tm-focus)',border:'1px solid var(--tm-border)'}}>Authority enrolled? Continue to dedicated Authority sign in</button>
          </form>
        )}

        {stage === 'authenticated' && user && (
          <div className={'tm-workspace '+(isCentral?'tm-workspace-central':'tm-workspace-authority')}>
            {isCentral&&<aside className="tm-sidebar" aria-label="Super Admin sidebar">
              <div className="tm-sidebar-brand">
                <img src={trackMyRmcMark} alt="TrackMyRMC official logo" className="tm-brand-logo"/>
                <span>TrackMyRMC</span>
              </div>
              <nav aria-label="Control Center sections">
                {menuGroups.map(group=>
                  <div className="tm-sidebar-group" key={group.label}>
                    <p>{group.label}</p>
                    {group.items.map(item=>
                      <button key={item.page} type="button" ref={adminScreen===item.page?currentNavItem:undefined}
                        className={'tm-sidebar-link '+(adminScreen===item.page?'is-current':'')}
                        aria-current={adminScreen===item.page?'page':undefined}
                        onClick={()=>navigateAdmin(item.page)}>
                        <TrackIcon name={item.icon} size={18} />
                        <span>{item.label}</span>{item.page==='chats'&&chatUnread>0&&<em className="tm-unread">{chatUnread}</em>}
                      </button>
                    )}
                  </div>
                )}
              </nav>
              <button type="button" className="tm-sidebar-logout" disabled={busy} onClick={()=>void logout()}>
                <TrackIcon name="logout" size={17} /> Sign out
              </button>
            </aside>}
            <div className={'tm-workspace-content tm-view-'+adminScreen}>
            {isCentral && <header className="tm-workspace-heading">
              <div>
                <h1 id="portal-title">Command Center</h1>
                <h2 tabIndex={-1} ref={workspaceHeading}>{activeWorkspace?.label || 'Dashboard'}</h2>
              </div>
              <div className="tm-workspace-actions">
                {adminScreen!=='dashboard' && <button type="button" className="tm-workspace-button" onClick={()=>navigateAdmin('dashboard')}>
                  <TrackIcon name="back" size={16} />Back to dashboard
                </button>}
                <button type="button" onClick={()=>setShowAdminNotices(value=>!value)}
                  className="tm-workspace-button" aria-expanded={showAdminNotices}
                  aria-label="Review admin notifications" aria-description={adminUnread>0?`${adminUnread} unread`:undefined}>
                  <TrackIcon name="notifications" size={17} /> Notifications {adminUnread>0&&<span className="tm-unread">{adminUnread}</span>}
                </button>
              </div>
            </header>}
            {isCentral && error && <div className="tm-feedback tm-feedback-error" role="alert">{error}</div>}
            {isCentral && notice && <div className="tm-feedback tm-feedback-success" role="status">{notice}</div>}
            {!isCentral && <div className="tm-identity-strip" style={{ marginTop: 20, padding: 16, border: '1px solid var(--tm-border)', borderRadius: 10,
              display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,220px),1fr))',gap:8 }}>
              <p style={{ margin: '0 0 8px' }}><strong>Signed in as</strong> {user.full_name || user.email || user.phone || 'Staff user'}</p>
              <p style={{ margin: '0 0 8px' }}><strong>Role</strong> {user.role}</p>
            </div>}
            {user.role === 'authority' && (
              <details style={{marginTop:14,padding:14,border:'1px solid var(--tm-border)',borderRadius:10}}>
                <summary style={{cursor:'pointer',fontWeight:700}}>Account security · Change password</summary>
                <p style={{fontSize:12,color:'var(--tm-muted)'}}>Requires your current password, authenticator and audit reason. Every session will be revoked.</p>
                <form onSubmit={rotateWebPassword}>
                  <label htmlFor="rotate-current">Current password</label>
                  <input id="rotate-current" type="password" autoComplete="current-password" required
                    value={oldWebPassword} onChange={e=>setOldWebPassword(e.target.value)} style={inputStyle} disabled={busy}/>
                  <label htmlFor="rotate-new" style={{display:'block',marginTop:12}}>New password (16-128 characters)</label>
                  <input id="rotate-new" type="password" autoComplete="new-password" required minLength={16} maxLength={128}
                    value={newWebPassword} onChange={e=>setNewWebPassword(e.target.value)} style={inputStyle} disabled={busy}/>
                  <label htmlFor="rotate-confirm" style={{display:'block',marginTop:12}}>Confirm new password</label>
                  <input id="rotate-confirm" type="password" autoComplete="new-password" required minLength={16} maxLength={128}
                    value={newWebPasswordConfirm} onChange={e=>setNewWebPasswordConfirm(e.target.value)} style={inputStyle} disabled={busy}/>
                  <label htmlFor="rotate-code" style={{display:'block',marginTop:12}}>Current authenticator code</label>
                  <input id="rotate-code" type="password" inputMode="numeric" autoComplete="one-time-code" required
                    maxLength={6} pattern="[0-9]{6}" value={rotationCode} onChange={e=>setRotationCode(e.target.value)}
                    style={inputStyle} disabled={busy}/>
                  <label htmlFor="rotate-reason" style={{display:'block',marginTop:12}}>Reason (10-500 characters)</label>
                  <textarea id="rotate-reason" required minLength={10} maxLength={500} rows={2}
                    value={rotationReason} onChange={e=>setRotationReason(e.target.value)} style={inputStyle} disabled={busy}/>
                  <button type="submit" style={buttonStyle} disabled={busy}>Rotate password and sign out everywhere</button>
                </form>
              </details>
            )}
            {!isCentral&&<div className="tm-health-strip" style={{ marginTop: 14, padding: 16, border: '1px solid var(--tm-border)', borderRadius: 10 }}>
              <h2 style={{ marginTop: 0, fontSize: 18 }}>Service health</h2>
              <p><strong>API:</strong> {health?.status || 'Unavailable'}</p>
              <p><strong>Database:</strong> {health?.database || 'Not confirmed'}</p>
              <p><strong>Environment:</strong> {health?.environment || 'Unknown'}</p>
              <p style={{ color: 'var(--tm-muted)', fontSize: 12 }}>Service availability must be verified live. Privileged actions require recent authenticator verification.</p>
            </div>}
            {isCentral && showAdminNotices && (
                <section className="tm-notifications-panel" aria-label="Admin notifications">
                  <div className="tm-notifications-heading">
                    <h3>Notifications</h3>
                    <div style={{display:'flex',gap:8}}>
                      <button type="button" disabled={busy} onClick={()=>void loadAdminNotices()} style={{...buttonStyle,width:'auto',marginTop:0,padding:'7px 10px'}}>Refresh</button>
                      <button type="button" disabled={busy||adminUnread===0} onClick={()=>void markAdminNoticesRead()} style={{...buttonStyle,width:'auto',marginTop:0,padding:'7px 10px',background:'var(--tm-raised)',color:'var(--tm-text)'}}>Mark all read</button>
                    </div>
                  </div>
                  {adminNoticeError && <p role="alert">{adminNoticeError}</p>}
                  {adminNotices.map(item=><article key={item.id} className="tm-notification">
                    <div style={{display:'flex',gap:8,alignItems:'center'}}><strong style={{fontSize:13}}>{item.title}</strong>{!item.read&&<span style={{fontSize:11,color:'var(--tm-success-text)'}}>New</span>}</div>
                    <p style={{fontSize:12,color:'var(--tm-muted)',margin:'4px 0'}}>{item.body}</p>
                    {(['plant_onboarding','plant_owner_registration','plant_order_review','rmc_rfq_lead','plant_profile','kyc'].includes(item.event)) && (
                      <button type="button" style={{...buttonStyle,width:'auto',marginTop:4,padding:'6px 10px',fontSize:12}}
                        onClick={()=>void openAdminApproval(item.event)}>Open matching review queue</button>
                    )}
                  </article>)}
                  {!adminNotices.length&&!adminNoticeError&&<p>No notifications to show.</p>}
                </section>
            )}
            {isCentral && adminScreen==='dashboard' && (
              <div className="tm-dashboard">
                {adminOverviewError&&permissions.includes('system.view')&&<div role="alert" className="tm-feedback tm-feedback-error">{adminOverviewError}</div>}
                {(permissions.includes('support.manage') || (permissions.includes('system.view') && adminKpis.length>0)) &&
                  <section className="tm-kpi-row" aria-label="Dashboard live KPI tiles">
                    {permissions.includes('system.view')&&adminKpis.slice(0,4).map(item=><div className="tm-kpi-card" key={item.label}>
                      <small>{item.label}</small><strong>{String(item.value)}</strong>
                    </div>)}
                    {permissions.includes('support.manage')&&<button type="button" className="tm-kpi-card tm-kpi-chat" onClick={()=>navigateAdmin('chats')}>
                      <small>Unread WhatsApp chats</small><strong>{chatStats?.unread ?? 'Unavailable'}</strong>
                    </button>}
                  </section>
                }
                {menuGroups.map(group=>{
                  const cards = group.items.filter(item=>!['dashboard','settings','account'].includes(item.page));
                  return cards.length>0 && <section className="tm-dashboard-section" key={group.label} aria-label={group.label==='Operations'?'Dashboard module cards':'Administration module cards'}>
                    <h3>{group.label}</h3>
                    <div className="tm-module-grid">
                      {cards.map(item=><button type="button" key={item.page}
                        className="tm-module-card" onClick={()=>navigateAdmin(item.page)}
                        aria-label={'Open '+item.label}>
                        <span className="tm-module-icon" aria-hidden="true"><TrackIcon name={item.icon} size={20} /></span>
                        <span className="tm-module-copy"><strong>{item.label}</strong><span className="tm-module-desc">{item.caption}</span></span>
                        <ChevronRight size={16} strokeWidth={1.5} aria-hidden="true" className="tm-module-arrow"/>
                      </button>)}
                    </div>
                  </section>;
                })}
              </div>
            )}
            {user.role === 'central_admin' && adminScreen==='overview' && permissions.includes('system.view') && (
              <section id="platform-overview" aria-label="Platform overview" style={{ marginTop: 14, padding: 16, border: '1px solid var(--tm-border)', borderRadius: 10 }}>
                <h2 style={{ marginTop: 0, fontSize: 18 }}>Live platform overview</h2>
                {adminOverviewError && <p role="alert" style={{ color: 'var(--tm-error-text)' }}>Unable to load overview: {adminOverviewError}</p>}
                {!adminOverviewError && adminKpis.length === 0 && <p style={{ color: 'var(--tm-muted)' }}>No overview data available.</p>}
                <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%,175px),1fr))', gap: 10 }}>
                  {adminKpis.map((item) => (
                    <div key={item.label} style={{ padding: 12, border: '1px solid var(--tm-border)', borderRadius: 8, background: 'var(--tm-raised)' }}>
                      <div style={{ color: 'var(--tm-muted)', fontSize: 12 }}>{item.label}</div>
                      <strong style={{ fontSize: 22 }}>{String(item.value)}</strong>
                    </div>
                  ))}
                </div>
                <h3 className="tm-health-heading">Service health</h3>
                <dl className="tm-detail-list">
                  <div><dt>API</dt><dd>{health?.status||'Unavailable'}</dd></div>
                  <div><dt>PostgreSQL</dt><dd>{health?.database||'Not confirmed'}</dd></div>
                  <div><dt>Environment</dt><dd>{health?.environment||'Unknown'}</dd></div>
                </dl>
              </section>
            )}
            {user.role === 'central_admin' && adminScreen==='visibility' && permissions.includes('plant.view') && permissions.includes('user.view') && permissions.includes('plant_owners.manage') && (
              <PlantVisibility />
            )}
            {user.role === 'central_admin' && adminScreen==='plants' && permissions.includes('plant.view') && permissions.includes('user.view') && (
              <section id="plant-master" aria-label="Central Admin Plant Master" style={{marginTop:18,padding:14,border:'1px solid var(--tm-border)',borderRadius:12}}>
                <div style={{display:'flex',alignItems:'center',gap:10}}>
                  <TrackIcon name="plants" size={24} />
                  <div>
                    <h2 style={{margin:0,fontSize:19}}>Plant Master</h2>
                    <p style={{fontSize:12,color:'var(--tm-muted)',margin:'4px 0 0'}}>A joined directory of first-party plant, owner and staff records. Google-listed places are separate.</p>
                  </div>
                </div>
                <button type="button" disabled={masterLoading} onClick={()=>void loadPlantMaster()} style={{...buttonStyle,marginTop:12}}>
                  {showPlantMaster?'Refresh registered plants':'Open registered plants'}
                </button>
                {showPlantMaster && <>
                  <form onSubmit={event=>{event.preventDefault();void loadPlantMaster(0);}} style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,170px),1fr))',gap:9,marginTop:12}}>
                    <label style={{fontSize:12}}>Name, code or Place ID
                      <input aria-label="Plant Master search" maxLength={100} value={masterSearch} onChange={e=>setMasterSearch(e.target.value)} style={inputStyle} />
                    </label>
                    <label style={{fontSize:12}}>City
                      <input maxLength={100} value={masterCity} onChange={e=>setMasterCity(e.target.value)} style={inputStyle}/>
                    </label>
                    <label style={{fontSize:12}}>State
                      <input maxLength={100} value={masterState} onChange={e=>setMasterState(e.target.value)} style={inputStyle}/>
                    </label>
                    <label style={{fontSize:12}}>Registration status
                      <select value={masterStatus} onChange={e=>setMasterStatus(e.target.value)} style={inputStyle}>
                        <option value="all">All registered</option><option value="approved">Onboarding approved</option>
                        <option value="unverified">Awaiting onboarding approval</option><option value="inactive">Inactive</option>
                      </select>
                    </label>
                    <button type="submit" style={{...buttonStyle,alignSelf:'end',marginTop:0}} disabled={masterLoading}>Search plants</button>
                  </form>
                  {masterLoading && <p role="status">Loading Plant Master…</p>}
                  {masterError && <div role="alert" style={{marginTop:12}}>{masterError}
                    <button type="button" onClick={()=>void loadPlantMaster(masterOffset)}>Retry Plant Master</button></div>}
                  {!masterLoading&&!masterError&&<>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>{masterTotal} matching registered plants · Showing {masterItems.length} on this page</p>
                    <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,235px),1fr))',gap:9}}>
                      {masterItems.map(item=><article key={item.id} style={{border:'1px solid var(--tm-border)',background:'var(--tm-raised)',borderRadius:9,padding:12}}>
                        <strong>{item.name}</strong>
                        <p style={{fontSize:12,color:'var(--tm-muted)',margin:'6px 0'}}>{item.code} · {item.city}, {item.state}</p>
                        <p style={{fontSize:12,margin:'6px 0'}}>{item.onboarding_approved?'Onboarding approved':item.active?'Approval not confirmed':'Inactive'} · {item.staff_count} active staff</p>
                        <p style={{fontSize:12,color:'var(--tm-muted)',margin:'6px 0'}}>Owner: {item.owner_name} · {item.owner_email||'No email'}</p>
                        <button type="button" onClick={()=>void openPlantMaster(item.id)} style={{...buttonStyle,marginTop:6}}>Open plant record</button>
                      </article>)}
                    </div>
                    {!masterItems.length&&<p>No matching registered plants. Google Places search below is separate.</p>}
                    <div style={{display:'flex',gap:8,alignItems:'center',marginTop:10}}>
                      <button type="button" disabled={masterOffset===0||masterLoading} onClick={()=>void loadPlantMaster(Math.max(0,masterOffset-20))}>Previous</button>
                      <button type="button" disabled={masterOffset+20>=masterTotal||masterLoading} onClick={()=>void loadPlantMaster(masterOffset+20)}>Next</button>
                    </div>
                  </>}
                  {masterDetailError&&<p role="alert">{masterDetailError}</p>}
                  {masterDetail&&<section aria-label="Selected plant details" style={{border:'1px solid var(--tm-control-outline)',background:'var(--tm-raised)',borderRadius:10,padding:14,marginTop:14}}>
                    <h3 style={{margin:'0 0 6px',fontSize:17}}>{masterDetail.plant.name} · Plant record</h3>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>{masterDetail.plant.address}, {masterDetail.plant.city}, {masterDetail.plant.state} {masterDetail.plant.pincode||''}</p>
                    <p style={{fontSize:13}}><strong>Owner:</strong> {masterDetail.plant.owner_name} · {masterDetail.plant.owner_email||'No email'}</p>
                    <p style={{fontSize:12}}><strong>Status:</strong> {masterDetail.plant.onboarding_approved?'Onboarding approved':'Onboarding approval not confirmed'} · {masterDetail.plant.active?'Active':'Inactive'}</p>

                    <div style={{marginTop:14,padding:12,border:'1px solid var(--tm-border)',borderRadius:10,background:'var(--tm-canvas)'}}>
                      <h4 style={{margin:'0 0 5px'}}>Verification & order intake</h4>
                      <p style={{fontSize:12,color:'var(--tm-muted)',margin:'0 0 8px'}}>
                        Separate onboarding, document publication, TMRMC Verified review, and direct-order authorization.
                      </p>
                      <button type="button" disabled={govBusy}
                        onClick={()=>void openPlantGovernance(masterDetail.plant.id)}
                        style={{...buttonStyle,width:'auto',marginTop:3}}>
                        Review plant governance
                      </button>
                      {govError&&<p role="alert">{govError}</p>}
                      {governance?.plant_id===masterDetail.plant.id && <div style={{display:'grid',gap:10,marginTop:12}}>
                        <p style={{margin:0,fontSize:13}}>
                          <strong>TMRMC Verified:</strong> {governance.trust_current?'Verified (currently valid)':'Not verified or expired'}
                          {' · '}<strong>Direct-order policy:</strong> {governance.intake_mode}
                        </p>
                        <label style={{fontSize:12}}>Incoming order mode
                          <select value={govMode} onChange={e=>setGovMode(e.target.value)} style={inputStyle} disabled={govBusy}>
                            <option value="DIRECT">DIRECT — normal verified-plant order flow</option>
                            <option value="ADMIN_REVIEW">ADMIN_REVIEW — send order requests to Central Admin</option>
                            <option value="RFQ_ONLY">RFQ_ONLY — quotations only</option>
                            <option value="DISABLED">DISABLED — no direct orders</option>
                          </select>
                        </label>
                        <label style={{fontSize:12}}>TMRMC Verified decision
                          <select value={govTrust} onChange={e=>setGovTrust(e.target.value)} style={inputStyle} disabled={govBusy}>
                            <option value="VERIFIED">Approve reviewed plant documents</option>
                            <option value="REVOKED">Revoke / do not verify</option>
                          </select>
                        </label>
                        {govTrust==='VERIFIED' && <label style={{fontSize:12}}>Verification valid until
                          <input type="date" value={govExpiry} onChange={e=>setGovExpiry(e.target.value)} style={inputStyle} disabled={govBusy}/>
                        </label>}
                        <p style={{fontSize:12,color:'var(--tm-muted)',margin:0}}>
                          Verification requires approved onboarding, published identification and current published licence evidence.
                          It does not automatically approve orders, subscription charges, staff access or marketing.
                        </p>
                        <label style={{fontSize:12}}>Required audit reason
                          <input value={govReason} minLength={10} maxLength={500} onChange={e=>setGovReason(e.target.value)}
                            style={inputStyle} disabled={govBusy} placeholder="Explain the decision and evidence"/>
                        </label>
                        <label style={{fontSize:12}}>Plant governance authenticator code
                          <input type="password" inputMode="numeric" pattern="[0-9]{6}" maxLength={6}
                            value={govCode} onChange={e=>setGovCode(e.target.value)} style={inputStyle} disabled={govBusy}/>
                        </label>
                        <div style={{display:'flex',flexWrap:'wrap',gap:8}}>
                          <button type="button" disabled={govBusy||!permissions.includes('order.view')}
                            onClick={()=>void savePlantGovernance('intake')} style={{...buttonStyle,width:'auto',marginTop:0}}>
                            Save order intake
                          </button>
                          <button type="button" disabled={govBusy}
                            onClick={()=>void savePlantGovernance('trust')} style={{...buttonStyle,width:'auto',marginTop:0,background:'var(--tm-success-action)',color:'var(--tm-on-status-action)'}}>
                            Save TMRMC Verified review
                          </button>
                        </div>
                      </div>}
                    </div>
                    <h4 style={{margin:'15px 0 6px'}}>Staff roles ({masterDetail.staff.length} assigned)</h4>
                    <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,180px),1fr))',gap:8}}>
                      {masterDetail.staff.map(staff=><div key={staff.user_id} style={{border:'1px solid var(--tm-border)',padding:9,borderRadius:8}}>
                        <strong style={{fontSize:13}}>{staff.role.replace(/_/g,' ')}</strong>
                        <p style={{fontSize:12,margin:'5px 0'}}>{staff.name} · {staff.email||'No work email'}</p>
                        <span style={{fontSize:12,color:'var(--tm-muted)'}}>{staff.employment_status}</span>
                      </div>)}
                    </div>
                    {!masterDetail.staff.length&&<p>No staff assignments yet.</p>}
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>Staff invitations and role-slot replacements remain under existing Plant Owner / authorized Manager workflows. No privileged bypass is introduced here.</p>
                    <button type="button" onClick={()=>setMasterDetail(null)} style={{...buttonStyle,background:'var(--tm-raised)',color:'var(--tm-text)'}}>Close plant record</button>
                  </section>}
                  <section aria-label="Google Places discovery" style={{borderTop:'1px solid var(--tm-border)',marginTop:18,paddingTop:14}}>
                    <h3 style={{fontSize:16,margin:'0 0 4px'}}>Discover Google-listed RMC plants</h3>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>Read-only live search. A Google listing is not verified ownership, onboarding, or an eligible recipient for marketing.</p>
                    <form onSubmit={searchGooglePlaces} style={{display:'flex',gap:8,flexWrap:'wrap',alignItems:'end'}}>
                      <label style={{flex:'1 1 230px',fontSize:12}}>Plant or area
                        <input value={placesQuery} maxLength={120} onChange={e=>setPlacesQuery(e.target.value)} style={inputStyle} placeholder="Ready mix concrete plant in Panvel"/>
                      </label>
                      <button type="submit" disabled={placesLoading} style={{...buttonStyle,width:'auto',marginTop:0}}>Search Google Places</button>
                    </form>
                    {placesLoading&&<p role="status">Searching Google Places…</p>}
                    {placesError&&<p role="alert">{placesError}</p>}
                    <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,210px),1fr))',gap:8,marginTop:10}}>
                      {googlePlaces.map(item=><article key={item.place_id} style={{border:'1px solid var(--tm-border)',borderRadius:8,padding:10}}>
                        <strong style={{fontSize:13}}>{item.name}</strong>
                        <p style={{fontSize:12,color:'var(--tm-muted)'}}>{item.address}</p>
                        <p style={{fontSize:11}}>Google-listed · Not TMRMC verified</p>
                        <p style={{fontSize:11,overflowWrap:'anywhere'}}>Place ID: <code>{item.place_id}</code></p>
                        <a target="_blank" rel="noopener noreferrer" style={{fontSize:12,color:'var(--tm-focus)'}}
                          href={'https://www.google.com/maps/search/?api=1&query=RMC%20Plant&query_place_id='+encodeURIComponent(item.place_id)}>View on Google Maps</a>
                      </article>)}
                    </div>
                    <p style={{fontSize:11,color:'var(--tm-muted)'}}>Place data: Google Maps. Results are not added to the database or contact lists.</p>
                  </section>
                </>}
              </section>
            )}


            {user.role === 'central_admin' && adminScreen==='marketing' && permissions.includes('support.manage') && (
              <section id="marketing-center" aria-label="Marketing CRM and broadcast drafts"
                style={{marginTop:18,padding:14,border:'1px solid var(--tm-border)',borderRadius:12}}>
                <div style={{display:'flex',gap:10,alignItems:'center'}}>
                  <TrackIcon name="marketing-crm" size={22} />
                  <div>
                    <h2 style={{margin:0,fontSize:19}}>Marketing & Broadcast Center</h2>
                    <p style={{fontSize:12,color:'var(--tm-muted)',margin:'4px 0 0'}}>
                      Create your own channels first, then upload contacts into the channel you choose.
                      These are internal TrackMyRMC contact channels, not WhatsApp Channels or chat groups.
                    </p>
                  </div>
                </div>
                <button type="button" disabled={marketingBusy} onClick={()=>void loadMarketing()}
                  style={{...buttonStyle,marginTop:12}}>
                  {showMarketing?'Refresh Marketing Center':'Open Marketing CRM'}
                </button>
                {showMarketing&&<>
                  {marketingError&&<p role="alert" style={{color:'var(--tm-error-text)'}}>{marketingError}</p>}
                  {marketingBusy&&<p role="status">Updating marketing workspace…</p>}
                  {marketing&&<>
                    <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,115px),1fr))',gap:8,marginTop:12}}>
                      {([
                        ['Stored contacts',marketing.contacts.all],
                        ['Opted in (recorded)',marketing.contacts.opted_in],
                        ['Consent unverified',marketing.contacts.unverified],
                        ['Opted out',marketing.contacts.opted_out]
                      ] as const).map(([key,value])=><div key={key}
                        style={{border:'1px solid var(--tm-border)',borderRadius:9,padding:10,background:'var(--tm-raised)'}}>
                        <div style={{fontSize:11,color:'var(--tm-muted)'}}>{key}</div>
                        <strong style={{fontSize:20}}>{value}</strong>
                      </div>)}
                    </div>
                    <p style={{fontSize:12,color:'var(--tm-warning-text)',margin:'10px 0'}}>
                      vCard (.vcf) and CSV imports never establish marketing consent. {marketing.send_enabled
                        ? 'Live campaign worker enabled; an operator must separately approve and launch each consent-reviewed campaign.'
                        : 'Live campaign sending disabled by release policy. Approvals can be prepared but launching is blocked.'}
                    </p>

                    <div style={{marginTop:14}}>
                      <MarketingVcfChannel
                        onChannelCreated={(channelId)=>{
                          setMarketingSegment(channelId);
                          void loadMarketing();
                        }}
                      />
                    </div>

                    <section aria-label="Create custom marketing channel"
                      style={{border:'1px solid var(--tm-border)',borderRadius:10,padding:13,marginTop:14,display:'grid',gap:10}}>
                      <h3 style={{margin:0,fontSize:17}}>1. Create Channel</h3>
                      <p style={{margin:0,fontSize:12,color:'var(--tm-muted)'}}>
                        No preset groups. Enter the channel name you want; create as many named channels as required.
                        Each channel supports at most 1,000 unique contacts.
                      </p>
                      <label style={{fontSize:12}}>Channel name
                        <input aria-label="New channel name" value={marketingGroup} maxLength={100}
                          onChange={e=>setMarketingGroup(e.target.value)} style={inputStyle}
                          placeholder="Enter your preferred channel name"/>
                      </label>
                      <label style={{fontSize:12}}>Audit reason for this change
                        <input aria-label="Marketing audit reason" value={marketingReason} maxLength={500}
                          onChange={e=>setMarketingReason(e.target.value)} style={inputStyle}
                          placeholder="Reason for creating or updating your channel"/>
                      </label>
                      <label style={{fontSize:12}}>Marketing CRM authenticator code
                        <input aria-label="Marketing CRM authenticator code" type="password"
                          inputMode="numeric" maxLength={6} pattern="[0-9]{6}"
                          value={marketingCode} onChange={e=>setMarketingCode(e.target.value)} style={inputStyle}/>
                      </label>
                      <button type="button" disabled={marketingBusy||marketingGroup.trim().length<3}
                        onClick={()=>void saveMarketing('segment')} style={{...buttonStyle,marginTop:0}}>
                        Create Channel
                      </button>
                    </section>

                    <section aria-label="Your marketing channels" style={{marginTop:16}}>
                      <h3 style={{fontSize:17,margin:'0 0 8px'}}>Your Channels</h3>
                      <p style={{fontSize:12,color:'var(--tm-muted)',margin:'0 0 10px'}}>
                        To add contacts to a channel created earlier, select that channel below.
                        No channel is selected automatically.
                      </p>
                      {!marketing.segments.length&&<p>No channels created yet. Start with Create Channel above.</p>}
                      <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,200px),1fr))',gap:9}}>
                        {marketing.segments.map(channel=><article key={channel.id}
                          style={{padding:12,borderRadius:9,border:'1px solid '+(marketingSegment===channel.id?'var(--tm-orange-action)':'var(--tm-border)'),
                            background:marketingSegment===channel.id?'var(--tm-selected-surface)':'var(--tm-raised)'}}>
                          <strong style={{fontSize:14}}>{channel.name}</strong>
                          <p style={{fontSize:12,color:'var(--tm-muted)',margin:'6px 0'}}>
                            {channel.members} / 1,000 contacts
                          </p>
                          <button type="button" disabled={marketingBusy} aria-label={'Open channel '+channel.name}
                            onClick={()=>{setMarketingSegment(channel.id);setMarketingCsv([]);setMarketingError('');}}
                            style={{...buttonStyle,marginTop:4,padding:'9px 12px'}}>
                            {marketingSegment===channel.id?'Channel selected':'Open Channel'}
                          </button>
                        </article>)}
                      </div>
                    </section>

                    {marketingSegment&&marketing.segments.some(channel=>channel.id===marketingSegment)&&
                      <section aria-label="Selected channel contact import"
                        style={{borderTop:'1px solid var(--tm-border)',marginTop:16,paddingTop:14,display:'grid',gap:10}}>
                        <h3 style={{fontSize:17,margin:0}}>
                          2. Upload Contact File — {marketing.segments.find(channel=>channel.id===marketingSegment)?.name}
                        </h3>
                        <p style={{fontSize:12,color:'var(--tm-muted)',margin:0}}>
                          Upload a phone/Google Contacts vCard (<code>.vcf</code>) or CSV (<code>phone,name</code>) file
                          into this channel. Maximum 1,000 unique contacts per channel; repeated numbers are deduplicated automatically.
                        </p>
                        <label style={{fontSize:12}}>Choose contact file (.vcf or .csv)
                          <input aria-label="Channel contact file" type="file" accept=".vcf,.vcard,text/vcard,text/x-vcard,.csv,text/csv" style={inputStyle}
                            disabled={marketingBusy}
                            onChange={e=>{
                              const selected=e.currentTarget.files?.[0];
                              e.currentTarget.value='';
                              void parseMarketingCsv(selected);
                            }}/>
                        </label>
                        <p style={{fontSize:12,color:'var(--tm-muted)',margin:0}}>
                          {marketingCsv.length} validated contact rows ready to import into this channel.
                          Uploads do not change marketing opt-in status.
                        </p>
                        <button type="button" disabled={marketingBusy||marketingCsv.length===0}
                          onClick={()=>void saveMarketing('contacts')}
                          style={{...buttonStyle,marginTop:0}}>
                          Import Contact File into Channel
                        </button>
                        <h3 style={{fontSize:17,margin:'12px 0 0'}}>3. Prepare Campaign Draft (optional)</h3>
                        <label style={{fontSize:12}}>Draft campaign title
                          <input value={marketingCampaign} maxLength={120}
                            onChange={e=>setMarketingCampaign(e.target.value)}
                            style={inputStyle} placeholder="Enter campaign title"/>
                        </label>
                        <label style={{fontSize:12}}>Proposed WhatsApp template identifier
                          <input value={marketingTemplate} maxLength={120}
                            onChange={e=>setMarketingTemplate(e.target.value)}
                            style={inputStyle} placeholder="example_update"/>
                        </label>
                        <button type="button" disabled={marketingBusy||!marketingCampaign.trim()||!marketingTemplate.trim()}
                          onClick={()=>void saveMarketing('draft')} style={{...buttonStyle,marginTop:0}}>
                          Save Campaign Draft — Do Not Send
                        </button>
                      </section>
                    }

                    {marketingSegment&&<section aria-label="Selected channel marketing consent" style={{marginTop:16,padding:12,border:'1px solid var(--tm-border)',borderRadius:10}}>
                      <h3 style={{fontSize:16,margin:'0 0 8px'}}>4. Record independently verified marketing consent</h3>
                      <p style={{fontSize:12,color:'var(--tm-muted)'}}>Imported phone numbers have no permission to receive promotions. Record an actual customer request or opt-out; never infer consent from an import.</p>
                      {marketingContactsLoading&&<p role="status">Loading channel contacts…</p>}
                      <label style={{fontSize:12}}>Contact
                        <select aria-label="Marketing consent contact" value={marketingConsentPhone} onChange={e=>setMarketingConsentPhone(e.target.value)} style={inputStyle}>
                          <option value="">Select a channel contact</option>
                          {marketingContacts.map(contact=><option key={contact.id} value={contact.phone}>
                            {contact.name||contact.phone} · {contact.phone} · {contact.consent_status}
                          </option>)}
                        </select>
                      </label>
                      <label style={{fontSize:12}}>Customer decision
                        <select aria-label="Marketing consent decision" value={marketingConsentStatus}
                          onChange={e=>{const status=e.target.value as 'OPTED_IN'|'OPTED_OUT';setMarketingConsentStatus(status);setMarketingConsentSource(status==='OPTED_IN'?'signed_form':'customer_opt_out');}}
                          style={inputStyle}>
                          <option value="OPTED_OUT">Opted out / revoke</option>
                          <option value="OPTED_IN">Explicitly opted in</option>
                        </select>
                      </label>
                      <label style={{fontSize:12}}>Evidence source
                        <select aria-label="Marketing consent source" value={marketingConsentSource} onChange={e=>setMarketingConsentSource(e.target.value)} style={inputStyle}>
                          <option value="customer_checkbox">Customer checkbox</option>
                          <option value="signed_form">Signed form</option>
                          <option value="recorded_customer_request">Recorded customer request</option>
                          <option value="whatsapp_explicit_opt_in">Explicit WhatsApp opt-in</option>
                          {marketingConsentStatus==='OPTED_OUT'&&<option value="customer_opt_out">Customer opt-out</option>}
                        </select>
                      </label>
                      <label style={{fontSize:12}}>Private consent / opt-out evidence (12–500 characters)
                        <textarea aria-label="Marketing consent evidence" value={marketingConsentEvidence}
                          maxLength={500} onChange={e=>setMarketingConsentEvidence(e.target.value)}
                          style={inputStyle} rows={2} placeholder="Reference to the customer's recorded preference (no OTP, document contents or credentials)"/>
                      </label>
                      <p style={{fontSize:12,color:'var(--tm-muted)'}}>Use the authenticator code and audit reason in Create Channel above to record this decision.</p>
                      <button type="button" disabled={marketingBusy||marketingContactsLoading||!marketingConsentPhone}
                        onClick={()=>void recordMarketingConsent()} style={{...buttonStyle,marginTop:6}}>
                        Save Audited Consent Decision — No Send
                      </button>
                    </section>}
                    <h3 style={{fontSize:16,marginBottom:6}}>5. Campaign approval and launch</h3>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>Template approval checks Meta live status; campaign launch requires a separate operator confirmation, fresh MFA, consent records and a production release switch.</p>
                    {marketing.campaigns.map(draft=><article key={draft.id}
                      style={{borderTop:'1px solid var(--tm-border)',padding:'9px 0',fontSize:13}}>
                      <strong>{draft.name}</strong> · {draft.segment}
                      <div style={{color:'var(--tm-muted)',fontSize:12}}>Template {draft.template} · {draft.status}</div>
                      <div style={{display:'flex',flexWrap:'wrap',gap:8}}>
                        {draft.status==='DRAFT'&&<button type="button" disabled={marketingBusy}
                          onClick={()=>void decideMarketingCampaign(draft.id,'approve')}
                          style={{...buttonStyle,width:'auto',marginTop:6}}>Approve Verified Meta Template</button>}
                        {draft.status==='APPROVED'&&marketing.send_enabled&&<button type="button" disabled={marketingBusy}
                          onClick={()=>void decideMarketingCampaign(draft.id,'launch')}
                          style={{...buttonStyle,width:'auto',marginTop:6}}>Launch Campaign</button>}
                        {draft.status==='APPROVED'&&!marketing.send_enabled&&<span style={{color:'var(--tm-warning-text)',fontSize:12}}>
                          Launch blocked — release gate disabled
                        </span>}
                        {['DRAFT','APPROVED','SENDING'].includes(draft.status)&&<button type="button" disabled={marketingBusy}
                          onClick={()=>void decideMarketingCampaign(draft.id,'cancel')}
                          style={{...buttonStyle,width:'auto',marginTop:6}}>Cancel Campaign</button>}
                      </div>
                    </article>)}
                    {!marketing.campaigns.length&&<p>No campaigns drafted.</p>}
                  </>}
                </>}
              </section>
            )}

            {user.role === 'central_admin' && adminScreen==='automation' && permissions.includes('system.view') && (
              <section id="automation-governance" aria-label="Native automation governance" style={{marginTop:18,padding:14,border:'1px solid var(--tm-border)',borderRadius:10}}>
                <h2 style={{marginTop:0,fontSize:19}}>Native Automation Center</h2>
                <p style={{fontSize:12,color:'var(--tm-muted)'}}>TrackMyRMC-owned Rust workflows. Central policy is separate from each Plant Owner's activation.</p>
                <button type="button" disabled={busy} onClick={()=>void loadNativeAutomation()} style={buttonStyle}>
                  {showNativeAutomation ? 'Refresh automation health and templates' : 'Open Automation Center'}
                </button>
                {showNativeAutomation && <>
                  <p><strong>Internal worker:</strong> {automationHealth?.worker_enabled ? 'Configured on this API' : 'Disabled (safe default)'}</p>
                  <p><strong>Heartbeat:</strong> {automationHealth?.heartbeat?.recent ? 'Recent worker heartbeat' : 'No recent verified worker heartbeat'}</p>
                  <p style={{fontSize:12,color:'var(--tm-muted)'}}>Queue status: {(automationHealth?.job_counts||[]).map(item=>`${item.status}: ${item.count}`).join(' · ') || 'No jobs recorded'}</p>
                  {!permissions.includes('automation.manage') && <p style={{color:'var(--tm-warning-text)',fontSize:12}}>
                    Read-only access. Automation policy changes require separately approved automation.manage access.
                  </p>}
                  {permissions.includes('automation.manage') && <>
                    <label htmlFor="automation-mfa">Fresh authenticator code (required before each change)</label>
                    <input id="automation-mfa" autoComplete="off" type="password" value={automationCode}
                      onChange={e=>setAutomationCode(e.target.value)} style={inputStyle}/>
                  </>}
                  <div style={{display:'grid',gap:10,marginTop:14}}>
                    {automationTemplates.map(template=><div key={template.key} style={{border:'1px solid var(--tm-border)',borderRadius:9,padding:12}}>
                      <strong>{template.label}</strong>
                      <p style={{color:'var(--tm-muted)',fontSize:12,margin:'7px 0'}}>
                        {template.event_type} · Version {template.version} · {template.enabled_plants} plant opt-ins
                      </p>
                      <p style={{fontSize:12,margin:'6px 0'}}>Policy: {!template.published ? 'Unpublished' : template.globally_paused ? 'Paused' : 'Published and active'}</p>
                      {permissions.includes('automation.manage') && <div style={{display:'flex',flexWrap:'wrap',gap:8}}>
                        <button type="button" disabled={busy || template.globally_paused}
                          onClick={()=>void updateAutomationPolicy(template,template.published,true)}
                          style={{...buttonStyle,width:'auto',marginTop:4,background:'var(--tm-warning-action)',color:'var(--tm-on-status-action)'}}>Emergency pause</button>
                        <button type="button" disabled={busy || (template.published && !template.globally_paused)}
                          onClick={()=>void updateAutomationPolicy(template,true,false)}
                          style={{...buttonStyle,width:'auto',marginTop:4,background:'var(--tm-success-action)',color:'var(--tm-on-status-action)'}}>Publish and resume</button>
                        <button type="button" disabled={busy || (!template.published && template.globally_paused)}
                          onClick={()=>void updateAutomationPolicy(template,false,true)}
                          style={{...buttonStyle,width:'auto',marginTop:4,background:'var(--tm-raised)',color:'var(--tm-text)'}}>Unpublish</button>
                      </div>}
                    </div>)}
                  </div>
                  {permissions.includes('automation.manage') && automationTemplates.length>0 && <div style={{border:'1px solid var(--tm-border)',padding:12,borderRadius:9,marginTop:12}}>
                    <h3 style={{marginTop:0}}>Edit bounded order conditions</h3>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>Only paused templates can be changed. Unknown fields, scripts and URLs are not supported.</p>
                    <label htmlFor="automation-key">Rule</label>
                    <select id="automation-key" style={inputStyle} value={automationKey} onChange={e=>setAutomationKey(e.target.value)}>
                      {automationTemplates.map(template=><option value={template.key} key={template.key}>{template.label}</option>)}
                    </select>
                    <label htmlFor="automation-min">Minimum quantity (m³, optional)</label>
                    <input id="automation-min" type="number" min={0} max={100000} step="any" style={inputStyle}
                      value={automationMin} onChange={e=>setAutomationMin(e.target.value)} />
                    <label htmlFor="automation-max">Maximum quantity (m³, optional)</label>
                    <input id="automation-max" type="number" min={0} max={100000} step="any" style={inputStyle}
                      value={automationMax} onChange={e=>setAutomationMax(e.target.value)}/>
                    <label htmlFor="automation-grades">Allowed concrete grades (comma-separated, empty = all)</label>
                    <input id="automation-grades" style={inputStyle} value={automationGrades} onChange={e=>setAutomationGrades(e.target.value)}/>
                    <button type="button" disabled={busy || !automationTemplates.find(item=>item.key===automationKey)?.globally_paused}
                      style={buttonStyle} onClick={()=>void updateAutomationConditions()}>Save and version rule</button>
                  </div>}
                  {permissions.includes('audit.view') && <div style={{marginTop:14}}>
                    <h3>Recent execution history</h3>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>Global governance shows status only, without private plant or order details.</p>
                    {automationJobs.slice(0,12).map(job=><div key={job.id} style={{borderTop:'1px solid var(--tm-border)',padding:'8px 0'}}>
                      <div style={{fontSize:12}}>{job.template_key} · {job.status} · {job.attempts} attempts</div>
                      {job.status==='DEAD_LETTER' && permissions.includes('automation.manage') &&
                        <button type="button" disabled={busy} onClick={()=>void retryNativeAutomationJob(job.id)}
                          style={{...buttonStyle,width:'auto',marginTop:5}}>MFA retry dead letter</button>}
                    </div>)}
                    {!automationJobs.length && <p style={{fontSize:12,color:'var(--tm-muted)'}}>No executions recorded.</p>}
                  </div>}
                </>}
              </section>
            )}

            {user.role === 'central_admin' && adminScreen==='governance' && permissions.includes('admin_access.manage') && (
              <section id="authority-governance" aria-label="Authority governance" style={{marginTop:18,padding:16,border:'1px solid var(--tm-border)',borderRadius:12}}>
                <h2 style={{margin:'0 0 6px',fontSize:19}}>Authority Access Governance</h2>
                <p style={{fontSize:13,color:'var(--tm-muted)',lineHeight:1.5}}>
                  Issue or revoke separate web-only Authority identities. Delegation never grants Central Admin,
                  payments, reviewer settings, platform automation policy or session administration.
                </p>
                <button type="button" disabled={busy} onClick={()=>void loadAuthorityAccounts()} style={buttonStyle}>
                  {showAuthorityAccounts?'Refresh Authority accounts':'Manage Authority accounts'}
                </button>
                {showAuthorityAccounts && <>
                  <div style={{display:'grid',gap:9,margin:'12px 0'}}>
                    {authorityAccounts.map(account=><article key={account.id} style={{border:'1px solid var(--tm-border)',borderRadius:10,padding:12,background:'var(--tm-raised)'}}>
                      <strong>{account.full_name}</strong><div style={{fontSize:13,color:'var(--tm-muted)'}}>{account.email}</div>
                      <div style={{fontSize:12,marginTop:5}}>{account.enabled?'Approved':'Disabled'} · MFA {account.mfa_enrolled?'enrolled':'not enrolled'} · {account.permissions.join(', ')||'No grants'}</div>
                      <button type="button" disabled={busy} onClick={()=>{
                        setAuthorityEmail(account.email||'');setAuthorityName(account.full_name||'');
                        setAuthorityEnabled(account.enabled);setAuthorityGrants(account.permissions);
                        setAuthorityReason('');setAuthorityAdminCode('');
                      }} style={{...buttonStyle,width:'auto',background:'var(--tm-raised)',color:'var(--tm-text)'}}>Edit delegation</button>
                    </article>)}
                    {!authorityAccounts.length && <p>No Authority accounts provisioned. Create an approved identity below.</p>}
                  </div>
                  <form onSubmit={saveAuthorityAccount} style={{display:'grid',gap:10}}>
                    <h3 style={{fontSize:16,margin:'6px 0'}}>Issue / update Authority access</h3>
                    <label>Work email<input required type="email" autoComplete="off" value={authorityEmail}
                      onChange={e=>setAuthorityEmail(e.target.value)} style={inputStyle} disabled={busy}/></label>
                    <label>Full name<input required minLength={2} maxLength={100} value={authorityName}
                      onChange={e=>setAuthorityName(e.target.value)} style={inputStyle} disabled={busy}/></label>
                    <label style={{display:'flex',gap:9,alignItems:'center'}}>
                      <input type="checkbox" checked={authorityEnabled} onChange={e=>setAuthorityEnabled(e.target.checked)} disabled={busy}/>
                      Approved / active
                    </label>
                    <fieldset style={{border:'1px solid var(--tm-border)',borderRadius:8,display:'grid',gap:7}}>
                      <legend>Explicit delegation</legend>
                      {AUTHORITY_GRANTS.map(grant=><label key={grant.key} style={{display:'flex',gap:9,alignItems:'center',fontSize:13}}>
                        <input type="checkbox" checked={authorityGrants.includes(grant.key)} disabled={busy}
                          onChange={e=>setAuthorityGrants(old=>e.target.checked?[...old,grant.key]:old.filter(p=>p!==grant.key))}/>
                        {grant.label}
                      </label>)}
                    </fieldset>
                    <label>Reason for access change<input required minLength={10} maxLength={500} value={authorityReason}
                      onChange={e=>setAuthorityReason(e.target.value)} style={inputStyle} disabled={busy}/></label>
                    <label>Fresh Central Admin authenticator code<input required inputMode="numeric" pattern="[0-9]{6}"
                      maxLength={6} type="password" value={authorityAdminCode} onChange={e=>setAuthorityAdminCode(e.target.value)}
                      style={inputStyle} autoComplete="off" disabled={busy}/></label>
                    <button type="submit" disabled={busy} style={buttonStyle}>Save grants and revoke previous sessions</button>
                  </form>
                  <p style={{fontSize:12,color:'var(--tm-muted)'}}>
                    First-time Authority login: use the approved email to enroll an authenticator on this web portal,
                    then sign in via Delegated Authority. Never share authenticator recovery codes.
                  </p>
                </>}
              </section>
            )}

            {user.role === 'central_admin' && adminScreen==='approvals' && <section id="operations-workspaces" aria-label="Authorized workspaces" style={{marginTop:18}}>

              {permissions.includes('plant_owners.manage') && permissions.includes('plant.view') && <>
                <button onClick={()=>void loadPlantProfileQueue()} disabled={busy} style={buttonStyle}>Plant Profile · Verification Queue</button>
                {showPlantProfiles && <section aria-label="Plant profile verification" style={{display:'grid',gap:12,marginTop:12,marginBottom:18}}>
                  <p style={{color:'var(--tm-muted)'}}>Review owner-submitted data and uploaded certificates before publishing. Unapproved information is never exposed to customers.</p>
                  <label>Fresh authenticator code<input type="password" autoComplete="off" value={plantProfileCode}
                    onChange={e=>setPlantProfileCode(e.target.value)} style={inputStyle}/></label>
                  <label>Review note / rejection reason<input maxLength={500} value={plantProfileReason}
                    onChange={e=>setPlantProfileReason(e.target.value)} style={inputStyle}/></label>
                  {plantProfileQueue.map(item=>{
                    const plant=String(item.plant_id);
                    const section=String(item.section);
                    const data=(item.answers||{}) as Record<string,string>;
                    return <article key={plant+':'+section} style={{padding:14,borderRadius:10,border:'1px solid var(--tm-border)'}}>
                      <h3>{String(item.plant_name)} — {section.replace(/_/g,' ')}</h3>
                      <p>Pending submission · Revision {String(item.revision||'—')}</p>
                      <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,180px),1fr))',gap:8}}>
                        {Object.entries(data).filter(([key])=>!key.endsWith('_document')).map(([key,value])=>
                          <div key={key} style={{padding:8,background:'var(--tm-raised)',borderRadius:6}}>
                            <small style={{color:'var(--tm-muted)'}}>{key.replace(/_/g,' ')}</small><div>{String(value)}</div>
                          </div>)}
                      </div>
                      {section==='certifications' && <div style={{display:'flex',gap:7,flexWrap:'wrap',marginTop:10}}>
                        {['cte','cto','qci','bis','license'].filter(cert=>data[cert]==='yes'&&data[cert+'_document'])
                          .map(cert=><button key={cert} type="button" style={{...buttonStyle,width:'auto'}}
                            onClick={()=>void reviewPlantCertificate(plant,cert)}>Review {cert.toUpperCase()} evidence</button>)}
                      </div>}
                      <div style={{display:'flex',gap:8,flexWrap:'wrap',marginTop:12}}>
                        <button disabled={busy} style={{...buttonStyle,width:'auto',background:'var(--tm-success-action)',color:'var(--tm-on-status-action)'}}
                          onClick={()=>void decidePlantProfile(plant,section,true)}>Approve & Publish</button>
                        <button disabled={busy} style={{...buttonStyle,width:'auto',background:'var(--tm-danger-action)',color:'var(--tm-on-status-action)'}}
                          onClick={()=>void decidePlantProfile(plant,section,false)}>Reject / Request Changes</button>
                      </div>
                    </article>;
                  })}
                  {!plantProfileQueue.length && <p>No pending Plant Profile submissions.</p>}
                </section>}
              </>}
              {permissions.includes('plant_owners.manage') && <>
                <button onClick={()=>void loadOwnerRequests()} disabled={busy} style={buttonStyle}>Plant Owner approvals and access</button>
                {showOwners && <section aria-label="Plant Owner access controls" style={{display:'grid',gap:12,marginTop:12}}>
                  <label>Fresh authenticator code<input type="password" autoComplete="off" value={ownerCode} onChange={e=>setOwnerCode(e.target.value)} style={inputStyle}/></label>
                  <label>Reason for privileged change<input maxLength={500} value={ownerReason} onChange={e=>setOwnerReason(e.target.value)} style={inputStyle}/></label>
                  {ownerRequests.map(row=>{
                    const id=String(row.id);const fields=ownerFields[id]||{city:String(row.city||''),state:String(row.state||''),pincode:''};
                    return <article key={id} style={{border:'1px solid var(--tm-border)',padding:12}}>
                      <h3>{String(row.name)} · {String(row.request_number)}</h3><p>{String(row.applicant_email)} · {String(row.address)}</p>
                      {(['city','state','pincode'] as const).map(key=><label key={key}>{key}<input value={fields[key]} onChange={e=>setOwnerFields(old=>({...old,[id]:{...fields,[key]:e.target.value}}))} style={inputStyle}/></label>)}
                      <button disabled={busy} onClick={()=>void ownerAction('/api/plant-discovery/requests/'+id+'/approve',fields)} style={buttonStyle}>Approve Plant Owner and plant</button>
                      <button disabled={busy} onClick={()=>void ownerAction('/api/plant-discovery/requests/'+id+'/reject',{})} style={buttonStyle}>Reject request</button>
                    </article>;
                  })}
                  {!ownerRequests.length && <p>No pending full Plant Owner onboarding requests.</p>}
                  <h3 style={{fontSize:16,margin:'12px 0 0'}}>Official email registration requests ({registrationRequests.length})</h3>
                  <p style={{fontSize:12,color:'var(--tm-muted)',margin:0}}>
                    Contact-only leads. Confirm business identity, email ownership and plant location using the separate onboarding workflow before activating any Owner account.
                  </p>
                  {registrationRequests.map(row=>{
                    const id=String(row.id||'');
                    return <article key={id} style={{border:'1px solid var(--tm-border)',padding:12,borderRadius:8}}>
                      <h4 style={{fontSize:14,margin:'0 0 6px'}}>{String(row.business_name)} · {String(row.request_number)}</h4>
                      <p style={{fontSize:12,margin:'4px 0'}}>Plant Owner: {String(row.owner_name)}</p>
                      <p style={{fontSize:12,margin:'4px 0'}}>Registered address: {String(row.business_address)}</p>
                      <p style={{fontSize:12,margin:'4px 0'}}>Official email: {String(row.email)} · WhatsApp: +{String(row.whatsapp_number)}</p>
                      <p style={{fontSize:12,margin:'4px 0'}}>Follow-up: {String(row.status)} · Meta alert: {String(row.alert_status)}</p>
                      {row.status==='PENDING' && <button type="button" disabled={busy}
                        onClick={()=>void ownerAction('/api/control-center/plant-owner-registration/'+encodeURIComponent(id)+'/contacted',{})}
                        style={{...buttonStyle,width:'auto',background:'var(--tm-success-action)',color:'var(--tm-on-status-action)'}}>Mark Contacted (requires MFA and reason)</button>}
                    </article>;
                  })}
                  {!registrationRequests.length && <p>No pending official email registration leads.</p>}
                  <label>Registered Plant Owner account ID<input value={ownerId} onChange={e=>setOwnerId(e.target.value)} style={inputStyle}/></label>
                  <button disabled={busy || !ownerId} onClick={()=>void ownerAction('/api/control-center/owners/'+encodeURIComponent(ownerId)+'/status',{active:false})} style={buttonStyle}>Suspend / revoke Owner access</button>
                  <button disabled={busy || !ownerId} onClick={()=>void ownerAction('/api/control-center/owners/'+encodeURIComponent(ownerId)+'/status',{active:true})} style={buttonStyle}>Reactivate approved Owner</button>
                </section>}
              </>}
              <nav style={{display:'flex',gap:8,flexWrap:'wrap'}}>
                {['users','orders','plant_order_requests','support','service_enquiries','rmc_rfq_leads','kyc','audit','sessions'].filter(kind=>permissions.includes(({users:'user.view',plants:'plant.view',orders:'order.view',plant_order_requests:'order.view',support:'support.view',service_enquiries:'support.view',rmc_rfq_leads:'support.view',kyc:'kyc.view',audit:'audit.view',sessions:'session.view'} as Record<string,string>)[kind])).map(kind=>
                  <button key={kind} disabled={busy} onClick={()=>void loadWorkspace(kind)} style={{...buttonStyle,width:'auto',textTransform:'capitalize'}}>{kind==='plant_order_requests'?'Plant Order Requests':kind}</button>)}
              </nav>
              {workspace && <><h2 style={{textTransform:'capitalize'}}>{workspace==='plant_order_requests'?'Plant Order Requests':workspace}</h2>
                {workspaceFeedback}
                <div style={{overflowX:'auto'}}><table style={{width:'100%',fontSize:13,borderCollapse:'collapse'}}>
                  <thead><tr>{Object.keys(records[0]||{}).map(key=><th key={key} style={{textAlign:'left',padding:8}}>{key.replace(/_/g,' ')}</th>)}</tr></thead>
                  <tbody>{records.map((row,index)=><tr key={String(row.id||index)}>{Object.entries(row).map(([key,value])=><td key={key} style={{padding:8,borderTop:'1px solid var(--tm-border)'}}>
                    {workspace==='plant_order_requests' && key==='google_place_id' && typeof value==='string'
                      ? <a style={{color:'var(--tm-selected-ink)'}} href={'https://www.google.com/maps/search/?api=1&query=RMC%20plant&query_place_id='+encodeURIComponent(value)} target="_blank" rel="noreferrer">View on Google Maps</a>
                      : workspace==='plant_order_requests' && key==='plant_name' && value===null && typeof row.google_place_id==='string'
                        ? <GooglePlantName requestId={String(row.id)} />
                      : workspace === 'orders' && key === 'status' && typeof value === 'string'
                        ? <strong style={{color:orderStatusColor(value, isDark)}}>{value}</strong>
                        : value===null?'—':typeof value==='object'?JSON.stringify(value):String(value)}
                  </td>)}</tr>)}</tbody>
                </table></div>
                {workspace==='plant_order_requests' && permissions.includes('plant_owners.manage') && (
                  <section aria-label="Review plant order request" style={{display:'grid',gap:10,marginTop:14}}>
                    <label>Request to review
                      <select value={orderReviewSelection} disabled={busy} style={inputStyle} onChange={event=>{
                        setOrderReviewSelection(event.target.value);setOrderReviewNote('');setOrderReviewCode('');
                      }}>
                        <option value="">Select a pending request</option>
                        {records.filter(row=>['PENDING_ADMIN_REVIEW','AWAITING_PLANT'].includes(String(row.status))).map(row=>
                          <option key={String(row.id)} value={String(row.id)}>{String(row.plant_name || 'Google-listed plant')} · {String(row.grade)} · {String(row.id)}</option>)}
                      </select>
                    </label>
                    {orderReviewSelection && <>
                      <label>Customer-visible note<input value={orderReviewNote} minLength={10} maxLength={500}
                        disabled={busy} onChange={event=>setOrderReviewNote(event.target.value)} style={inputStyle}/></label>
                      <label>Fresh authenticator code<input value={orderReviewCode} maxLength={6}
                        type="password" autoComplete="off" inputMode="numeric" disabled={busy}
                        onChange={event=>setOrderReviewCode(event.target.value.replace(/[^0-9]/g,''))} style={inputStyle}/></label>
                      <div style={{display:'flex',gap:8,flexWrap:'wrap'}}>
                        {([['await_plant','Await plant onboarding'],['approve_quotation','Allow customer to request quotation'],['decline','Decline request']] as const).map(([outcome,label])=>
                          <button key={outcome} type="button" style={{...buttonStyle,width:'auto'}}
                            disabled={busy||orderReviewNote.trim().length<10||orderReviewCode.length!==6}
                            onClick={()=>void decidePlantOrderRequest(outcome)}>{label}</button>)}
                      </div>
                    </>}
                  </section>
                )}
                {supportWorkspace}
                {workspace === 'service_enquiries' && permissions.includes('support.manage') && (
                  <section aria-label="Service enquiry approvals" style={{border:'1px solid var(--tm-border)',borderRadius:12,padding:14,marginTop:14,display:'grid',gap:10}}>
                    <h3 style={{fontSize:16}}>Service Enquiry Follow-up</h3>
                    <label>Required audit reason<input maxLength={500} minLength={10} value={serviceReason} onChange={e=>setServiceReason(e.target.value)} style={inputStyle} disabled={busy}/></label>
                    <label>Fresh authenticator code<input type="password" maxLength={6} value={serviceStepUp} onChange={e=>setServiceStepUp(e.target.value)} style={inputStyle} disabled={busy}/></label>
                    {records.map(row=><div key={String(row.id)} style={{padding:10,border:'1px solid var(--tm-border)',borderRadius:8}}>
                      <strong>{PLANT_ENQUIRY_LABELS[String(row.service_type)] || String(row.service_type||'Service')} · {String(row.status||'NEW')}</strong>
                      <p>{String(row.contact_name||'Contact')} · {String(row.location||'')} · {String(row.id)}</p>
                      {PLANT_ENQUIRY_LABELS[String(row.service_type)] ? <>
                        <p>{String(row.contact_phone||'')} · Needed by {String(row.required_date||'')}</p>
                        <p style={{overflowWrap:'anywhere'}}>{plantEnquiryDetails(row.details)}</p>
                      </> : null}
                      <label>Assigned to
                        <select style={inputStyle} disabled={busy}
                          value={serviceAssignment[String(row.id)] ?? String(row.assigned_to ?? '')}
                          onChange={event=>setServiceAssignment({...serviceAssignment,[String(row.id)]:event.target.value})}>
                          <option value="">Unassigned</option>
                          {row.assigned_to && !serviceAssignees.some(person=>person.id===row.assigned_to)
                            ? <option value={String(row.assigned_to)} disabled>{String(row.assignee||'Previous assignee')}</option> : null}
                          {serviceAssignees.map(person=><option value={person.id} key={person.id}>{person.name}</option>)}
                        </select>
                      </label>
                      <button type="button" disabled={busy||serviceReason.trim().length<10||serviceStepUp.length!==6
                        || (serviceAssignment[String(row.id)] ?? String(row.assigned_to ?? ''))===String(row.assigned_to ?? '')}
                        onClick={()=>void assignServiceEnquiry(String(row.id),serviceAssignment[String(row.id)] ?? '')}
                        style={{...buttonStyle,width:'auto'}}>Save assignment</button>
                      <div style={{display:'flex',gap:7,flexWrap:'wrap'}}>
                        {['CONTACTED','QUOTED','CLOSED'].filter(x=>x!==row.status).map(status=>
                          <button key={status} type="button" disabled={busy||serviceReason.trim().length<10||serviceStepUp.length!==6}
                            onClick={()=>void updateServiceEnquiry(String(row.id),status)}
                            style={{...buttonStyle,width:'auto',background:'var(--tm-raised)',color:'var(--tm-text)'}}>{status}</button>)}
                      </div>
                    </div>)}
                  </section>
                )}
                {workspace === 'kyc' && permissions.includes('kyc.review') && <div style={{marginTop:18,display:'grid',gap:12,border:'1px solid var(--tm-border)',borderRadius:10,padding:14}}>
                  <h3 style={{fontSize:16,margin:0}}>Customer Identity Review</h3>
                  <p style={{fontSize:12,color:'var(--tm-muted)'}}>Approve only where the backend confirms provider consent and a verified name. Rejection and reset require an audit reason.</p>
                  <label>Reason for review<input required minLength={10} maxLength={500} value={centralKycReason}
                    onChange={e=>setCentralKycReason(e.target.value)} style={inputStyle} disabled={busy}/></label>
                  <label>Fresh Central Admin authenticator code<input type="password" autoComplete="off" inputMode="numeric"
                    pattern="[0-9]{6}" maxLength={6} value={centralKycCode} onChange={e=>setCentralKycCode(e.target.value)}
                    style={inputStyle} disabled={busy}/></label>
                  {records.map(row=><article key={String(row.customer_id)} style={{borderTop:'1px solid var(--tm-border)',padding:12}}>
                    <strong>{String(row.customer||'Customer')}</strong>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>Provider-verified name: {String(row.verified_name||'Not confirmed')} · Consent evidence: {row.evidence_verified?'Recorded':'Missing'}</p>
                    <div style={{display:'flex',flexWrap:'wrap',gap:8}}>
                      <button type="button" disabled={busy||!row.evidence_verified||!row.verified_name||centralKycReason.length<10||centralKycCode.length!==6}
                        onClick={()=>void reviewCentralKyc(String(row.customer_id),'approve')}
                        style={{...buttonStyle,width:'auto',background:'var(--tm-success-action)',color:'var(--tm-on-status-action)'}}>Approve verified identity</button>
                      <button type="button" disabled={busy||centralKycReason.length<10||centralKycCode.length!==6}
                        onClick={()=>void reviewCentralKyc(String(row.customer_id),'reject')}
                        style={{...buttonStyle,width:'auto',background:'var(--tm-danger-action)',color:'var(--tm-on-status-action)'}}>Reject</button>
                    </div>
                  </article>)}
                </div>}
                {workspace === 'rmc_rfq_leads' && permissions.includes('support.manage') && <div style={{marginTop:18,display:'grid',gap:12}}>
                  <p style={{color:'var(--tm-muted)',lineHeight:1.5}}>
                    Unregistered suppliers have not received these enquiries. Use approved, permission-based outreach.
                    Customer details remain private until plant approval and customer reconfirmation.
                  </p>
                  <label htmlFor="rfq-step-up">Fresh authenticator code to record outreach</label>
                  <input id="rfq-step-up" value={rfqOutreachCode} onChange={e=>setRfqOutreachCode(e.target.value)}
                    autoComplete="off" type="password" style={inputStyle} disabled={busy} />
                  <button type="button" disabled={busy} onClick={()=>void shareRmcOnboardingLink()}
                    style={{...buttonStyle,background:'var(--tm-success-action)',color:'var(--tm-on-status-action)'}}>Share or Copy Generic Onboarding Link</button>
                  {records.filter(row=>row.status === 'PENDING_SUPPLIER').map(row=>{
                    const id=String(row.id || '');
                    const place=String(row.google_place_id || '');
                    return <div key={id} style={{border:'1px solid var(--tm-border)',borderRadius:12,padding:14,background:'var(--tm-canvas)',display:'grid',gap:8}}>
                      <strong>{String(row.customer_name || 'Customer')} · {String(row.grade || 'RMC')} · {String(row.quantity_m3 || '')} m³</strong>
                      <span>Current outreach: {String(row.outreach_status || 'NOT_CONTACTED')}</span>
                      {place && <button type="button" disabled={busy}
                        onClick={()=>window.open('https://www.google.com/maps/search/?api=1&query=RMC%20Plant&query_place_id='+encodeURIComponent(place),'_blank','noopener,noreferrer')}
                        style={{...buttonStyle,marginTop:0,background:'var(--tm-raised)',color:'var(--tm-text)'}}>View Selected Supplier on Google Maps</button>}
                      <label>Internal follow-up note
                        <input value={rfqOutreachNotes[id] ?? String(row.outreach_notes || '')}
                          onChange={e=>setRfqOutreachNotes(prev=>({...prev,[id]:e.target.value}))} maxLength={1000}
                          style={inputStyle} disabled={busy} />
                      </label>
                      <div style={{display:'flex',gap:8,flexWrap:'wrap'}}>
                        <button type="button" disabled={busy} onClick={()=>void recordRfqOutreach(id,'INVITATION_SHARED')} style={{...buttonStyle,width:'auto',marginTop:0}}>Record Invite Shared</button>
                        <button type="button" disabled={busy} onClick={()=>void recordRfqOutreach(id,'CONTACTED')} style={{...buttonStyle,width:'auto',marginTop:0,background:'var(--tm-success-action)',color:'var(--tm-on-status-action)'}}>Mark Contacted</button>
                        <button type="button" disabled={busy} onClick={()=>void recordRfqOutreach(id,'DECLINED')} style={{...buttonStyle,width:'auto',marginTop:0,background:'var(--tm-danger-action)',color:'var(--tm-on-status-action)'}}>Mark Declined</button>
                      </div>
                    </div>;
                  })}
                </div>}
                <button disabled={busy||workspaceOffset===0} onClick={()=>void loadWorkspace(workspace,Math.max(0,workspaceOffset-25))}>Previous</button>
                <button disabled={busy||records.length<25} onClick={()=>void loadWorkspace(workspace,workspaceOffset+25)}>Next</button>
              </>}
            </section>}
            {user.role === 'central_admin' && ADMIN_SECURITY_SCREENS.includes(adminScreen) && (
              <AdminSecurity activeSection={adminScreen} permissions={permissions} onRevokeAll={()=>{
                markCentralSignedOut();
                setAccessToken(null);
                window.history.replaceState(null,'',window.location.pathname + window.location.search);
                onSignedOut('All Super Admin sessions revoked. Sign in again.');
              }}/>
            )}
            {user.role === 'central_admin' && adminScreen==='chats' && permissions.includes('support.manage') && (
              <WhatsAppChats onUnreadChange={setChatUnread}/>
            )}
            {isCentral && adminScreen==='account' && (
              <section className="tm-account-panel" aria-label="Account details">
                <div className="tm-account-heading">
                  <span className="tm-module-icon"><TrackIcon name="profile" size={20} /></span>
                  <h3>Identity and session</h3>
                </div>
                <dl className="tm-detail-list">
                  <div><dt>Signed in as</dt><dd>{user.full_name || user.email || 'Central Admin'}</dd></div>
                  <div><dt>Role</dt><dd>Super Admin <code>{user.role}</code></dd></div>
                  <div><dt>Session</dt><dd>One-hour web session with authenticator verification</dd></div>
                </dl>
                <button type="button" className="tm-workspace-button" onClick={()=>navigateAdmin('sessions')}>
                  <TrackIcon name="authority-access" size={17} /> Manage sessions
                </button>
              </section>
            )}
            {user.role==='central_admin'&&adminScreen==='settings'&&<section className="tm-settings-panel" aria-label="Admin portal settings">
              <h3>Appearance</h3>
              <div className="tm-appearance-actions" role="group" aria-label="Appearance preference">
                {(['dark','light','system'] as const).map(mode=><button type="button" key={mode}
                  aria-pressed={appearance===mode} className={appearance===mode?'selected':''}
                  onClick={()=>setAppearance(mode)}>{mode==='dark'?'Dark':mode==='light'?'Light':'System'}</button>)}
              </div>
            </section>}
            {user.role === 'central_admin' && adminScreen==='overview' && permissions.includes('support.manage') && (
              <section aria-label="WhatsApp Chat KPIs" style={{marginTop:15,padding:14,border:'1px solid var(--tm-border)',borderRadius:10}}>
                <h2 style={{fontSize:17,marginTop:0}}>WhatsApp Customer Inbox</h2>
                <div style={{display:'flex',gap:20,flexWrap:'wrap',fontSize:13}}>
                  <span>Conversations: <strong>{chatStats?.conversations??'Unavailable'}</strong></span>
                  <span>Unread: <strong>{chatStats?.unread??'Unavailable'}</strong></span>
                  <span>Incoming (24h): <strong>{chatStats?.incoming_today??'Unavailable'}</strong></span>
                </div>
                <button type="button" style={{...buttonStyle,width:'auto',marginTop:12}} onClick={()=>navigateAdmin('chats')}>
                  Open WhatsApp Chats
                </button>
              </section>
            )}
            {user.role === 'authority' && (
              <section aria-label="Delegated Authority Operations" style={{marginTop:18,padding:16,border:'1px solid var(--tm-border)',borderRadius:12}}>
                <h2 style={{margin:'0 0 8px',fontSize:20}}>Authority Operations</h2>
                <p style={{fontSize:13,color:'var(--tm-muted)',lineHeight:1.55}}>
                  Centrally delegated service operations only. Platform policy, financial mutations,
                  staff role elevation, automation settings and Central Admin access remain restricted.
                </p>
                <h3 style={{fontSize:15}}>Authorized service workspaces</h3>
                <nav aria-label="Authority workspaces" style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,160px),1fr))',gap:8}}>
                  {([
                    ['users','user.view','User Directory'],
                    ['plants','plant.view','Approved Plants'],
                    ['orders','order.view','Order Monitoring'],
                    ['support','support.view','Customer Support'],
                    ['service_enquiries','support.view','Service Enquiries'],
                    ['rmc_rfq_leads','support.view','RFQ / Marketing Leads'],
                    ['kyc','kyc.view','KYC Review Queue'],
                  ] as const).filter(([,permission])=>permissions.includes(permission)).map(([kind,,label])=>
                    <button key={kind} type="button" disabled={busy} onClick={()=>void loadWorkspace(kind)}
                      style={{...buttonStyle,marginTop:0,background:workspace===kind?'var(--tm-selected-surface)':'var(--tm-raised)',color:workspace===kind?'var(--tm-selected-ink)':'var(--tm-text)'}}>{label}</button>)}
                </nav>
                {workspace && <>
                  <h3 style={{margin:'18px 0 6px',fontSize:16,textTransform:'capitalize'}}>{workspace.replace(/_/g,' ')}</h3>
                  <p style={{fontSize:12,color:'var(--tm-muted)'}}>Current permission-scoped records. This view cannot broadcast to customers or suppliers.</p>
                  <div style={{overflowX:'auto',border:'1px solid var(--tm-border)',borderRadius:8}}>
                    <table style={{width:'100%',borderCollapse:'collapse',fontSize:13}}>
                      <thead><tr>{Object.keys(records[0]||{}).map(key=>
                        <th key={key} scope="col" style={{textAlign:'left',padding:9,borderBottom:'1px solid var(--tm-border)'}}>{key.replace(/_/g,' ')}</th>)}</tr></thead>
                      <tbody>{records.map((row,index)=><tr key={String(row.id||row.customer_id||index)}>
                        {Object.entries(row).map(([key,value])=>
                          <td key={key} style={{padding:9,borderTop:'1px solid var(--tm-border)'}}>{value===null?'—':typeof value==='object'?JSON.stringify(value):String(value)}</td>)}
                      </tr>)}</tbody>
                    </table>
                  </div>
                  {workspaceFeedback}
                  {supportWorkspace}
                  {workspace==='kyc' && permissions.includes('kyc.review') && records.length>0 && (
                    <div style={{marginTop:12,padding:12,border:'1px solid var(--tm-border)',borderRadius:10}}>
                      <h3 style={{fontSize:15}}>Customer verification decisions</h3>
                      <p style={{fontSize:12,color:'var(--tm-muted)'}}>Review trusted evidence under the approved KYC process before making a decision. Each change requires recent authenticator verification.</p>
                      <label>Fresh Authority authenticator code<input type="password" autoComplete="off"
                        inputMode="numeric" maxLength={6} pattern="[0-9]{6}" value={authorityReviewCode}
                        onChange={e=>setAuthorityReviewCode(e.target.value)} style={inputStyle} disabled={busy}/></label>
                      <label>Decision reason for the audit log (10-500 characters)
                        <textarea maxLength={500} rows={2} value={authorityReviewReason}
                          onChange={e=>setAuthorityReviewReason(e.target.value)} style={inputStyle} disabled={busy}/>
                      </label>
                      {records.map(row=><div key={String(row.customer_id)} style={{borderTop:'1px solid var(--tm-border)',padding:'10px 0'}}>
                        <strong>{String(row.customer||'Customer')}</strong>
                        <p style={{fontSize:12}}>Verified name: {String(row.verified_name||'Missing')} · Provider evidence: {row.evidence_verified?'Confirmed':'Not confirmed'}</p>
                        <div style={{display:'flex',gap:8,flexWrap:'wrap'}}>
                          <button type="button" disabled={busy||authorityReviewCode.length!==6||authorityReviewReason.trim().length<10||!row.evidence_verified||!row.verified_name}
                            onClick={()=>void reviewAuthorityKyc(String(row.customer_id),true)}
                            style={{...buttonStyle,width:'auto',background:'var(--tm-success-action)',color:'var(--tm-on-status-action)'}}>Approve KYC</button>
                          <button type="button" disabled={busy||authorityReviewCode.length!==6||authorityReviewReason.trim().length<10}
                            onClick={()=>void reviewAuthorityKyc(String(row.customer_id),false)}
                            style={{...buttonStyle,width:'auto',background:'var(--tm-danger-action)',color:'var(--tm-on-status-action)'}}>Reject KYC</button>
                        </div>
                      </div>)}
                    </div>
                  )}
                  <div style={{display:'flex',gap:10}}>
                    <button type="button" disabled={busy||workspaceOffset===0} onClick={()=>void loadWorkspace(workspace,Math.max(0,workspaceOffset-25))}>Previous</button>
                    <button type="button" disabled={busy||records.length<25} onClick={()=>void loadWorkspace(workspace,workspaceOffset+25)}>Next</button>
                  </div>
                </>}
              </section>
            )}
            {user.role!=='central_admin'&&<button type="button" onClick={()=>void logout()} disabled={busy} style={buttonStyle}>{busy ? 'Signing out…' : 'Sign out and revoke session'}</button>}
            </div>
          </div>
        )}


      </section>
    </main>
  );
}

function App() {
  const [sessionKey, setSessionKey] = useState(0);
  const [signOutNotice, setSignOutNotice] = useState('');
  return <CommandCenter key={sessionKey} initialNotice={signOutNotice} onSignedOut={message => {
    setSignOutNotice(message);
    setSessionKey(value => value + 1);
  }} />;
}

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>
);
