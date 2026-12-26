import React, { useEffect, useRef, useState } from 'react';
import ReactDOM from 'react-dom/client';
import './admin-theme.css';
import trackMyRmcMark from './trackmyrmc-mark.svg?no-inline';
import orderStages from '../../frontend/src/domain/order-status-colors.json';
import { LocateFixed, Headset, ChevronDown } from 'lucide-react';
import { AuthenticatorQr } from './AuthenticatorQr';
import { TrackIcon } from './TrackIcon';
import { PlantVisibility } from './PlantVisibility';
import { ManualPlantInvite, PersistentInvitationReport, PlantPaymentsWorkspace, QuickDriverRegistration } from './CleanOnboarding';
import { WhatsAppChats } from './WhatsAppChats';
import { MarketingVcfChannel, MarketingContactConsent } from './MarketingVcfChannel';
import { AdminSecurity } from './AdminSecurity';
import { BulkOnboarding } from './BulkOnboarding';
import { IndustrialIntegrations } from './IndustrialIntegrations';
import { WhatsAppConnect } from './WhatsAppConnect';
import { StaffWorkspaceConfiguration } from './StaffWorkspaceConfiguration';
import { InvestorEvidence } from './InvestorEvidence';
import { CommercialCatalog } from './CommercialCatalog';
import { CommercialRefunds } from './CommercialRefunds';
import apiClient, { markCentralSignedOut, registerStepUpHandler, rememberCentralSession, restoreCentralSession, setAccessToken, type StepUpKind } from './api';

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
  segments:Array<{id:string;name:string;members:number;ready?:number}>;
  contacts:{all:number;opted_in:number;opted_out:number;unverified:number};
  campaigns:Array<{id:string;name:string;segment:string;template:string;status:string;sender_phone_id?:string|null;sender_waba_id?:string|null;sender_locale?:string|null}>;
  send_enabled:boolean;
  sender_phone_id?:string|null;
  sender_role?:'primary'|'secondary';
  sender_locale?:string;
};
type PlantMasterItem = {
  id: string; name: string; code: string; city: string; state: string;
  address: string; owner_name: string | null; owner_email: string | null;
  owner_active: boolean; active: boolean; google_place_id: string | null;
  onboarding_approved: boolean; staff_count: number;
  distance_km?: number|null; grades?: string[];
};
type PlantMasterStaff = {
  user_id: string; name: string; email: string | null; role: string;
  active: boolean; employment_status: string; invitation_expires_at?: string | null;
};
type PlantMasterDetail = { plant: PlantMasterItem & {
  pincode?: string; contact_phone?: string; contact_email?: string;
  capacity_m3_per_hr?: number; owner_verified?: boolean;
}; staff: PlantMasterStaff[]; welcome_deliveries?: Array<{
  channel: 'email' | 'whatsapp'; status: string; attempts: number; failure: string | null; retry_request_id?: string;
}> };
const WELCOME_DELIVERY_STATUS: Record<string, string> = {
  PENDING: 'Queued', SENDING: 'Sending', ACCEPTED: 'Accepted by provider',
  SENT: 'Sent by provider', DELIVERED: 'Delivered', READ: 'Read',
  FAILED: 'Failed', CANCELLED: 'Cancelled', UNCERTAIN: 'Provider outcome unknown',
};
const WELCOME_DELIVERY_FAILURE: Record<string, string> = {
  provider_reported_bounce: 'Recipient mail server bounced the message',
  provider_reported_failure: 'Provider reported delivery failure',
  provider_outcome_unknown: 'Provider outcome could not be confirmed',
  recipient_ineligible: 'Recipient is no longer eligible',
  idempotency_window_expired: 'Safe retry window expired',
  provider_rate_limited: 'Provider rate limited the request',
  provider_retryable: 'Provider returned a temporary error',
  provider_rejected: 'Provider rejected the request',
  provider_unreachable: 'Provider connection failed',
  invalid_receipt: 'Provider response could not be verified',
  delivery_error: 'Delivery error',
};
type AdminNotice = { id: string; event: string; title: string; body: string; read: boolean; created_at: string };
type GooglePlace = { place_id: string; name: string; address: string; lat?:number; lng?:number; distance_km?:number; business_status?: string; city?: string|null; state?: string|null; pincode?: string|null };
const STAFF_INVITE_ROLES = [['dispatcher','Dispatcher'],['supervisor','Supervisor'],['operator','Plant Operator'],['quality_engineer','Quality Engineer'],['accountant','Accountant'],['store_manager','Store Manager'],['fleet_manager','Fleet Manager']] as const;
const emptyOnboard = {owner_name:'',email:'',mobile:'',city:'',state:'',pincode:'',reason:'',welcome_whatsapp:false};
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
  const value = window.location.hash.replace(/^#\/admin\//,'').split('/')[0];
  return value==='assign-owner'?'unowned':SCREENS.find(item=>item===value)||'dashboard';
}
type PlantWorkspace = 'onboarding'|'payments'|'invitation-report';
function currentPlantWorkspace(): PlantWorkspace {
  const part=window.location.hash.replace(/^#\/admin\//,'').split('/')[1];
  return currentScreen()==='plants'&&(part==='payments'||part==='invitation-report')?part:'onboarding';
}
type MainTab='dashboard'|'onboarding'|'payments'|'crm'|'settings';
function mainTab(screen:AdminScreen,plantWorkspace:PlantWorkspace):MainTab {
  if(screen==='plants')return plantWorkspace==='payments'?'payments':plantWorkspace==='invitation-report'?'crm':'onboarding';
  if(screen==='visibility'||screen==='unowned'||screen==='assign-owner')return 'onboarding';
  if(screen==='marketing'||screen==='chats')return 'crm';
  if(screen==='dashboard'||screen==='overview'||screen==='approvals')return 'dashboard';
  return 'settings';
}
const ADMIN_MENU = [
  {page:'dashboard',label:'Dashboard',caption:'Operations overview',icon:'admin-dashboard',permissions:[]},
  {page:'overview',label:'Platform KPIs',caption:'Live metrics and service health',icon:'platform-kpis',permissions:['system.view']},
  {page:'plants',label:'Plant Acquisition & Onboarding',caption:'Find, invite, register and manage plants',icon:'plants',permissions:['plant.view','user.view']},
  {page:'visibility',label:'Plant Visibility',caption:'Hold and restore app discovery',icon:'plant-visibility',permissions:['plant.view','plant_owners.manage','user.view']},
  {page:'approvals',label:'Approval Queue',caption:'Onboarding, plant order requests, KYC and RFQs',icon:'pending-approval',permissions:[]},
  {page:'marketing',label:'Marketing CRM',caption:'Channels, contacts and campaigns',icon:'marketing-crm',permissions:['support.manage']},
  {page:'chats',label:'WhatsApp Chats',caption:'Customer conversations and replies',icon:'whatsapp-chats',permissions:['support.manage']},
  {page:'automation',label:'Automation',caption:'Native workflow and execution health',icon:'automation',permissions:['system.view']},
  {page:'governance',label:'Governance',caption:'Authority, permissions and audit',icon:'governance',permissions:['admin_access.manage']},
  {page:'reviewer',label:'Reviewer Access',caption:'Google Play reviewer test access',icon:'reviewer-access',permissions:['reviewer_access.manage']},
  {page:'admin-access',label:'Admin Access',caption:'Existing Central Admin accounts',icon:'admin-access',permissions:['admin_access.manage']},
  {page:'unowned',label:'Unowned Plants',caption:'Find unowned plants and assign approved owners',icon:'unowned-plants',permissions:['plant.view']},
  {page:'diagnostics',label:'AI Command',caption:'Database connectivity check',icon:'diagnostics',permissions:['ai.diagnose']},
  {page:'capabilities',label:'Capabilities',caption:'Authorized feature permissions',icon:'capabilities',permissions:[]},
  {page:'sessions',label:'Logout All Sessions',caption:'Revoke my Super Admin sessions',icon:'logout-all-sessions',permissions:[]},
  {page:'settings',label:'Settings',caption:'Portal appearance',icon:'settings',permissions:[]},
  {page:'account',label:'Account',caption:'Identity and session',icon:'profile',permissions:[]},
] as const;
const MENU_GROUPS: ReadonlyArray<{label:string;pages:readonly AdminScreen[]}> = [
  {label:'Dashboard',pages:['dashboard']},
  {label:'Plant Management',pages:['plants','visibility','unowned']},
  {label:'Approvals',pages:['approvals']},
  {label:'Marketing CRM',pages:['marketing']},
  {label:'WhatsApp Chats',pages:['chats']},
  {label:'Platform Management',pages:['overview','automation','diagnostics']},
  {label:'Access Management',pages:['governance','admin-access','reviewer','capabilities']},
  {label:'Settings & account',pages:['settings','account','sessions']},
];
const MODULE_KEYWORDS: Partial<Record<AdminScreen,string>> = {
  approvals:'onboarding registration customer identity kyc certificates quotations rfq orders support tickets enquiries',
  plants:'plant master verified plants directory staff owner driver search maps location invite city onboarding acquisition',
  unowned:'assign plant owner ownership unowned',
  visibility:'hide restore discovery',
  chats:'whatsapp messages inbox',
  marketing:'campaign contacts channel vcf bulk marketing',
  governance:'authority permission audit',
  sessions:'revoke security logout',
  diagnostics:'database service health',
};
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
  const [adminScreen,setAdminScreen]=useState<AdminScreen>(currentScreen);
  const [moduleQuery,setModuleQuery]=useState('');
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
    setModuleQuery('');
    setShowAdminNotices(false);
    setFieldLocationOpen(false);
    setPlantWorkspace('onboarding');setPaymentPlantId(null);
    if (window.location.hash === '#/admin/'+page) { setAdminScreen(page); return; }
    // This click already resets the workspace controls. A second hashchange
    // reset can discard search input entered immediately after navigation.
    window.history.pushState(null,'','#/admin/'+page);
    setAdminScreen(page);
  }
  useEffect(()=>{
    const update=()=>{setAdminScreen(currentScreen());setPlantWorkspace(currentPlantWorkspace());setPaymentPlantId(null);setModuleQuery('');setShowAdminNotices(false);setFieldLocationOpen(false);};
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
  const [masterOwner,setMasterOwner]=useState<'all'|'assigned'|'unassigned'>('all');
  const [masterItems,setMasterItems]=useState<PlantMasterItem[]>([]);
  const [masterTotal,setMasterTotal]=useState(0);
  const [masterOffset,setMasterOffset]=useState(0);
  const [masterLoading,setMasterLoading]=useState(false);
  const [masterError,setMasterError]=useState('');
  const [masterDetail,setMasterDetail]=useState<PlantMasterDetail | null>(null);
  const [masterDetailError,setMasterDetailError]=useState('');
  const [plantDetailIntent,setPlantDetailIntent]=useState<'onboard'|'profile'>('onboard');
  const [mapLink,setMapLink]=useState('');
  const [mapFeedback,setMapFeedback]=useState('');
  const [selectedGooglePlant,setSelectedGooglePlant]=useState<GooglePlace|null>(null);
  const [profileGooglePlant,setProfileGooglePlant]=useState<GooglePlace|null>(null);
  const [paymentPlantId,setPaymentPlantId]=useState<string|null>(null);
  const [plantWorkspace,setPlantWorkspace]=useState<PlantWorkspace>(currentPlantWorkspace);
  function openPlantWorkspace(next:PlantWorkspace,plantId:string|null=null){
    if(next==='onboarding'){navigateAdmin('plants');return;}
    setModuleQuery('');setShowAdminNotices(false);setFieldLocationOpen(false);
    const hash='#/admin/plants/'+next;
    if(window.location.hash!==hash)window.history.pushState(null,'',hash);
    setAdminScreen('plants');setPlantWorkspace(next);setPaymentPlantId(plantId);
  }
  const [fieldArea,setFieldArea]=useState('');
  const [fieldLocation,setFieldLocation]=useState<{lat:number;lng:number;label:string}|null>(null);
  const [fieldLocationOpen,setFieldLocationOpen]=useState(false);
  const [fieldLocationBusy,setFieldLocationBusy]=useState(false);
  const [fieldLocationError,setFieldLocationError]=useState('');
  const autoLocationChecked=useRef(false);
  const locationRequest=useRef(0);
  const directoryRequest=useRef(0);
  const placesRequest=useRef(0);
  const locationSelected=useRef(false);
  useEffect(()=>()=>{locationRequest.current++;directoryRequest.current++;placesRequest.current++;},[]);
  const [onboardForm,setOnboardForm]=useState(emptyOnboard);
  const [onboardBusy,setOnboardBusy]=useState(false);
  const [onboardError,setOnboardError]=useState('');
  const [manualLocation,setManualLocation]=useState({name:'',address:'',lat:'',lng:''});
  const [manualConfirmed,setManualConfirmed]=useState(false);
  const [geocodeBusy,setGeocodeBusy]=useState(false);
  const [staffForm,setStaffForm]=useState({full_name:'',email:'',role:'',reason:''});
  const [staffInviteBusy,setStaffInviteBusy]=useState(false);
  const [staffInviteError,setStaffInviteError]=useState('');
  const [plantRecordBusy,setPlantRecordBusy]=useState(false);
  const [ownerEmailForPlant,setOwnerEmailForPlant]=useState('');
  const [ownerAssignmentReason,setOwnerAssignmentReason]=useState('');
  const [ownerAssignmentBusy,setOwnerAssignmentBusy]=useState(false);
  const [ownerAssignmentError,setOwnerAssignmentError]=useState('');
  const [governance,setGovernance]=useState<Governance|null>(null);
  const [govMode,setGovMode]=useState('DIRECT');
  const [govTrust,setGovTrust]=useState('REVOKED');
  const [govExpiry,setGovExpiry]=useState('');
  const [govReason,setGovReason]=useState('');
  const [govError,setGovError]=useState('');
  const [govBusy,setGovBusy]=useState(false);
  const [marketing,setMarketing]=useState<MarketingStats|null>(null);
  const [marketingError,setMarketingError]=useState('');
  const [marketingSegment,setMarketingSegment]=useState('');
  const [marketingTemplate,setMarketingTemplate]=useState('');
  const [marketingImageId,setMarketingImageId]=useState('');
  const [marketingTemplates,setMarketingTemplates]=useState<Array<{name:string;language?:string;category?:string;image_required?:boolean}>>([]);
  const [marketingBusy,setMarketingBusy]=useState(false);
  const marketingLoadVersion=useRef(0);
  const [showMarketing,setShowMarketing]=useState(false);
  const [placesQuery,setPlacesQuery]=useState('');
  const [googlePlaces,setGooglePlaces]=useState<GooglePlace[]>([]);
  const [googleNextPage,setGoogleNextPage]=useState<string|null>(null);
  const [googleSearchContext,setGoogleSearchContext]=useState<{query:string;location:{lat:number;lng:number;label:string}|null;page:number}|null>(null);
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
  const [rfqOutreachNotes, setRfqOutreachNotes] = useState<Record<string,string>>({});
  const [ownerRequests,setOwnerRequests]=useState<Array<Record<string,any>>>([]);
  const [registrationRequests,setRegistrationRequests]=useState<Array<Record<string,any>>>([]);
  const [ownerReason,setOwnerReason]=useState('');
  const [ownerId,setOwnerId]=useState('');
  const [ownerFields,setOwnerFields]=useState<Record<string,{city:string;state:string;pincode:string}>>({});
  const [showOwners,setShowOwners]=useState(false);
  const [showPlantProfiles,setShowPlantProfiles]=useState(false);
  const [showNativeAutomation,setShowNativeAutomation]=useState(false);
  const [automationTemplates,setAutomationTemplates]=useState<NativeAutomationTemplate[]>([]);
  const [automationHealth,setAutomationHealth]=useState<NativeAutomationHealth | null>(null);
  const [automationJobs,setAutomationJobs]=useState<NativeAutomationJob[]>([]);
  const [automationMin,setAutomationMin]=useState('');
  const [automationMax,setAutomationMax]=useState('');
  const [automationGrades,setAutomationGrades]=useState('');
  const [automationKey,setAutomationKey]=useState('');
  const [plantProfileQueue,setPlantProfileQueue]=useState<Array<Record<string,any>>>([]);
  const [plantProfileReason,setPlantProfileReason]=useState('');
  const [authorityAccounts,setAuthorityAccounts]=useState<AuthorityAccount[]>([]);
  const [showAuthorityAccounts,setShowAuthorityAccounts]=useState(false);
  const [authorityEmail,setAuthorityEmail]=useState('');
  const [authorityName,setAuthorityName]=useState('');
  const [authorityEnabled,setAuthorityEnabled]=useState(true);
  const [authorityGrants,setAuthorityGrants]=useState<string[]>(['support.view','kyc.view']);
  const [authorityReason,setAuthorityReason]=useState('');
  const [authorityReviewReason,setAuthorityReviewReason]=useState('');
  const [centralKycReason,setCentralKycReason]=useState('');
  const [supportCase,setSupportCase]=useState<Record<string,any>|null>(null);
  const [supportAlerts,setSupportAlerts]=useState<Array<Record<string,any>>>([]);
  const [supportAlertsLoaded,setSupportAlertsLoaded]=useState(false);
  const [supportReply,setSupportReply]=useState('');
  const [supportInternal,setSupportInternal]=useState(false);
  const [orderReviewNote,setOrderReviewNote]=useState('');
  const [orderReviewSelection,setOrderReviewSelection]=useState('');
  const [serviceAssignees,setServiceAssignees]=useState<{id:string;name:string}[]>([]);
  const [serviceAssignment,setServiceAssignment]=useState<Record<string,string>>({});
  const [serviceReason,setServiceReason]=useState('');
  const [stepUpPrompt,setStepUpPrompt]=useState<{kind:StepUpKind}|null>(null);
  const [stepUpCode,setStepUpCode]=useState('');
  const [stepUpBusy,setStepUpBusy]=useState(false);
  const [stepUpError,setStepUpError]=useState('');
  const stepUpPromiseRef=useRef<{promise:Promise<boolean>;resolve:(ok:boolean)=>void}|null>(null);

  useEffect(()=>{
    registerStepUpHandler((kind)=>{
      if(stepUpPromiseRef.current)return stepUpPromiseRef.current.promise;
      let resolveFn:(ok:boolean)=>void = ()=>{};
      const promise=new Promise<boolean>(resolve=>{resolveFn=resolve;});
      stepUpPromiseRef.current={promise,resolve:resolveFn};
      setStepUpCode('');
      setStepUpError('');
      setStepUpPrompt({kind});
      return promise;
    });
    return ()=>{
      registerStepUpHandler(null);
      if(stepUpPromiseRef.current){
        stepUpPromiseRef.current.resolve(false);
        stepUpPromiseRef.current=null;
      }
    };
  },[]);

  function finishStepUp(verified:boolean){
    const pending=stepUpPromiseRef.current;
    stepUpPromiseRef.current=null;
    setStepUpPrompt(null);
    setStepUpCode('');
    setStepUpError('');
    pending?.resolve(verified);
  }

  async function submitStepUp(event:React.FormEvent){
    event.preventDefault();
    if(!stepUpPrompt)return;
    const clean=stepUpCode.replace(/\D/g,'').slice(0,6);
    if(clean.length!==6){setStepUpError('Enter your 6-digit authenticator code.');return;}
    setStepUpBusy(true);setStepUpError('');
    try{
      const endpoint=stepUpPrompt.kind==='authority' ? '/api/authority/auth/step-up' : '/api/control-center/step-up';
      await apiClient.post(endpoint,{code:clean});
      finishStepUp(true);
    }catch(failure){
      setStepUpError(errorMessage(failure));
    }finally{
      setStepUpBusy(false);
    }
  }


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
    let active=true,inFlight=false;
    async function refreshNotices(){
      if(!active||inFlight)return;
      inFlight=true;
      try{
        const response=await apiClient.get('/api/notifications',{params:{limit:20}});
        if(!active)return;
        setAdminNotices(response.data?.items||[]);
        setAdminUnread(Number(response.data?.unread||0));
        setAdminNoticeError('');
      }catch(e){if(active)setAdminNoticeError(errorMessage(e));}
      finally{inFlight=false;}
    }
    void refreshNotices();
    const timer=window.setInterval(()=>void refreshNotices(),15000);
    return()=>{active=false;window.clearInterval(timer);};
  },[stage,user?.role,user?.id]);


  async function openAdminApproval(event:string) {
    if((event==='plant_onboarding'||event==='plant_owner_registration') && permissions.includes('plant_owners.manage')){
      await loadOwnerRequests();
    }else if(event==='plant_order_review' && permissions.includes('order.view')){
      await loadWorkspace('plant_order_requests');
    }else if(event==='rmc_rfq_lead' && permissions.includes('support.view')){
      await loadWorkspace('rmc_rfq_leads');
    }else if(event==='plant_profile' && permissions.includes('plant.view')&&permissions.includes('plant_owners.manage')){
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

  async function loadPlantMaster(offset=0,query=masterSearch,resetFilters=false,location=fieldLocation) {
    if(!permissions.includes('plant.view')||!permissions.includes('user.view')){
      setMasterError('Plant and user directory permissions are required.');return;
    }
    const request=++directoryRequest.current;
    setShowPlantMaster(true);setMasterLoading(true);setMasterError('');
    setSelectedGooglePlant(null);setOnboardForm(emptyOnboard);setOnboardError('');
    setMasterDetail(null);setMasterDetailError('');setMasterItems([]);
    try{
      const response=await apiClient.get('/api/control-center/plants/master',{params:{
        q:query,city:resetFilters?'':masterCity,state:resetFilters?'':masterState,status:resetFilters?'all':masterStatus,owner:resetFilters?'all':masterOwner,limit:20,offset,...(location?{lat:location.lat,lng:location.lng}:{})
      }});
      if(request!==directoryRequest.current)return;
      setMasterItems(response.data?.items||[]);
      setMasterTotal(Number(response.data?.total||0));
      setMasterOffset(offset);
    }catch(e){if(request===directoryRequest.current)setMasterError(errorMessage(e));}
    finally{if(request===directoryRequest.current)setMasterLoading(false);}
  }

  async function retryOwnerWelcome(plant:string, delivery:NonNullable<PlantMasterDetail['welcome_deliveries']>[number]) {
    if (plantRecordBusy || !delivery.retry_request_id) return;
    setPlantRecordBusy(true);
    setMasterDetailError('');
    try {
      await apiClient.post(`/api/control-center/plants/${plant}/welcome/${delivery.retry_request_id}/${delivery.channel}/retry`, {attempts:delivery.attempts});
      const response = await apiClient.get<PlantMasterDetail>(`/api/control-center/plants/${plant}/master`);
      setMasterDetail(current=>current?.plant.id===plant ? response.data : current);
      setNotice('Owner welcome queued for another attempt.');
    } catch(error) { setMasterDetailError(errorMessage(error)); }
    finally { setPlantRecordBusy(false); }
  }

  async function openPlantMaster(id:string,intent:'onboard'|'profile'='onboard') {
    setPlantDetailIntent(intent);
    setPlantRecordBusy(true);setSelectedGooglePlant(null);setOnboardForm(emptyOnboard);
    setStaffForm({full_name:'',email:'',role:'',reason:''});setStaffInviteError('');
    setMasterDetail(null);setMasterDetailError('');
    setGovernance(null);setGovError('');setGovReason('');
    setOwnerEmailForPlant('');setOwnerAssignmentReason('');setOwnerAssignmentError('');
    try{
      const response=await apiClient.get('/api/control-center/plants/'+encodeURIComponent(id)+'/master');
      setMasterDetail(response.data as PlantMasterDetail);
    }catch(e){setMasterDetailError(errorMessage(e));}
    finally{setPlantRecordBusy(false);}
  }

  async function searchGooglePlaces(event?:React.FormEvent<HTMLFormElement>,query=placesQuery,location=fieldLocation,pageToken?:string,page=1) {
    event?.preventDefault();
    if(query.trim().length<3||query.trim().length>120){setPlacesError('Enter a plant name or area of 3–120 characters.');return;}
    setSelectedGooglePlant(null);setOnboardForm(emptyOnboard);setMasterDetail(null);setOnboardError('');
    const request=++placesRequest.current;
    setProfileGooglePlant(null);setPlacesLoading(true);setPlacesError('');if(!pageToken){setGooglePlaces([]);setGoogleNextPage(null);setGoogleSearchContext(null);}
    try{
      const term=query.trim();
      const q=event&&!/\b(rmc|concrete|batching)\b/i.test(term)?('ready mix concrete plant '+term).slice(0,120):term;
      const response=await apiClient.get('/api/control-center/plant-acquisition/places',{params:{q,...(location?{lat:location.lat,lng:location.lng}:{}),...(pageToken?{page_token:pageToken}:{})}});
      if(response.data?.configured===false)throw new Error('Google Places is not configured on this backend.');
      if(request!==placesRequest.current)return;
      const entries:GooglePlace[]=response.data?.places||[];
      const withDistance=entries.filter(item=>item.business_status!=='CLOSED_PERMANENTLY').map(item=>{
        if(!location||typeof item.lat!=='number'||typeof item.lng!=='number')return item;
        const rad=Math.PI/180;
        const a=Math.sin((item.lat-location.lat)*rad/2)**2+Math.cos(location.lat*rad)*Math.cos(item.lat*rad)*Math.sin((item.lng-location.lng)*rad/2)**2;
        return {...item,distance_km:6371*2*Math.asin(Math.sqrt(Math.min(1,Math.max(0,a))))};
      }).filter(item=>!location||(typeof item.distance_km==='number'&&item.distance_km<=50));
      setGooglePlaces(old=>[...new Map([...(pageToken?old:[]),...withDistance].map(item=>[item.place_id,item])).values()].sort((a,b)=>(a.distance_km??Infinity)-(b.distance_km??Infinity)));
      setGoogleNextPage(typeof response.data?.next_page_token==='string'&&response.data.next_page_token&&response.data.next_page_token!==pageToken?response.data.next_page_token:null);
      setGoogleSearchContext({query:q,location,page});
    }catch(e){if(request===placesRequest.current)setPlacesError(errorMessage(e));}
    finally{if(request===placesRequest.current)setPlacesLoading(false);}
  }


  async function searchAllPlants(event:React.FormEvent<HTMLFormElement>) {
    event.preventDefault();if(masterLoading||placesLoading)return;
    setGoogleNextPage(null);setGoogleSearchContext(null);
    const term=masterSearch.trim();setMasterCity('');setMasterState('');setMasterStatus('all');setMasterOwner('all');setGooglePlaces([]);setProfileGooglePlant(null);setPlacesError('');
    const q=('ready mix concrete plant '+term).trim().slice(0,120);setPlacesQuery(q);
    await loadPlantMaster(0,term,true);
    if(term.length>=3||fieldLocation)await searchGooglePlaces(undefined,q);
  }
  async function applyFieldLocation(location:{lat:number;lng:number;label:string},navigate=true) {
    locationSelected.current=true;
    const request=locationRequest.current;
    setFieldLocation(location);setFieldLocationOpen(false);setFieldLocationError('');
    const term=location.label==='Current location'?'':location.label;
    setMasterSearch('');setMasterCity('');setMasterState('');setMasterStatus('all');setMasterOwner('all');
    if(navigate)navigateAdmin('plants');
    await loadPlantMaster(0,'',true,location);
    if(request!==locationRequest.current)return;
    const q=('ready mix concrete plant '+term).trim().slice(0,120);setPlacesQuery(q);
    await searchGooglePlaces(undefined,q,location);
  }
  async function chooseFieldArea(event:React.FormEvent<HTMLFormElement>) {
    event.preventDefault();if(fieldLocationBusy||!fieldArea.trim())return;
    const request=++locationRequest.current;
    setFieldLocationBusy(true);setFieldLocationError('');
    try{const {data}=await apiClient.get('/api/maps/geocode',{params:{address:fieldArea.trim()+', India'}});
      if(typeof data.lat!=='number'||typeof data.lng!=='number'||!Number.isFinite(data.lat)||!Number.isFinite(data.lng)||Math.abs(data.lat)>90||Math.abs(data.lng)>180)throw new Error('No usable location returned.');
      if(request===locationRequest.current)await applyFieldLocation({lat:data.lat,lng:data.lng,label:fieldArea.trim()});
    }catch(e){if(request===locationRequest.current)setFieldLocationError(errorMessage(e));}finally{if(request===locationRequest.current)setFieldLocationBusy(false);}
  }
  function chooseCurrentLocation(navigate=true){
    if(fieldLocationBusy)return;
    if(!navigator.geolocation){setFieldLocationError('Location unavailable. Enter a city instead.');return;}
    const request=++locationRequest.current;
    setFieldLocationBusy(true);setFieldLocationError('');
    navigator.geolocation.getCurrentPosition(position=>{if(request!==locationRequest.current)return;void applyFieldLocation({lat:position.coords.latitude,lng:position.coords.longitude,label:'Current location'},navigate).finally(()=>{if(request===locationRequest.current)setFieldLocationBusy(false);});},()=>{if(request!==locationRequest.current)return;setFieldLocationBusy(false);setFieldLocationError('Location unavailable or permission denied. Enter a city instead.');},{timeout:12000,maximumAge:60000});
  }

  async function locateRegisteredPlace(placeId:string, candidate?:GooglePlace, intent:'onboard'|'profile'='onboard') {
    directoryRequest.current++;placesRequest.current++;
    if(!/^[A-Za-z0-9_-]{3,100}$/.test(placeId)){setMapFeedback('Invalid Google Place ID.');return;}
    setSelectedGooglePlant(null);setProfileGooglePlant(null);setOnboardForm(emptyOnboard);setOnboardError('');
    setShowPlantMaster(true);setMasterSearch(placeId);setMasterCity('');setMasterState('');setMasterStatus('all');setMasterOwner('all');
    setMasterLoading(true);setMasterError('');setMapFeedback('');setMasterDetail(null);setMasterDetailError('');
    setMasterItems([]);setMasterTotal(0);setMasterOffset(0);
    try{
      const response=await apiClient.get('/api/control-center/plants/master',{params:{q:placeId,limit:50,offset:0}});
      const matches:PlantMasterItem[]=(response.data?.items||[]).filter((item:PlantMasterItem)=>item.google_place_id===placeId);
      setMasterItems(matches);setMasterTotal(matches.length);
      if(matches.length===1){await openPlantMaster(matches[0].id,intent);setMapFeedback('Exact registered Google Place ID matched. Review the selected plant below.');}
      else if(matches.length>1)setMapFeedback('Multiple registered records have this Place ID. Review duplicates before making changes.');
      else if(candidate&&intent==='profile'){
        setProfileGooglePlant(candidate);setMapFeedback('Google listing only. Register the plant to manage its TrackMyRMC profile.');
      }else if(candidate){
        setSelectedGooglePlant(candidate);
        setOnboardForm({...emptyOnboard,city:candidate.city||'',state:candidate.state||'',pincode:candidate.pincode||''});
        setMapFeedback('New Google-listed plant selected. Confirm the name, location and owner details before registration.');
      }else setMapFeedback('No registered match. Select a Google listing to register the plant.');
    }catch(e){setMasterError(errorMessage(e));}
    finally{setMasterLoading(false);}
  }
  function beginManualPlant(pin?:{lat:number;lng:number}) {
    setGoogleNextPage(null);setGoogleSearchContext(null);
    setMasterDetail(null);setMasterDetailError('');setGovernance(null);setGooglePlaces([]);setProfileGooglePlant(null);
    setSelectedGooglePlant({place_id:'',name:'',address:''});
    setOnboardForm(emptyOnboard);setOnboardError('');
    setManualLocation({name:'',address:'',lat:pin?String(pin.lat):'',lng:pin?String(pin.lng):''});
    setManualConfirmed(false);
    setMapFeedback(pin?'Map coordinates found. Confirm the exact batching plant location before registration.':'Register an unlisted plant by address and confirmed map coordinates.');
  }
  async function geocodeManualPlant() {
    if(geocodeBusy||onboardBusy)return;
    const address=manualLocation.address.trim();
    if(address.length<3){setOnboardError('Enter the complete plant address first.');return;}
    setGeocodeBusy(true);setOnboardError('');setManualConfirmed(false);
    try{
      const {data}=await apiClient.get('/api/maps/geocode',{params:{address:[address,onboardForm.city,onboardForm.state,onboardForm.pincode,'India'].filter(Boolean).join(', ')}});
      if(typeof data.lat!=='number'||typeof data.lng!=='number')throw new Error('No usable coordinates. Enter the exact map pin manually.');
      setManualLocation(old=>({...old,lat:String(data.lat),lng:String(data.lng)}));
      setMapFeedback('Address lookup returned a location. Open the map and confirm or correct the exact coordinates.');
    }catch(e){setOnboardError(errorMessage(e));}
    finally{setGeocodeBusy(false);}
  }
  async function locateMapLink(event:React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if(placesLoading||masterLoading||onboardBusy||staffInviteBusy)return;
    directoryRequest.current++;placesRequest.current++;
    setGoogleNextPage(null);setGoogleSearchContext(null);
    setMapFeedback('');setPlacesError('');setGooglePlaces([]);setMasterItems([]);setMasterTotal(0);setMasterOffset(0);setMasterDetail(null);setProfileGooglePlant(null);
    setSelectedGooglePlant(null);setOnboardForm(emptyOnboard);setOnboardError('');
    setPlacesLoading(true);
    try{
      const {data}=await apiClient.post('/api/control-center/plant-onboarding/resolve-map',{link:mapLink.trim()});
      if(data.place?.place_id){
        const candidate=data.place as GooglePlace;
        setMasterItems([]);setMasterTotal(0);setGooglePlaces([candidate]);setMapFeedback('Exact Google listing found. Choose Invite Plant, Onboard Plant or Plant Profile.');
      }else if(typeof data.pin?.lat==='number'&&typeof data.pin?.lng==='number'){
        beginManualPlant(data.pin);
      }else if(typeof data.query==='string'){
        setMasterSearch(data.query.slice(0,100));setMasterCity('');setMasterState('');setMasterStatus('all');setMasterOwner('all');
        setFieldLocation(null);
        await loadPlantMaster(0,data.query.slice(0,100),true,null);
        setPlacesQuery(data.query);await searchGooglePlaces(undefined,data.query,null);
        setMapFeedback('Choose the exact plant from the matching Google listings.');
      }else throw new Error('No plant location returned.');
    }catch(e){setMapFeedback(errorMessage(e));}
    finally{setPlacesLoading(false);}
  }
  async function registerSelectedPlant(event:React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if(!selectedGooglePlant||onboardBusy||!permissions.includes('plant_owners.manage'))return;
    const place=selectedGooglePlant;
    const manual=!place.place_id;
    const lat=Number(manualLocation.lat),lng=Number(manualLocation.lng);
    if(manual&&(!manualConfirmed||!manualLocation.lat.trim()||!manualLocation.lng.trim()||!Number.isFinite(lat)||!Number.isFinite(lng)||Math.abs(lat)>90||Math.abs(lng)>180||(lat===0&&lng===0))){
      setOnboardError('Confirm the exact plant address and valid map coordinates first.');return;
    }
    if(!window.confirm('Register '+(manual?manualLocation.name:place.name)+' and enable Plant Owner email access for '+onboardForm.email+'? The plant starts in quotation-only mode.'))return;
    setOnboardBusy(true);setOnboardError('');
    try{
      const location=manual?{plant_name:manualLocation.name,address:manualLocation.address,lat,lng,confirm_location:manualConfirmed}:{place_id:place.place_id};
      const {data}=await apiClient.post('/api/control-center/plant-onboarding',{...location,...onboardForm});
      if(!data.plant_id)throw new Error('Registration response did not include a plant record.');
      setSelectedGooglePlant(null);setGooglePlaces([]);setOnboardForm(emptyOnboard);
      await openPlantMaster(data.plant_id);
      setMapFeedback('Plant approved. The owner can sign in with email OTP and MFA without submitting an onboarding request. To activate access on credit, open Plans & Payments → Select plan → Direct Add Plan.');
      setNotice('Plant and owner registration completed. TMRMC verification remains a separate review.');
    }catch(e){setOnboardError(errorMessage(e));}
    finally{setOnboardBusy(false);}
  }
  async function inviteSelectedStaff(event:React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if(!masterDetail||staffInviteBusy||!permissions.includes('plant_owners.manage'))return;
    const id=masterDetail.plant.id;
    if(!window.confirm('Register '+staffForm.email+' as '+staffForm.role+' for '+masterDetail.plant.name+'?'))return;
    setStaffInviteBusy(true);setStaffInviteError('');
    try{
      await apiClient.post('/api/control-center/plants/'+encodeURIComponent(id)+'/staff/invitations',staffForm);
      await openPlantMaster(id);
      setNotice('Staff work email registered. Existing email OTP and authenticator enrollment are required before activation.');
    }catch(e){setStaffInviteError(errorMessage(e));}
    finally{setStaffInviteBusy(false);}
  }
  async function assignSelectedOwner(event:React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if(!masterDetail||!permissions.includes('owner.assign')||ownerAssignmentBusy)return;
    const id=masterDetail.plant.id, email=ownerEmailForPlant.trim(), why=ownerAssignmentReason.trim();
    if(!email||why.length<10||why.length>500){setOwnerAssignmentError('Enter the approved owner email and an audit reason of 10–500 characters.');return;}
    if(!window.confirm('Assign or replace the current owner of '+masterDetail.plant.name+' with the approved account '+email+'? This is audited.'))return;
    setOwnerAssignmentBusy(true);setOwnerAssignmentError('');
    try{
      await apiClient.post('/api/control-center/assign-plant-owner',{plant_id:id,owner_email:email,reason:why});
      await openPlantMaster(id);setNotice('Existing Plant Owner assigned and audited.');
    }catch(e){setOwnerAssignmentError(errorMessage(e));}
    finally{setOwnerAssignmentBusy(false);}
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
    if(!governance||govReason.trim().length<10){
      setGovError('Provide a reason of 10 or more characters.');return;
    }
    const id=governance.plant_id;
    if(!window.confirm('Apply this audited decision to '+governance.plant_name+'?'))return;
    setGovBusy(true);setGovError('');
    try{
      await apiClient.post('/api/control-center/plants/'+encodeURIComponent(id)+'/governance',{
        kind,value:kind==='intake'?govMode:govTrust,
        valid_until:kind==='trust'&&govTrust==='VERIFIED'?govExpiry:null,reason:govReason.trim()
      });
      setGovReason('');
      await openPlantGovernance(id);
      setNotice('Plant decision saved and audited.');
    }catch(e){setGovError(errorMessage(e));}
    finally{setGovBusy(false);}
  }
  async function loadMarketing() {
    const requestVersion=++marketingLoadVersion.current;
    setShowMarketing(true);setMarketingBusy(true);setMarketingError('');
    setMarketingTemplates([]);setMarketingTemplate('');setMarketingImageId('');
    try{
      const overviewRes = await apiClient.get('/api/control-center/marketing/overview');
      if(requestVersion!==marketingLoadVersion.current)return;
      const data = overviewRes.data as MarketingStats;
      setMarketing(data);
      setMarketingSegment(current => {
        if (current && data.segments.some(s => s.id === current)) return current;
        return data.segments[0]?.id || '';
      });
      if(!data.sender_phone_id || !data.sender_role || !data.sender_locale) {
        setMarketingError('Marketing sender configuration is incomplete. Contact the administrator before sending.');
        return;
      }
      const tplRes=await apiClient.get('/api/control-center/whatsapp/templates?sender='+encodeURIComponent(data.sender_role));
      if(requestVersion!==marketingLoadVersion.current)return;
      const tpls = Array.isArray(tplRes.data?.templates) ? tplRes.data.templates.filter((t:{category?:string;language?:string})=>t.category==='MARKETING'&&t.language===data.sender_locale) : [];
      setMarketingTemplates(tpls);
    }catch(e){if(requestVersion===marketingLoadVersion.current)setMarketingError(errorMessage(e));}
    finally{if(requestVersion===marketingLoadVersion.current)setMarketingBusy(false);}
  }

  async function startChannelMessaging() {
    if(marketingBusy || !marketing?.sender_phone_id || !marketing.sender_role || !marketing.sender_locale)return;
    const channel = marketing?.segments.find(s => s.id === marketingSegment);
    if (!channel) {
      setMarketingError('Create or select a channel first.');
      return;
    }
    const tpl = marketingTemplate.trim();
    if (!tpl) {
      setMarketingError('Select or enter an approved Meta WhatsApp template identifier.');
      return;
    }
    if (marketing?.send_enabled && channel.ready === 0) {
      setMarketingError('Record explicit consent for this sender before launching the campaign.');
      return;
    }
    const selectedTemplate = marketingTemplates.find(t=>t.name===tpl);
    if (!selectedTemplate || (selectedTemplate.image_required && !/^\d{1,32}$/.test(marketingImageId.trim()))) {
      setMarketingError('Select a compatible template and provide its Meta-uploaded image ID when required.');
      return;
    }
    const title = `${channel.name} Broadcast`.slice(0, 100);
    const autoReason = `Start WhatsApp channel messaging for ${channel.name} using template ${tpl}`;
    setMarketingBusy(true);setMarketingError('');setNotice('');
    try{
      const created = await apiClient.post('/api/control-center/marketing/campaigns', {
        segment_id: channel.id,
        name: title,
        template: tpl,
        image_media_id: selectedTemplate.image_required ? marketingImageId.trim() : undefined,
        reason: autoReason,
      });
      const campaignId = String(created.data.id);
      await apiClient.post('/api/control-center/marketing/campaigns/' + encodeURIComponent(campaignId) + '/approve', {
        reason: autoReason,
      });
      if (marketing?.send_enabled) {
        const launched = await apiClient.post('/api/control-center/marketing/campaigns/' + encodeURIComponent(campaignId) + '/launch', {
          reason: autoReason,
        });
        setNotice(`Messaging started for "${channel.name}" (${launched.data?.queued ?? channel.members} contacts queued; STOP opt-outs auto-blocked).`);
      } else {
        setNotice(`Campaign "${title}" created & Meta template verified. Live sending is currently paused by backend release policy (ADMIN_MARKETING_SEND_ENABLED).`);
      }
      await loadMarketing();
    }catch(e){setMarketingError(errorMessage(e));}
    finally{setMarketingBusy(false);}
  }

  async function changeCampaignSending(id:string, operation:'pause'|'resume') {
    if (marketingBusy) return;
    setMarketingBusy(true);setMarketingError('');setNotice('');
    try {
      await apiClient.post('/api/control-center/marketing/campaigns/' + encodeURIComponent(id) + '/' + operation, {
        reason: 'Operator requested campaign ' + operation + ' from Marketing CRM',
      });
      setNotice(operation==='pause' ? 'Campaign paused. Messages already in flight may still arrive.' : 'Campaign sending resumed.');
      await loadMarketing();
    } catch(e) { setMarketingError(errorMessage(e)); }
    finally { setMarketingBusy(false); }
  }

  async function cancelMarketingCampaign(id:string) {
    setMarketingBusy(true);setMarketingError('');setNotice('');
    try{
      await apiClient.post('/api/control-center/marketing/campaigns/' + encodeURIComponent(id) + '/cancel', {
        reason: 'Operator cancelled marketing campaign from Marketing CRM',
      });
      setNotice('Campaign cancelled. Messages already accepted by Meta cannot be recalled.');
      await loadMarketing();
    }catch(e){setMarketingError(errorMessage(e));}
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
    if (!permissions.includes('automation.manage')) {
      setError('Automation management permission is required.');
      return;
    }
    if (!paused && !window.confirm('Resume this workflow for all opted-in plants?')) return;
    setBusy(true);setError('');setNotice('');
    try {
      await apiClient.post('/api/control-center/automation/templates/'+encodeURIComponent(template.key)+'/policy',
        {published,globally_paused:paused});
      setNotice('Automation policy updated and audited.');
      await loadNativeAutomation();
    } catch(err) {setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  async function updateAutomationConditions() {
    if (!permissions.includes('automation.manage')) {
      setError('Automation management permission is required.');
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
      await apiClient.put('/api/control-center/automation/templates/'+encodeURIComponent(automationKey)+'/conditions',{
        conditions:{min_quantity_m3:min,max_quantity_m3:max,grade_in:grades}
      });
      setNotice('Versioned rule conditions saved; workflow remains paused.');
      await loadNativeAutomation();
    } catch(err) {setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  async function retryNativeAutomationJob(job:string) {
    if (!permissions.includes('automation.manage')) {
      setError('Automation management permission is required.');
      return;
    }
    if (!window.confirm('Requeue this dead-letter job under current live security rules?')) return;
    setBusy(true);setError('');setNotice('');
    try {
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
    if(user?.role==='central_admin'){setShowOwners(false);setShowPlantProfiles(false);}
    setBusy(true);setError('');setWorkspace(kind);setRecords([]);setWorkspaceOffset(offset);
    setOrderReviewSelection('');setOrderReviewNote('');
    setWorkspaceLoading(true);setWorkspaceError('');
    setSupportCase(null);setSupportAlerts([]);setSupportAlertsLoaded(false);
    setSupportReply('');setSupportInternal(false);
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
    setShowOwners(false);setWorkspace('');setRecords([]);
    setBusy(true);setError('');setShowPlantProfiles(true);
    try{
      const result=await apiClient.get('/api/control-center/plant-profile/pending');
      setPlantProfileQueue(result.data.items||[]);
    }catch(e){setError(errorMessage(e));}
    finally{setBusy(false);}
  }
  async function decidePlantProfile(plant:string,section:string,approve:boolean){
    if(!approve && plantProfileReason.trim().length<10){
      setError('Enter a reason of at least 10 characters for rejection.');
      return;
    }
    setBusy(true);setError('');
    try{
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
    setShowPlantProfiles(false);setWorkspace('');setRecords([]);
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
    if(ownerReason.trim().length<10){setError('Enter a reason (10+ characters).');return;}
    setBusy(true);setError('');
    try{
      await apiClient.post(path,{...body,reason:ownerReason.trim()});
      setNotice('Plant Owner action recorded and audited.');setOwnerReason('');await loadOwnerRequests();
    }catch(e){setError(errorMessage(e));}finally{setBusy(false);}
  }

  async function recordRfqOutreach(id:string, status:'INVITATION_SHARED'|'CONTACTED'|'DECLINED') {
    setBusy(true); setError(''); setNotice('');
    try {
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
    setBusy(true);setError('');setSupportReply('');setSupportInternal(false);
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
      await apiClient.post('/api/assistant/support/staff/cases/'+encodeURIComponent(String(supportCase.id))+'/status',{status});
      setNotice('Support case status updated and audited.');
      const response=await apiClient.get('/api/assistant/support/staff/cases/'+encodeURIComponent(String(supportCase.id)));
      setSupportCase(response.data?.case||null);
    } catch(err){setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  async function decidePlantOrderRequest(outcome: 'await_plant' | 'approve_quotation' | 'decline') {
    if (!orderReviewSelection || orderReviewNote.trim().length < 10) return;
    setBusy(true);setError('');
    try {
      await apiClient.post('/api/control-center/plant-order-requests/'+encodeURIComponent(orderReviewSelection)+'/decision',{
        outcome, note:orderReviewNote.trim(),
      });
      await loadWorkspace('plant_order_requests',workspaceOffset);
      setNotice('Plant order request updated.');
    } catch (err) {setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  async function assignServiceEnquiry(id:string, assignee:string) {
    if(serviceReason.trim().length<10) return;
    setBusy(true);setError('');
    try {
      await apiClient.patch('/api/control-center/service-enquiries/'+encodeURIComponent(id)+'/assignment',{
        assignee:assignee||null, reason:serviceReason.trim(),
      });
      await loadWorkspace('service_enquiries',workspaceOffset);
      setServiceReason('');setNotice('Service enquiry assignment updated.');
    } catch(err){setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  async function updateServiceEnquiry(id:string,status:string) {
    if(!permissions.includes('support.manage'))return;
    setBusy(true);setError('');
    try {
      if(serviceReason.trim().length<10)
        throw new Error('Enter an audit reason (10+ characters).');
      await apiClient.patch('/api/admin/service-enquiries/'+encodeURIComponent(id)+'/status',{
        status,reason:serviceReason.trim(),
      });
      setServiceReason('');setNotice('Service enquiry status updated.');
      const response=await apiClient.get('/api/control-center/collections/service_enquiries',{params:{limit:25,offset:workspaceOffset}});
      setRecords(response.data?.items||[]);
    }catch(err){setError(errorMessage(err));}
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
      if (!authorityEmail.trim() || !authorityName.trim() || authorityReason.trim().length<10) {
        throw new Error('Provide approved email, full name, and an audit reason (10+ characters).');
      }
      await apiClient.post('/api/control-center/authority-access',{
        email:authorityEmail.trim().toLowerCase(), full_name:authorityName.trim(),
        enabled:authorityEnabled,permissions:authorityGrants,reason:authorityReason.trim(),
      });
      setAuthorityReason('');
      setNotice('Authority access saved. Previous sessions were revoked.');
      const response=await apiClient.get('/api/control-center/authority-access');
      setAuthorityAccounts(response.data?.accounts||[]);
    } catch(err) {setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  async function reviewCentralKyc(customerId:string, decision:'approve'|'reject'|'reset') {
    setBusy(true);setError('');
    try {
      if (centralKycReason.trim().length<10) {
        throw new Error('A specific reason (10+ characters) is required.');
      }
      await apiClient.post('/api/control-center/customers/'+encodeURIComponent(customerId)+'/kyc/'+decision,
        {reason:centralKycReason.trim()});
      setCentralKycReason('');
      setNotice('Central Admin KYC decision recorded in the audit log.');
      const response=await apiClient.get('/api/control-center/collections/kyc',{params:{limit:25,offset:0}});
      setRecords(response.data?.items||[]);setWorkspaceOffset(0);
    } catch(err) {setError(errorMessage(err));}
    finally {setBusy(false);}
  }

  async function reviewAuthorityKyc(customerId:string, approve:boolean) {
    setBusy(true);setError('');
    try {
      if (authorityReviewReason.trim().length<10 || authorityReviewReason.trim().length>500)
        throw new Error('Enter a specific reason (10-500 characters).');
      await apiClient.post('/api/staff/customers/'+encodeURIComponent(customerId)+'/kyc/'+(approve?'approve':'reject'),
        {reason:authorityReviewReason.trim()});
      setAuthorityReviewReason('');
      setNotice('KYC decision recorded in the audit log.');
      const response=await apiClient.get('/api/authority/collections/kyc',{params:{limit:25,offset:0}});
      setRecords(response.data?.items||[]);setWorkspaceOffset(0);
    } catch(err) {setError(errorMessage(err));}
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
      if (result?.status === 'ONBOARDING_REQUIRED') {
        setOtp('');
        setChallengeToken('');
        setEnrollment(null);
        setAuthorityEnrollment(false);
        setStage('email');
        setNotice('Your work email is verified, but it is not registered for Admin Console access yet. Complete Plant Owner onboarding in the TrackMyRMC app or contact Central Admin.');
        return;
      }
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
  const canOnboard=permissions.includes('plant.view')&&permissions.includes('user.view');
  const canPay=canOnboard&&permissions.includes('payment.view');
  const canCrm=permissions.includes('support.manage');
  const activeTab=mainTab(adminScreen,plantWorkspace);
  useEffect(()=>{
    if (stage==='authenticated' && user?.role==='central_admin' && (!activeWorkspace||(adminScreen==='plants'&&plantWorkspace==='payments'&&!canPay)||(adminScreen==='plants'&&plantWorkspace==='invitation-report'&&!canCrm))) {
      window.history.replaceState(null,'','#/admin/dashboard');
      setAdminScreen('dashboard');setPlantWorkspace('onboarding');
    }
  }, [activeWorkspace, stage, user?.role,adminScreen,plantWorkspace,canPay,canCrm]);
  const isDark=appearance==='dark'||(appearance==='system'&&systemDark);
  const isCentral = stage === 'authenticated' && user?.role === 'central_admin';
  const normalizedQuery=moduleQuery.trim().toLowerCase();
  const menuGroups=MENU_GROUPS.map(group=>({
    label:group.label,grouped:group.pages.length>1,
    items:group.pages.flatMap(page=>visibleMenu.filter(item=>item.page===page &&
      normalizedQuery.split(/\s+/).every(word=>
        [group.label,item.label,item.caption,MODULE_KEYWORDS[item.page]||''].join(' ').toLowerCase().includes(word)))),
  })).filter(group=>group.items.length>0);
  useEffect(()=>{
    if(!isCentral||!canOnboard||activeTab!=='onboarding'||autoLocationChecked.current)return;
    autoLocationChecked.current=true;
    if(!navigator.geolocation||!navigator.permissions||locationSelected.current)return;
    // Auto-read only an already granted foreground permission; otherwise ask
    // through the visible location picker. Do not prompt on every navigation.
    let active=true;
    void navigator.permissions.query({name:'geolocation'}).then(result=>{
      if(active&&result.state==='granted'&&!locationSelected.current)chooseCurrentLocation(false);
    }).catch(()=>{});
    return()=>{active=false;};
  },[isCentral,canOnboard,activeTab]);
  function goTab(tab:MainTab){
    if(tab==='dashboard')navigateAdmin('dashboard');
    else if(tab==='onboarding'&&canOnboard)openPlantWorkspace('onboarding');
    else if(tab==='payments'&&canPay)openPlantWorkspace('payments');
    else if(tab==='crm'&&canCrm)navigateAdmin('marketing');
    else if(tab==='settings')navigateAdmin('settings');
  }
  const bottomTabs:ReadonlyArray<{key:MainTab;label:string;icon:React.ComponentProps<typeof TrackIcon>['name'];enabled:boolean}>=[
    {key:'dashboard',label:'Dashboard',icon:'admin-dashboard',enabled:true},
    {key:'onboarding',label:'Onboarding',icon:'nearby-rmc-plants',enabled:canOnboard},
    {key:'payments',label:'Plan & Payment',icon:'payment',enabled:canPay},
    {key:'crm',label:'CRM',icon:'marketing-crm',enabled:canCrm},
    {key:'settings',label:'Setting',icon:'settings',enabled:true},
  ];
  const workspaceTitle=adminScreen==='plants'?(plantWorkspace==='payments'?'Plan & Payment':plantWorkspace==='invitation-report'?'Invitation Report':'Onboarding'):activeWorkspace?.label||'Dashboard';
  // Read-only initialization; existing mutation authorization is unchanged.
  useEffect(()=>{
    if(!isCentral||!activeWorkspace)return;
    if(adminScreen==='plants'&&plantWorkspace==='onboarding'&&!showPlantMaster)void loadPlantMaster();
    if(adminScreen==='marketing'&&!showMarketing)void loadMarketing();
    if(adminScreen==='automation'&&!showNativeAutomation)void loadNativeAutomation();
    if(adminScreen==='governance'&&!showAuthorityAccounts)void loadAuthorityAccounts();
  },[isCentral,activeWorkspace?.page,plantWorkspace]);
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
                        <div style={{display:'flex',gap:8,flexWrap:'wrap'}}>
                          {['OPEN','IN_PROGRESS','RESOLVED','CLOSED'].filter(x=>x!==supportCase.status).map(status=>
                            <button type="button" key={status} disabled={busy}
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
            <div className={'tm-workspace-content tm-view-'+adminScreen}>
            {isCentral&&<header className="tm-app-header">
              <div className="tm-app-topbar">
                {canOnboard?<button type="button" className="tm-app-location" aria-label="Select location" aria-expanded={fieldLocationOpen} onClick={()=>setFieldLocationOpen(value=>!value)}><ChevronDown size={17}/><span aria-hidden="true">🇮🇳</span><span>{fieldLocation?.label||'Select location'}</span></button>:<span>TrackMyRMC</span>}
                <div className="tm-app-header-actions">
                  <button type="button" aria-label="Review admin notifications" aria-expanded={showAdminNotices} onClick={()=>setShowAdminNotices(value=>!value)}><TrackIcon name="notifications" size={23}/>{adminUnread>0&&<span className="tm-app-unread">{adminUnread}</span>}</button>
                  <button type="button" aria-label={isDark?'Switch to light theme':'Switch to dark theme'} onClick={()=>setAppearance(isDark?'light':'dark')}><TrackIcon name={isDark?'theme-light':'theme-dark'} size={23}/></button>
                  {permissions.includes('support.view')&&<button type="button" aria-label="Customer support requests" onClick={()=>{navigateAdmin('approvals');void loadWorkspace('support');}}><Headset size={23}/></button>}
                </div>
              </div>
              <div className="tm-app-title"><img src={trackMyRmcMark} alt="TrackMyRMC official logo"/><div><h1 id="portal-title">TrackMyRMC Admin</h1><h2 tabIndex={-1} ref={workspaceHeading}>{workspaceTitle}</h2></div></div>
            </header>}
            {isCentral&&fieldLocationOpen&&permissions.includes('plant.view')&&permissions.includes('user.view')&&<section className="tm-clean-panel" aria-label="Search location">
              <button type="button" disabled={fieldLocationBusy} onClick={()=>chooseCurrentLocation()}><LocateFixed size={17}/> Use current location</button>
              <form className="tm-clean-search" onSubmit={chooseFieldArea}><label>City or area<input value={fieldArea} maxLength={90} onChange={e=>setFieldArea(e.target.value)} required placeholder="City, district or PIN code"/></label><button type="submit" disabled={fieldLocationBusy}>Search location</button></form>
              <button type="button" disabled={fieldLocationBusy} onClick={()=>{locationRequest.current++;placesRequest.current++;setPlacesLoading(false);locationSelected.current=true;setFieldLocation(null);setFieldLocationOpen(false);setGooglePlaces([]);setGoogleNextPage(null);setGoogleSearchContext(null);setMasterSearch('');setMasterCity('');setMasterState('');setMasterStatus('all');setMasterOwner('all');navigateAdmin('plants');void loadPlantMaster(0,'',true,null);}}>Clear location</button>
              <small>Location biases Google results and shows registered plants within 50 km, sorted by distance.</small>
              {fieldLocationError&&<p role="alert">{fieldLocationError}</p>}
            </section>}
            {isCentral&&activeTab==='onboarding'&&adminScreen!=='plants'&&<button type="button" className="tm-app-back" onClick={()=>openPlantWorkspace('onboarding')}>← Back to Onboarding</button>}
            {isCentral&&activeTab==='dashboard'&&adminScreen!=='dashboard'&&<button type="button" className="tm-app-back" onClick={()=>navigateAdmin('dashboard')}>← Dashboard</button>}
            {isCentral&&activeTab==='crm'&&adminScreen!=='marketing'&&<button type="button" className="tm-app-back" onClick={()=>navigateAdmin('marketing')}>← CRM</button>}
            {isCentral&&activeTab==='settings'&&adminScreen!=='settings'&&<button type="button" className="tm-app-back" onClick={()=>navigateAdmin('settings')}>← Setting</button>}
            {isCentral&&adminScreen==='marketing'&&canCrm&&<section aria-label="CRM quick access" className="tm-app-module-section"><h3>Communication &amp; updates</h3><div className="tm-app-module-grid"><button type="button" className="tm-app-module" data-admin-page="chats" onClick={()=>navigateAdmin('chats')}><TrackIcon name="whatsapp-chats" size={27}/><span>WhatsApp Chats</span>{chatUnread>0&&<small>{chatUnread} unread</small>}</button>{canOnboard&&<button type="button" className="tm-app-module" onClick={()=>openPlantWorkspace('invitation-report')}><TrackIcon name="plant-reports" size={27}/><span>Invitation Report</span></button>}</div></section>}

            {isCentral&&adminScreen==='plants'&&plantWorkspace==='payments'&&permissions.includes('plant.view')&&permissions.includes('user.view')&&permissions.includes('payment.view')&&<><PlantPaymentsWorkspace key={paymentPlantId||'directory'} initialPlantId={paymentPlantId} canReconcile={permissions.includes('plant_owners.manage')}/>{permissions.includes('plant_owners.manage')&&<details className="tm-clean-panel"><summary>Commercial plan catalog</summary><CommercialCatalog/></details>}</>}
            {isCentral&&adminScreen==='plants'&&plantWorkspace==='invitation-report'&&permissions.includes('plant.view')&&permissions.includes('user.view')&&permissions.includes('support.manage')&&<PersistentInvitationReport/>}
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
              <div className="tm-dashboard" aria-label="Dashboard overview">
                <section className="tm-dashboard-section" aria-label="Operational summary">
                  <div className="tm-dashboard-section-heading"><div><h3>Operational summary</h3><p>Current platform activity and approvals.</p></div></div>
                  {adminOverviewError&&permissions.includes('system.view')&&<div role="alert" className="tm-feedback tm-feedback-error">{adminOverviewError}</div>}
                  <h3>Quick Access</h3>
                  <div className="tm-app-module-grid" aria-label="Quick admin actions">
                    {visibleMenu.filter(item=>item.page==='approvals'||item.page==='overview').map(item=><button type="button" key={item.page} data-admin-page={item.page} className="tm-app-module" onClick={()=>navigateAdmin(item.page)}><TrackIcon name={item.icon} size={30}/><span>{item.page==='approvals'?'Onboarding & approvals':item.label}</span><small>{item.caption}</small></button>)}
                    {permissions.includes('support.view')&&<button type="button" className="tm-app-module" onClick={()=>{navigateAdmin('approvals');void loadWorkspace('support');}}><TrackIcon name="support-cases" size={30}/><span>Support requests</span></button>}
                  </div>
                  <div className="tm-kpi-row" aria-label="Dashboard live KPI tiles">
                    <div className="tm-kpi-card"><small>Unread notifications</small><strong>{adminNoticeError?'Unavailable':adminUnread}</strong></div>
                    {permissions.includes('system.view')&&adminKpis.slice(0,4).map(item=><div className="tm-kpi-card" key={item.label}>
                      <small>{item.label}</small><strong>{String(item.value)}</strong>
                    </div>)}
                    {permissions.includes('support.manage')&&<div className="tm-kpi-card">
                      <small>Unread WhatsApp chats</small><strong>{chatStats?.unread ?? 'Unavailable'}</strong>
                    </div>}
                  </div>
                  {permissions.includes('system.view')&&!adminOverviewError&&!adminKpis.length&&<p className="tm-search-result-count">Platform metrics are not available yet.</p>}
                </section>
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
            {user.role === 'central_admin' && adminScreen==='overview' && permissions.includes('system.view') && permissions.includes('plant.view') && permissions.includes('payment.view') && <InvestorEvidence key={user.id} />}
            {user.role === 'central_admin' && adminScreen==='visibility' && permissions.includes('plant.view') && permissions.includes('user.view') && permissions.includes('plant_owners.manage') && (
              <PlantVisibility />
            )}
            {user.role === 'central_admin' && adminScreen==='plants' && plantWorkspace==='onboarding' && permissions.includes('plant.view') && permissions.includes('user.view') && (
              <section id="plant-master" aria-label="Central Admin Plant Master" style={{marginTop:18,padding:14,border:'1px solid var(--tm-border)',borderRadius:12}}>
                <div style={{display:'flex',alignItems:'center',gap:10}}>
                  <TrackIcon name="nearby-rmc-plants" size={28} />
                  <div>
                    <h2 style={{margin:0,fontSize:19}}>Nearby RMC Plants</h2>
                    <p style={{fontSize:12,color:'var(--tm-muted)',margin:'4px 0 0'}}>Search by location, plant name or Google Maps link. Invite and register plant accounts.</p>
                  </div>
                </div>

                  <section aria-label="Plant discovery" style={{borderTop:'1px solid var(--tm-border)',marginTop:18,paddingTop:14}}>
                    {fieldLocationBusy&&<p role="status">Finding plants near you…</p>}
                    {!fieldLocation&&<p className="tm-app-location-hint">Select a location above to find nearby plants, or search by name below.</p>}
                    {fieldLocationError&&!fieldLocationOpen&&<p role="status">{fieldLocationError}</p>}
                    <h3 style={{fontSize:16,margin:'0 0 4px'}}>Find plants by city or name</h3>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>Search registered plants and Google listings together.</p>
                    <form onSubmit={searchAllPlants} style={{display:'flex',gap:8,flexWrap:'wrap',alignItems:'end'}}>
                      <label style={{flex:'1 1 230px',fontSize:12}}>City or plant name
                        <input aria-label="Plant Master search" value={masterSearch} maxLength={100} onChange={e=>setMasterSearch(e.target.value)} style={inputStyle} placeholder="Panvel or plant name"/>
                      </label>
                      <button type="submit" disabled={placesLoading||masterLoading||onboardBusy||staffInviteBusy||ownerAssignmentBusy||plantRecordBusy||geocodeBusy} style={{...buttonStyle,width:'auto',marginTop:0}}>Find plants</button>
                    </form>
                    {placesLoading&&<p role="status">Searching Google Places…</p>}
                    {placesError&&<p role="alert">{placesError}</p>}
                    <p style={{fontSize:11,color:'var(--tm-muted)'}}>Google Maps · Up to 20 results per provider page. Load more results when available; coverage depends on Google listings.</p>
                  </section>
                <form onSubmit={locateMapLink} style={{display:'grid',gap:8,marginTop:16,padding:12,border:'1px solid var(--tm-border)',borderRadius:10}}>
                  <label htmlFor="plant-map-link">Google Maps location link</label>
                  <input id="plant-map-link" type="url" required maxLength={2048} value={mapLink} onChange={e=>setMapLink(e.target.value)}
                    style={inputStyle} placeholder="https://www.google.com/maps/…"/>
                  <button type="submit" disabled={masterLoading||placesLoading||ownerAssignmentBusy||onboardBusy||staffInviteBusy||plantRecordBusy||geocodeBusy} style={{...buttonStyle,marginTop:0}}>{placesLoading?'Locating…':'Locate RMC Plant'}</button>
                  {mapFeedback&&<p role="status" style={{fontSize:13,margin:0}}>{mapFeedback}</p>}
                </form>
                {permissions.includes('plant_owners.manage')&&<button type="button" disabled={masterLoading||placesLoading||ownerAssignmentBusy||onboardBusy||staffInviteBusy||plantRecordBusy||geocodeBusy}
                  onClick={()=>beginManualPlant()} style={{...buttonStyle,marginTop:8,background:'var(--tm-raised)',color:'var(--tm-text)',border:'1px solid var(--tm-border)'}}>Plant not on Google Maps? Add by address</button>}
                {(googlePlaces.length>0||googleNextPage)&&!selectedGooglePlant&&!masterDetail&&!profileGooglePlant&&<div className="tm-app-plant-list">
                  <div className="tm-app-section-label"><strong>Nearby Google Maps plants</strong><small>Google Maps</small></div>
                  {googlePlaces.filter(item=>!masterItems.some(registered=>registered.google_place_id===item.place_id)).map(item=>{
                    const actionDisabled=masterLoading||placesLoading||onboardBusy||staffInviteBusy||plantRecordBusy;
                    const actions=<>
                      {permissions.includes('plant_owners.manage')&&<button type="button" disabled={actionDisabled} style={{...buttonStyle,marginTop:0,minHeight:44}} onClick={()=>void locateRegisteredPlace(item.place_id,item)}>Onboard Plant</button>}
                      <button type="button" disabled={actionDisabled} style={{...buttonStyle,marginTop:0,minHeight:44,background:'var(--tm-raised)',color:'var(--tm-text)',border:'1px solid var(--tm-border)'}} onClick={()=>void locateRegisteredPlace(item.place_id,item,'profile')}>Plant Profile</button>
                    </>;
                    return <article key={item.place_id} className="tm-app-plant">
                      <div className="tm-clean-plant-heading"><span className="tm-app-plant-icon"><TrackIcon name="nearby-rmc-plants" size={30}/></span><div><strong>{item.name}</strong><p>{item.address}</p></div></div>
                      <div className="tm-app-plant-meta">{typeof item.distance_km==='number'&&<span>{item.distance_km.toFixed(1)} km away</span>}<span className="tm-app-status">Google listing · Verification not confirmed</span></div>
                      {permissions.includes('support.manage')?<ManualPlantInvite plant={{key:'place:'+item.place_id,name:item.name}}>{actions}</ManualPlantInvite>:<div className="tm-clean-card-actions">{actions}</div>}
                    </article>;
                  })}
                  {googleSearchContext&&<p className="tm-app-location-hint">{googlePlaces.length} matching Google results loaded · {googleSearchContext.page} provider page(s)</p>}
                  {googleNextPage&&googleSearchContext&&<button type="button" className="tm-app-back" disabled={placesLoading||masterLoading||fieldLocationBusy} onClick={()=>void searchGooglePlaces(undefined,googleSearchContext.query,googleSearchContext.location,googleNextPage,googleSearchContext.page+1)}>Load more Google plants</button>}
                </div>}
                {profileGooglePlant&&<section aria-label="Google plant profile" style={{border:'1px solid var(--tm-border)',borderRadius:10,padding:12,marginTop:12}}>
                  <h3>{profileGooglePlant.name}</h3><p>{profileGooglePlant.address}</p>
                  <p>Google listing only. No TrackMyRMC plant record confirmed.</p>
                  <a href={'https://www.google.com/maps/search/?api=1&query='+encodeURIComponent(profileGooglePlant.name)+'&query_place_id='+encodeURIComponent(profileGooglePlant.place_id)} target="_blank" rel="noopener noreferrer">Open Google Maps</a>
                  {permissions.includes('plant_owners.manage')&&<button type="button" style={buttonStyle} disabled={masterLoading||onboardBusy} onClick={()=>void locateRegisteredPlace(profileGooglePlant.place_id,profileGooglePlant)}>Onboard Plant</button>}
                  <button type="button" style={{...buttonStyle,marginTop:8,background:'var(--tm-raised)',color:'var(--tm-text)'}} onClick={()=>setProfileGooglePlant(null)}>Close profile</button>
                </section>}
                {selectedGooglePlant&&<section aria-label="New plant onboarding" style={{border:'1px solid var(--tm-border)',borderRadius:10,padding:14,marginTop:12}}>
                  <h3 style={{marginTop:0}}>{selectedGooglePlant.place_id?selectedGooglePlant.name:'Register plant by address'}</h3>
                  {selectedGooglePlant.place_id&&<p>{selectedGooglePlant.address}</p>}
                  <p style={{fontSize:12,color:'var(--tm-muted)'}}>{selectedGooglePlant.place_id?'Google Maps location selected':'Manual TrackMyRMC listing'} · not registered or TMRMC Verified.</p>
                  {permissions.includes('plant_owners.manage')?<form onSubmit={registerSelectedPlant} style={{display:'grid',gap:10}}>
                    {!selectedGooglePlant.place_id&&<>
                      <h4 style={{margin:0}}>Plant location</h4>
                      <label>Plant name<input required minLength={2} maxLength={160} value={manualLocation.name} onChange={e=>setManualLocation(old=>({...old,name:e.target.value}))} style={inputStyle} disabled={onboardBusy||geocodeBusy}/></label>
                      <label>Complete plant address<textarea required minLength={3} maxLength={255} value={manualLocation.address} onChange={e=>{setManualLocation(old=>({...old,address:e.target.value}));setManualConfirmed(false);}} style={inputStyle} disabled={onboardBusy||geocodeBusy}/></label>
                      <button type="button" disabled={geocodeBusy||onboardBusy} onClick={()=>void geocodeManualPlant()} style={{...buttonStyle,marginTop:0}}>{geocodeBusy?'Locating address…':'Find location from address'}</button>
                      <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,160px),1fr))',gap:8}}>
                        {(['lat','lng'] as const).map(key=><label key={key}>{key==='lat'?'Latitude':'Longitude'}<input required type="number" step="any" min={key==='lat'?-90:-180} max={key==='lat'?90:180} value={manualLocation[key]} onChange={e=>{setManualLocation(old=>({...old,[key]:e.target.value}));setManualConfirmed(false);}} style={inputStyle} disabled={onboardBusy||geocodeBusy}/></label>)}
                      </div>
                      {manualLocation.lat.trim()&&manualLocation.lng.trim()&&Number.isFinite(Number(manualLocation.lat))&&Number.isFinite(Number(manualLocation.lng))&&<a href={'https://www.google.com/maps/search/?api=1&query='+encodeURIComponent(manualLocation.lat+','+manualLocation.lng)} target="_blank" rel="noopener noreferrer" style={{color:'var(--tm-focus)'}}>Review exact plant location on map</a>}
                      <p style={{fontSize:12,color:'var(--tm-muted)',margin:0}}>This creates a TrackMyRMC listing, not a Google Business Profile. If address lookup fails, enter the confirmed coordinates manually.</p>
                    </>}
                    <h4 style={{margin:0}}>Add Plant Owner</h4>
                    <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,200px),1fr))',gap:10}}>
                      {([['owner_name','Owner full name','text',120],['email','Official owner email','email',254],['mobile','Owner mobile number','tel',20],['city','Plant city','text',100],['state','Plant state','text',100],['pincode','Plant PIN code','text',10]] as const).map(([key,label,type,max])=>
                        <label key={key}>{label}<input type={type} required maxLength={max} value={onboardForm[key]} onChange={e=>{setOnboardForm(old=>({...old,[key]:e.target.value}));if(['city','state','pincode'].includes(key))setManualConfirmed(false);}} style={inputStyle} disabled={onboardBusy||geocodeBusy}/></label>)}
                    </div>
                    {!selectedGooglePlant.place_id&&<label style={{display:'flex',gap:8,alignItems:'start'}}><input type="checkbox" required checked={manualConfirmed} onChange={e=>setManualConfirmed(e.target.checked)} disabled={onboardBusy||geocodeBusy}/> I confirmed these coordinates belong to this plant.</label>}
                    <label>Owner authorization and onboarding reason<input required minLength={10} maxLength={500} value={onboardForm.reason} onChange={e=>setOnboardForm(old=>({...old,reason:e.target.value}))} style={inputStyle} disabled={onboardBusy} placeholder="Record confirmed owner consent and evidence"/></label>
                    <label><input type="checkbox" checked={onboardForm.welcome_whatsapp} disabled={onboardBusy}
                      onChange={event=>setOnboardForm(old=>({...old,welcome_whatsapp:event.target.checked}))} /> The owner agreed to receive the onboarding confirmation on WhatsApp.</label>
                    <button type="submit" disabled={onboardBusy||geocodeBusy} style={{...buttonStyle,marginTop:0}}>{onboardBusy?'Registering…':'Register Plant & Owner'}</button>
                    {onboardError&&<p role="alert">{onboardError}</p>}
                  </form>:<p>Plant onboarding permission required.</p>}
                  <p style={{fontSize:12,color:'var(--tm-muted)'}}>Add Plant Staff becomes available on this same card after successful registration.</p>
                </section>}
                <h3 style={{marginTop:16}}>Registered TrackMyRMC plants</h3>
                <details className="tm-clean-panel"><summary>Advanced registered plant filters</summary>
                <button type="button" disabled={masterLoading||ownerAssignmentBusy||onboardBusy||staffInviteBusy||plantRecordBusy||geocodeBusy} onClick={()=>void loadPlantMaster()} style={{...buttonStyle,marginTop:12}}>
                  Refresh registered plants
                </button>
                {showPlantMaster && <>
                  <form onSubmit={event=>{event.preventDefault();void loadPlantMaster(0);}} style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,170px),1fr))',gap:9,marginTop:12}}>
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
                    <label style={{fontSize:12}}>Owner assignment
                      <select aria-label="Owner assignment filter" value={masterOwner} onChange={e=>setMasterOwner(e.target.value as typeof masterOwner)} style={inputStyle}>
                        <option value="all">All owners</option><option value="assigned">Assigned owner</option><option value="unassigned">Unassigned owner</option>
                      </select>
                    </label>
                    <button type="submit" style={{...buttonStyle,alignSelf:'end',marginTop:0}} disabled={masterLoading||onboardBusy||staffInviteBusy||ownerAssignmentBusy||plantRecordBusy||geocodeBusy}>Search plants</button>
                  </form>
                </>}
                </details>
                {showPlantMaster&&<>
                  {masterLoading && <p role="status">Loading Plant Master…</p>}
                  {masterError && <div role="alert" style={{marginTop:12}}>{masterError}
                    <button type="button" onClick={()=>void loadPlantMaster(masterOffset)}>Retry Plant Master</button></div>}
                  {!masterLoading&&!masterError&&<>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>{masterTotal} matching registered plants · Showing {masterItems.length} on this page</p>
                    <div className="tm-app-plant-list">
                      {masterItems.map(item=><article key={item.id} className="tm-app-plant">
                        <div className="tm-clean-plant-heading"><span className="tm-app-plant-icon"><TrackIcon name="nearby-rmc-plants" size={30}/></span><div><strong>{item.name}</strong><p>{item.address||[item.city,item.state].filter(Boolean).join(', ')}</p></div></div>
                        <div className="tm-app-plant-meta">{typeof item.distance_km==='number'&&<span>{item.distance_km.toFixed(1)} km away</span>}<span className="tm-app-status">{!item.active?'Inactive':item.onboarding_approved?'Onboarding approved':'Approval pending'}</span></div>
                        {!!item.grades?.length&&<p style={{fontSize:12}}>Grades: {item.grades.join(', ')}</p>}
                        <p style={{fontSize:12,margin:'6px 0'}}>{item.staff_count} active staff</p>
                        <p style={{fontSize:12,color:'var(--tm-muted)',margin:'6px 0'}}>Owner: {item.owner_name ? <>{item.owner_name} · {item.owner_email||'No email'} · {item.owner_active?'Active':'Inactive'}</> : 'Unassigned Owner'}</p>
                        {(()=>{const actions=<>{permissions.includes('plant_owners.manage')&&<button type="button" disabled={plantRecordBusy||onboardBusy||staffInviteBusy||ownerAssignmentBusy} onClick={()=>void openPlantMaster(item.id,'onboard')}>Onboard Plant</button>}<button type="button" aria-label="Open plant record" disabled={plantRecordBusy||onboardBusy||staffInviteBusy||ownerAssignmentBusy} onClick={()=>void openPlantMaster(item.id,'profile')}>Plant Profile</button></>;return canCrm?<ManualPlantInvite plant={{key:item.google_place_id?'place:'+item.google_place_id:'plant:'+item.id,name:item.name}}>{actions}</ManualPlantInvite>:<div className="tm-clean-card-actions">{actions}</div>;})()}
                      </article>)}
                    </div>
                    {!masterItems.length&&<p>No matching registered plants. Search Google Maps above.</p>}
                    <div style={{display:'flex',gap:8,alignItems:'center',marginTop:10}}>
                      <button type="button" disabled={masterOffset===0||masterLoading||onboardBusy||staffInviteBusy||ownerAssignmentBusy||plantRecordBusy||geocodeBusy} onClick={()=>void loadPlantMaster(Math.max(0,masterOffset-20))}>Previous</button>
                      <button type="button" disabled={masterOffset+20>=masterTotal||masterLoading||onboardBusy||staffInviteBusy||ownerAssignmentBusy||plantRecordBusy||geocodeBusy} onClick={()=>void loadPlantMaster(masterOffset+20)}>Next</button>
                    </div>
                  </>}
                </>}
                {masterDetailError&&<p role="alert">{masterDetailError}</p>}
                  {masterDetail&&<section aria-label="Selected plant details" style={{border:'1px solid var(--tm-control-outline)',background:'var(--tm-raised)',borderRadius:10,padding:14,marginTop:14}}>
                    <h3 style={{margin:'0 0 6px',fontSize:17}}>{masterDetail.plant.name} · Plant record</h3>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>{masterDetail.plant.address}, {masterDetail.plant.city}, {masterDetail.plant.state} {masterDetail.plant.pincode||''}</p>
                    <p style={{fontSize:13}}><strong>Owner:</strong> {masterDetail.plant.owner_name ? <>{masterDetail.plant.owner_name} · {masterDetail.plant.owner_email||'No email'} · {masterDetail.plant.owner_active?'Active':'Inactive'}</> : 'Unassigned Owner'}</p>
                    <p style={{fontSize:12}}><strong>Status:</strong> {masterDetail.plant.onboarding_approved?'Onboarding approved':'Onboarding approval not confirmed'} · {masterDetail.plant.active?'Active':'Inactive'}</p>

                    {plantDetailIntent==='onboard'&&<div style={{display:'grid',gap:8,margin:'12px 0'}}>
                      <h4 style={{margin:0}}>Quick registration</h4>
                    <h4 style={{margin:'15px 0 6px'}}>Staff roles ({masterDetail.staff.length} assigned)</h4>
                    <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,180px),1fr))',gap:8}}>
                      {masterDetail.staff.map(staff=><div key={staff.user_id} style={{border:'1px solid var(--tm-border)',padding:9,borderRadius:8}}>
                        <strong style={{fontSize:13}}>{staff.role.replace(/_/g,' ')}</strong>
                        <p style={{fontSize:12,margin:'5px 0'}}>{staff.name} · {staff.email||'No work email'}</p>
                        <span style={{fontSize:12,color:'var(--tm-muted)'}}>{staff.employment_status}</span>
                      </div>)}
                    </div>
                    {!masterDetail.staff.length&&<p>No staff assignments yet.</p>}
                    <div style={{marginTop:12,padding:12,border:'1px solid var(--tm-border)',borderRadius:10}}>
                      <h4 style={{margin:'0 0 8px'}}>Add Plant Staff</h4>
                      {permissions.includes('plant_owners.manage')&&masterDetail.plant.active&&masterDetail.plant.onboarding_approved&&masterDetail.plant.owner_active?
                        <form onSubmit={inviteSelectedStaff} style={{display:'grid',gap:9}}>
                          <label>Staff role<select aria-label="Staff role" required value={staffForm.role} onChange={e=>setStaffForm(old=>({...old,role:e.target.value}))} style={inputStyle} disabled={staffInviteBusy}>
                            <option value="">Select available role</option>
                            {STAFF_INVITE_ROLES.map(([role,label])=><option key={role} value={role} disabled={masterDetail.staff.some(s=>s.role===role)}>{label}{masterDetail.staff.some(s=>s.role===role)?' — assigned':''}</option>)}
                          </select></label>
                          <label>Staff full name<input required maxLength={120} value={staffForm.full_name} onChange={e=>setStaffForm(old=>({...old,full_name:e.target.value}))} style={inputStyle} disabled={staffInviteBusy}/></label>
                          <label>Staff work email<input type="email" required maxLength={254} value={staffForm.email} onChange={e=>setStaffForm(old=>({...old,email:e.target.value}))} style={inputStyle} disabled={staffInviteBusy}/></label>
                          <label>Staff registration reason<input required minLength={10} maxLength={500} value={staffForm.reason} onChange={e=>setStaffForm(old=>({...old,reason:e.target.value}))} style={inputStyle} disabled={staffInviteBusy}/></label>
                          <button type="submit" disabled={staffInviteBusy||ownerAssignmentBusy||plantRecordBusy||geocodeBusy} style={{...buttonStyle,marginTop:0}}>{staffInviteBusy?'Registering…':'Register Plant Staff'}</button>
                          {staffInviteError&&<p role="alert">{staffInviteError}</p>}
                          <p style={{fontSize:12,color:'var(--tm-muted)',margin:0}}>Reserved role is pending until the employee verifies their work email and completes existing MFA. Repeat for each available role.</p>
                        </form>:<p style={{fontSize:12,color:'var(--tm-muted)'}}>An active approved plant, active owner and existing plant management permission are required.</p>}
                    </div>


                    </div>}
                    {plantDetailIntent==='onboard'&&permissions.includes('plant_owners.manage')&&masterDetail.plant.active&&masterDetail.plant.onboarding_approved&&masterDetail.plant.owner_active&&<QuickDriverRegistration key={masterDetail.plant.id} plantId={masterDetail.plant.id}/>}
                    <details key={plantDetailIntent} open={plantDetailIntent==='profile'?true:undefined} style={{marginTop:12,padding:12,border:'1px solid var(--tm-border)',borderRadius:10}}>
                      <summary style={{cursor:'pointer',fontWeight:700}}>Plant profile, owner assignment, billing & advanced controls</summary>
                    {masterDetail.welcome_deliveries && <section aria-label="Owner welcome delivery">
                      <h4>Owner welcome delivery</h4>
                      {masterDetail.welcome_deliveries.length > 0 ? <ul>
                        {masterDetail.welcome_deliveries.map(delivery=><li key={delivery.channel}>
                          <strong>{delivery.channel === 'email' ? 'Email' : 'WhatsApp'}</strong>{' '}
                          {WELCOME_DELIVERY_STATUS[delivery.status] ?? 'Status unavailable'} · {delivery.attempts} {delivery.attempts === 1 ? 'attempt' : 'attempts'}
                          {delivery.failure && <> · {WELCOME_DELIVERY_FAILURE[delivery.failure] ?? 'Delivery error'}</>}
                          {delivery.retry_request_id && <button type="button" disabled={plantRecordBusy}
                            onClick={()=>void retryOwnerWelcome(masterDetail.plant.id, delivery)}>Retry {delivery.channel} delivery</button>}
                        </li>)}
                      </ul> : <p>No welcome delivery recorded for the current owner.</p>}
                    </section>}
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
                    <div style={{marginTop:14,padding:12,border:'1px solid var(--tm-border)',borderRadius:10}}>
                      <h4 style={{margin:'0 0 6px'}}>Add / assign Plant Owner</h4>
                      {permissions.includes('owner.assign')?<form onSubmit={assignSelectedOwner}>
                        <p style={{fontSize:12,color:'var(--tm-muted)'}}>Assign an existing active Plant Owner by official email. This may replace the current owner. New owners must first complete onboarding.</p>
                        <label>Approved Plant Owner email<input type="email" required maxLength={254} value={ownerEmailForPlant} onChange={e=>setOwnerEmailForPlant(e.target.value)} style={inputStyle} disabled={ownerAssignmentBusy}/></label>
                        <label>Owner assignment audit reason<input required minLength={10} maxLength={500} value={ownerAssignmentReason} onChange={e=>setOwnerAssignmentReason(e.target.value)} style={inputStyle} disabled={ownerAssignmentBusy}/></label>
                        <button type="submit" disabled={ownerAssignmentBusy} style={buttonStyle}>Assign approved Plant Owner</button>
                        {ownerAssignmentError&&<p role="alert">{ownerAssignmentError}</p>}
                      </form>:<p style={{fontSize:12,color:'var(--tm-muted)'}}>Owner assignment permission required.</p>}
                      {permissions.includes('plant_owners.manage')&&<button type="button" style={{...buttonStyle,marginTop:8}} onClick={()=>{navigateAdmin('approvals');void loadOwnerRequests();}}>Open owner onboarding requests</button>}
                    </div>
                    {permissions.includes('plant.view')&&permissions.includes('user.view')&&permissions.includes('payment.view')&&<button type="button" style={buttonStyle} onClick={()=>openPlantWorkspace('payments',masterDetail.plant.id)}>View plant payments</button>}
                    {user?.role==='central_admin'&&permissions.includes('automation.manage')&&permissions.includes('plant.view')&&<IndustrialIntegrations key={masterDetail.plant.id} plantId={masterDetail.plant.id} />}
                    {user?.role==='central_admin'&&permissions.includes('automation.manage')&&permissions.includes('plant.view')&&<WhatsAppConnect key={'whatsapp-'+masterDetail.plant.id} plantId={masterDetail.plant.id} />}
                    {user?.role==='central_admin'&&permissions.includes('plant_owners.manage')&&permissions.includes('plant.view')&&permissions.includes('user.view')&&<StaffWorkspaceConfiguration key={masterDetail.plant.id} plantId={masterDetail.plant.id} staff={masterDetail.staff} onStaffChanged={staff=>setMasterDetail(current=>current&&current.plant.id===masterDetail.plant.id?{...current,staff}:current)}/>}

                    </details>
                    <button type="button" disabled={staffInviteBusy||ownerAssignmentBusy||plantRecordBusy} onClick={()=>setMasterDetail(null)} style={{...buttonStyle,background:'var(--tm-raised)',color:'var(--tm-text)'}}>Close plant record</button>
                  </section>}

                <div className="tm-app-module-grid" aria-label="Plant management tools">{visibleMenu.filter(item=>item.page==='visibility'||item.page==='unowned').map(item=><button className="tm-app-module" data-admin-page={item.page} key={item.page} type="button" onClick={()=>navigateAdmin(item.page)}><TrackIcon name={item.icon} size={24}/><span>{item.label}</span></button>)}</div>
                {permissions.includes('plant_owners.manage')&&<details style={{marginTop:16,border:'1px solid var(--tm-border)',borderRadius:10,padding:12}}><summary style={{fontWeight:700,cursor:'pointer'}}>Advanced bulk onboarding</summary>
                {user?.role==='central_admin' && permissions.includes('plant_owners.manage') &&
                  permissions.includes('plant.view') && permissions.includes('user.view') && <BulkOnboarding />}


                </details>}
              </section>
            )}


            {user.role === 'central_admin' && adminScreen==='marketing' && permissions.includes('support.manage') && (
              <section id="marketing-center" aria-label="Marketing CRM and broadcast drafts"
                style={{marginTop:18,padding:14,border:'1px solid var(--tm-border)',borderRadius:12}}>
                <div style={{display:'flex',gap:10,alignItems:'center'}}>
                  <TrackIcon name="marketing-crm" size={22} />
                  <div>
                    <h2 style={{margin:0,fontSize:19}}>Channels & campaigns</h2>
                    <p style={{fontSize:12,color:'var(--tm-muted)',margin:'4px 0 0'}}>
                      Create or select a channel, import contacts and start an approved campaign. STOP replies are blocked automatically.
                    </p>
                  </div>
                </div>
                <button type="button" disabled={marketingBusy} onClick={()=>void loadMarketing()}
                  style={{...buttonStyle,marginTop:12}}>
                  Refresh marketing data
                </button>
                {showMarketing&&<>
                  {marketingError&&<p role="alert" style={{color:'var(--tm-error-text)'}}>{marketingError}</p>}
                  {marketingBusy&&<p role="status">Updating marketing workspace…</p>}
                  {marketing&&<>
                    <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,115px),1fr))',gap:8,marginTop:12}}>
                      {([
                        ['Stored contacts',marketing.contacts.all],
                        ['Ready to message',marketing.contacts.opted_in],
                        ['Opted out (STOP)',marketing.contacts.opted_out]
                      ] as const).map(([key,value])=><div key={key}
                        style={{border:'1px solid var(--tm-border)',borderRadius:9,padding:10,background:'var(--tm-raised)'}}>
                        <div style={{fontSize:11,color:'var(--tm-muted)'}}>{key}</div>
                        <strong style={{fontSize:20}}>{value}</strong>
                      </div>)}
                    </div>

                    <div style={{marginTop:14}}>
                      <MarketingVcfChannel
                        onChannelCreated={(channelId)=>{
                          setMarketingSegment(channelId);
                          void loadMarketing();
                        }}
                      />
                    </div>

                    <section aria-label="Your marketing channels" style={{marginTop:16}}>
                      <h3 style={{fontSize:17,margin:'0 0 8px'}}>Your Channels</h3>
                      {!marketing.segments.length&&<p style={{fontSize:13,color:'var(--tm-muted)'}}>No broadcasts yet. Create a channel using CSV or VCF above.</p>}
                      <div style={{display:'grid',gridTemplateColumns:'repeat(auto-fit,minmax(min(100%,200px),1fr))',gap:9}}>
                        {marketing.segments.map(channel=><article key={channel.id}
                          style={{padding:12,borderRadius:9,border:'1px solid '+(marketingSegment===channel.id?'var(--tm-orange-action)':'var(--tm-border)'),
                            background:marketingSegment===channel.id?'var(--tm-selected-surface)':'var(--tm-raised)'}}>
                          <strong style={{fontSize:14}}>{channel.name}</strong>
                          <p style={{fontSize:12,color:'var(--tm-muted)',margin:'6px 0'}}>
                            {channel.members} / 1,000 contacts
                          </p>
                          <button type="button" disabled={marketingBusy} aria-label={'Open channel '+channel.name}
                            onClick={()=>{setMarketingSegment(channel.id);setMarketingError('');}}
                            style={{...buttonStyle,marginTop:4,padding:'9px 12px'}}>
                            {marketingSegment===channel.id?'Channel selected':'Select Channel'}
                          </button>
                        </article>)}
                      </div>
                    </section>

                    {marketingSegment&&marketing.segments.some(channel=>channel.id===marketingSegment)&&(() => {
                      const activeChannel = marketing.segments.find(channel=>channel.id===marketingSegment)!;
                      return (
                        <section aria-label="Start messaging channel"
                          style={{marginTop:16,padding:14,border:'1px solid var(--tm-orange-action)',borderRadius:12,background:'var(--tm-raised)',display:'grid',gap:10}}>
                          <div>
                            <h3 style={{fontSize:17,margin:0}}>
                              Broadcast: {activeChannel.name}
                            </h3>
                            <p style={{fontSize:12,color:'var(--tm-muted)',margin:'4px 0 0'}}>
                              Active sender: {marketing.sender_role==='secondary'?'Secondary':marketing.sender_role==='primary'?'Primary':'Not configured'}{marketing.sender_locale?' · '+marketing.sender_locale:''}. {activeChannel.members} contacts in this channel{activeChannel.ready!==undefined ? ' · '+activeChannel.ready+' consented for this sender' : ''}. STOP opt-outs are automatically excluded from sending.
                            </p>
                          </div>
                          {marketing.sender_role && <MarketingContactConsent
                            key={activeChannel.id+':'+(marketing.sender_phone_id||'')}
                            segmentId={activeChannel.id} senderRole={marketing.sender_role}
                            senderId={marketing.sender_phone_id||''} onSaved={()=>void loadMarketing()}/>}
                          {marketingTemplates.length>0 && (
                            <label style={{fontSize:12}}>Approved Meta WhatsApp template
                              <select aria-label="Select approved WhatsApp template" value={marketingTemplate}
                                onChange={e=>{setMarketingTemplate(e.target.value);setMarketingImageId('');}} style={inputStyle} disabled={marketingBusy}>
                                <option value="">Choose an approved template</option>
                                {marketingTemplates.map(t=><option key={t.name} value={t.name}>
                                  {t.name}{t.language ? ` (${t.language})` : ''}{t.image_required ? ' · image' : ''}
                                </option>)}
                              </select>
                            </label>
                          )}
                          {marketingTemplates.find(t=>t.name===marketingTemplate)?.image_required && <label style={{fontSize:12}}>Meta-uploaded JPEG/PNG media ID (active sender)<input style={inputStyle} value={marketingImageId} inputMode="numeric" maxLength={32} onChange={e=>setMarketingImageId(e.target.value)} disabled={marketingBusy}/></label>}
                          {!marketingTemplates.length&&<p role="status" style={{fontSize:12,margin:0}}>No compatible approved WhatsApp template loaded for this sender and language. Refresh marketing data to retry.</p>}
                          <button type="button" disabled={marketingBusy||!marketing.sender_phone_id||!marketing.sender_role||!marketing.sender_locale||!marketingTemplates.some(t=>t.name===marketingTemplate)||activeChannel.members===0||(marketing.send_enabled&&activeChannel.ready===0)||Boolean(marketingTemplates.find(t=>t.name===marketingTemplate)?.image_required&&!/^\d{1,32}$/.test(marketingImageId.trim()))}
                            onClick={()=>void startChannelMessaging()} style={{...buttonStyle,marginTop:2}}>
                            {marketingBusy ? 'Starting Messaging…' : 'Start Messaging'}
                          </button>
                          {!marketing.send_enabled && (
                            <p style={{fontSize:12,color:'var(--tm-warning-text)',margin:0}}>
                              Live delivery is paused. Start Messaging prepares a campaign only. Meta delivery charges may apply when sending is enabled.
                            </p>
                          )}
                        </section>
                      );
                    })()}

                    {marketing.campaigns.length>0 && (
                      <section aria-label="Recent channel campaigns" style={{marginTop:16}}>
                        <h3 style={{fontSize:15,margin:'0 0 8px'}}>Recent Campaigns</h3>
                        {marketing.campaigns.map(draft=><article key={draft.id}
                          style={{borderTop:'1px solid var(--tm-border)',padding:'9px 0',fontSize:13,display:'flex',justifyContent:'space-between',alignItems:'center',gap:8,flexWrap:'wrap'}}>
                          <div>
                            <strong>{draft.name}</strong> · {draft.segment}
                            <div style={{color:'var(--tm-muted)',fontSize:12}}>Template {draft.template} · {draft.status}{draft.sender_phone_id ? ' · sender '+draft.sender_phone_id : marketing.sender_role ? ' · unpinned legacy campaign' : ''}</div>
                          </div>
                          {draft.status==='SENDING' && <button type="button" disabled={marketingBusy}
                            onClick={()=>void changeCampaignSending(draft.id,'pause')}>Pause campaign</button>}
                          {draft.status==='PAUSED' && <button type="button" disabled={marketingBusy||Boolean(marketing.sender_role&&(!draft.sender_phone_id||draft.sender_phone_id!==marketing.sender_phone_id))}
                            onClick={()=>void changeCampaignSending(draft.id,'resume')}>Resume campaign</button>}
                          {['DRAFT','APPROVED','SENDING','PAUSED'].includes(draft.status)&&<button type="button" disabled={marketingBusy}
                            onClick={()=>void cancelMarketingCampaign(draft.id)}
                            style={{...buttonStyle,width:'auto',marginTop:0,padding:'7px 12px',background:'var(--tm-raised)',color:'var(--tm-text)',border:'1px solid var(--tm-border)'}}>
                            Cancel
                          </button>}
                        </article>)}
                      </section>
                    )}
                  </>}
                </>}
              </section>
            )}

            {user.role === 'central_admin' && adminScreen==='automation' && permissions.includes('system.view') && (
              <section id="automation-governance" aria-label="Native automation governance" style={{marginTop:18,padding:14,border:'1px solid var(--tm-border)',borderRadius:10}}>
                <h2 style={{marginTop:0,fontSize:19}}>Native Automation Center</h2>
                <p style={{fontSize:12,color:'var(--tm-muted)'}}>TrackMyRMC-owned Rust workflows. Central policy is separate from each Plant Owner's activation.</p>
                <button type="button" disabled={busy} onClick={()=>void loadNativeAutomation()} style={buttonStyle}>
                  Refresh automation data
                </button>
                {showNativeAutomation && <>
                  <p><strong>Internal worker:</strong> {automationHealth?.worker_enabled ? 'Configured on this API' : 'Disabled (safe default)'}</p>
                  <p><strong>Heartbeat:</strong> {automationHealth?.heartbeat?.recent ? 'Recent worker heartbeat' : 'No recent verified worker heartbeat'}</p>
                  <p style={{fontSize:12,color:'var(--tm-muted)'}}>Queue status: {(automationHealth?.job_counts||[]).map(item=>`${item.status}: ${item.count}`).join(' · ') || 'No jobs recorded'}</p>
                  {!permissions.includes('automation.manage') && <p style={{color:'var(--tm-warning-text)',fontSize:12}}>
                    Read-only access. Automation policy changes require separately approved automation.manage access.
                  </p>}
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
                  Refresh Authority accounts
                </button>
                {showAuthorityAccounts && <>
                  <div style={{display:'grid',gap:9,margin:'12px 0'}}>
                    {authorityAccounts.map(account=><article key={account.id} style={{border:'1px solid var(--tm-border)',borderRadius:10,padding:12,background:'var(--tm-raised)'}}>
                      <strong>{account.full_name}</strong><div style={{fontSize:13,color:'var(--tm-muted)'}}>{account.email}</div>
                      <div style={{fontSize:12,marginTop:5}}>{account.enabled?'Approved':'Disabled'} · MFA {account.mfa_enrolled?'enrolled':'not enrolled'} · {account.permissions.join(', ')||'No grants'}</div>
                      <button type="button" disabled={busy} onClick={()=>{
                        setAuthorityEmail(account.email||'');setAuthorityName(account.full_name||'');
                        setAuthorityEnabled(account.enabled);setAuthorityGrants(account.permissions);
                        setAuthorityReason('');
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
              <h3 className="tm-approval-group-title">Choose a review or record queue</h3>
              <nav className="tm-approval-nav" aria-label="Records and service queues">
                {permissions.includes('plant_owners.manage')&&<button type="button" aria-pressed={showOwners} onClick={()=>void loadOwnerRequests()} disabled={busy} style={{...buttonStyle,marginTop:0,width:'auto'}}>Plant Owner approvals and access</button>}
                {permissions.includes('plant_owners.manage')&&permissions.includes('plant.view')&&<button type="button" aria-pressed={showPlantProfiles} onClick={()=>void loadPlantProfileQueue()} disabled={busy} style={{...buttonStyle,marginTop:0,width:'auto'}}>Plant Profile · Verification Queue</button>}
                {['users','orders','plant_order_requests','support','service_enquiries','rmc_rfq_leads','kyc','audit','sessions'].filter(kind=>permissions.includes(({users:'user.view',plants:'plant.view',orders:'order.view',plant_order_requests:'order.view',support:'support.view',service_enquiries:'support.view',rmc_rfq_leads:'support.view',kyc:'kyc.view',audit:'audit.view',sessions:'session.view'} as Record<string,string>)[kind])).map(kind=>
                  <button key={kind} type="button" aria-pressed={workspace===kind} disabled={busy} onClick={()=>void loadWorkspace(kind)} style={{...buttonStyle,width:'auto',textTransform:'capitalize'}}>{kind==='plant_order_requests'?'Plant Order Requests':kind}</button>)}
              </nav>
              {!showOwners&&!showPlantProfiles&&!workspace&&<p className="tm-search-result-count">Choose a queue above to review its records.</p>}

              {permissions.includes('plant_owners.manage') && permissions.includes('plant.view') && <>
                {showPlantProfiles && <section aria-label="Plant profile verification" style={{display:'grid',gap:12,marginTop:12,marginBottom:18}}>
                  <p style={{color:'var(--tm-muted)'}}>Review owner-submitted data and uploaded certificates before publishing. Unapproved information is never exposed to customers.</p>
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
                {showOwners && <section aria-label="Plant Owner access controls" style={{display:'grid',gap:12,marginTop:12}}>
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
                      {permissions.includes('plant.view')&&permissions.includes('payment.view')&&<CommercialRefunds key={id} kind="registration" scope={id} orderId={id} canManage={permissions.includes('plant_owners.manage')}/>}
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
              {workspace && <><h2 style={{textTransform:'capitalize'}}>{workspace==='plant_order_requests'?'Plant Order Requests':workspace}</h2>
                {workspaceFeedback}
                <div style={{overflowX:'auto'}}><table style={{width:'100%',fontSize:13,borderCollapse:'collapse'}}>
                  <thead><tr>{Object.keys(records[0]||{}).map(key=><th key={key} style={{textAlign:'left',padding:8}}>{key.replace(/_/g,' ')}</th>)}</tr></thead>
                  <tbody>{records.map((row,index)=><tr key={String(row.source||workspace)+':'+String(row.id||index)}>{Object.entries(row).map(([key,value])=><td key={key} style={{padding:8,borderTop:'1px solid var(--tm-border)'}}>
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
                        setOrderReviewSelection(event.target.value);setOrderReviewNote('');
                      }}>
                        <option value="">Select a pending request</option>
                        {records.filter(row=>['PENDING_ADMIN_REVIEW','AWAITING_PLANT'].includes(String(row.status))).map(row=>
                          <option key={String(row.id)} value={String(row.id)}>{String(row.plant_name || 'Google-listed plant')} · {String(row.grade)} · {String(row.id)}</option>)}
                      </select>
                    </label>
                    {orderReviewSelection && <>
                      <label>Customer-visible note<input value={orderReviewNote} minLength={10} maxLength={500}
                        disabled={busy} onChange={event=>setOrderReviewNote(event.target.value)} style={inputStyle}/></label>
                      <div style={{display:'flex',gap:8,flexWrap:'wrap'}}>
                        {([['await_plant','Await plant onboarding'],['approve_quotation','Allow customer to request quotation'],['decline','Decline request']] as const).map(([outcome,label])=>
                          <button key={outcome} type="button" style={{...buttonStyle,width:'auto'}}
                            disabled={busy||orderReviewNote.trim().length<10}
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
                      <button type="button" disabled={busy||serviceReason.trim().length<10
                        || (serviceAssignment[String(row.id)] ?? String(row.assigned_to ?? ''))===String(row.assigned_to ?? '')}
                        onClick={()=>void assignServiceEnquiry(String(row.id),serviceAssignment[String(row.id)] ?? '')}
                        style={{...buttonStyle,width:'auto'}}>Save assignment</button>
                      <div style={{display:'flex',gap:7,flexWrap:'wrap'}}>
                        {['CONTACTED','QUOTED','CLOSED'].filter(x=>x!==row.status).map(status=>
                          <button key={status} type="button" disabled={busy||serviceReason.trim().length<10}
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
                  {records.map(row=><article key={String(row.customer_id)} style={{borderTop:'1px solid var(--tm-border)',padding:12}}>
                    <strong>{String(row.customer||'Customer')}</strong>
                    <p style={{fontSize:12,color:'var(--tm-muted)'}}>Provider-verified name: {String(row.verified_name||'Not confirmed')} · Consent evidence: {row.evidence_verified?'Recorded':'Missing'}</p>
                    <div style={{display:'flex',flexWrap:'wrap',gap:8}}>
                      <button type="button" disabled={busy||!row.evidence_verified||!row.verified_name||centralKycReason.length<10}
                        onClick={()=>void reviewCentralKyc(String(row.customer_id),'approve')}
                        style={{...buttonStyle,width:'auto',background:'var(--tm-success-action)',color:'var(--tm-on-status-action)'}}>Approve verified identity</button>
                      <button type="button" disabled={busy||centralKycReason.length<10}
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
              <AdminSecurity activeSection={adminScreen} permissions={permissions}
                onOpenPlant={permissions.includes('plant.view')&&permissions.includes('user.view')?(id)=>{
                  void loadPlantMaster().then(()=>openPlantMaster(id));navigateAdmin('plants');
                }:undefined} onRevokeAll={()=>{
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
            {isCentral&&adminScreen==='settings'&&<section className="tm-app-module-section" aria-label="Settings and administration">
              <h3>Settings &amp; administration</h3>
              <div className="tm-clean-search"><label>Find a workspace<input type="search" value={moduleQuery} placeholder="Search modules" onChange={event=>setModuleQuery(event.target.value)}/></label>{moduleQuery&&<button type="button" onClick={()=>setModuleQuery('')}>Clear search</button>}</div>
              {menuGroups.map(group=>{const items=group.items.filter(item=>normalizedQuery?item.page!=='settings':mainTab(item.page,'onboarding')==='settings'&&item.page!=='settings');return items.length>0?<section key={group.label} className="tm-app-module-section"><h4>{group.label}</h4><div className="tm-app-module-grid">{items.map(item=><button type="button" key={item.page} data-admin-page={item.page} className="tm-app-module" onClick={()=>navigateAdmin(item.page)}><TrackIcon name={item.icon} size={25}/><span>{item.label}</span><small>{item.caption}</small></button>)}</div></section>:null;})}
              {normalizedQuery&&!menuGroups.some(group=>group.items.some(item=>item.page!=='settings'))&&<p role="status">No matching workspaces.</p>}
              <button type="button" className="tm-app-signout" disabled={busy} onClick={()=>void logout()}><TrackIcon name="logout" size={20}/>Sign out</button>
            </section>}
            {user.role === 'central_admin' && adminScreen==='overview' && permissions.includes('support.manage') && (
              <section aria-label="WhatsApp Chat KPIs" style={{marginTop:15,padding:14,border:'1px solid var(--tm-border)',borderRadius:10}}>
                <h2 style={{fontSize:17,marginTop:0}}>WhatsApp Customer Inbox</h2>
                <div style={{display:'flex',gap:20,flexWrap:'wrap',fontSize:13}}>
                  <span>Conversations: <strong>{chatStats?.conversations??'Unavailable'}</strong></span>
                  <span>Unread: <strong>{chatStats?.unread??'Unavailable'}</strong></span>
                  <span>Incoming (24h): <strong>{chatStats?.incoming_today??'Unavailable'}</strong></span>
                </div>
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
                      <p style={{fontSize:12,color:'var(--tm-muted)'}}>Review trusted evidence under the approved KYC process before making a decision.</p>
                      <label>Decision reason for the audit log (10-500 characters)
                        <textarea maxLength={500} rows={2} value={authorityReviewReason}
                          onChange={e=>setAuthorityReviewReason(e.target.value)} style={inputStyle} disabled={busy}/>
                      </label>
                      {records.map(row=><div key={String(row.customer_id)} style={{borderTop:'1px solid var(--tm-border)',padding:'10px 0'}}>
                        <strong>{String(row.customer||'Customer')}</strong>
                        <p style={{fontSize:12}}>Verified name: {String(row.verified_name||'Missing')} · Provider evidence: {row.evidence_verified?'Confirmed':'Not confirmed'}</p>
                        <div style={{display:'flex',gap:8,flexWrap:'wrap'}}>
                          <button type="button" disabled={busy||authorityReviewReason.trim().length<10||!row.evidence_verified||!row.verified_name}
                            onClick={()=>void reviewAuthorityKyc(String(row.customer_id),true)}
                            style={{...buttonStyle,width:'auto',background:'var(--tm-success-action)',color:'var(--tm-on-status-action)'}}>Approve KYC</button>
                          <button type="button" disabled={busy||authorityReviewReason.trim().length<10}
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
            {isCentral&&<nav className="tm-app-bottom-nav" aria-label="Admin bottom navigation">{bottomTabs.map(tab=><button key={tab.key} type="button" aria-current={activeTab===tab.key?'page':undefined} disabled={!tab.enabled} onClick={()=>goTab(tab.key)}><TrackIcon name={tab.icon} size={25}/><span>{tab.label}</span></button>)}</nav>}
          </div>
        )}

        {stepUpPrompt && (
          <div role="dialog" aria-modal="true" aria-labelledby="step-up-dialog-title"
            style={{position:'fixed',inset:0,background:'rgba(10,16,28,0.65)',display:'flex',alignItems:'center',justifyContent:'center',padding:16,zIndex:1000}}>
            <form onSubmit={submitStepUp}
              style={{width:'100%',maxWidth:400,background:'var(--tm-surface,#ffffff)',color:'var(--tm-ink,#111827)',border:'1px solid var(--tm-border,#d1d5db)',borderRadius:12,padding:20,boxShadow:'0 16px 40px rgba(0,0,0,0.28)'}}>
              <h2 id="step-up-dialog-title" style={{margin:'0 0 8px',fontSize:18}}>
                {stepUpPrompt.kind==='authority' ? 'Verify Authority authenticator' : 'Confirm administrator MFA'}
              </h2>
              <p style={{margin:'0 0 12px',fontSize:13,color:'var(--tm-muted)'}}>
                Enter a fresh 6-digit authenticator code to continue this privileged action. Your session remains valid for 5 minutes after verification.
              </p>
              <label htmlFor="step-up-mfa-code" style={{display:'block',fontSize:13,fontWeight:600}}>Step-up authenticator code</label>
              <input id="step-up-mfa-code" type="password" inputMode="numeric" pattern="[0-9]{6}" maxLength={6} autoComplete="off" autoFocus
                value={stepUpCode} onChange={e=>setStepUpCode(e.target.value)} disabled={stepUpBusy}
                style={{...inputStyle,marginBottom:10}} />
              {stepUpError && <p role="alert" style={{margin:'0 0 10px',fontSize:13,color:'var(--tm-error-text,#b91c1c)'}}>{stepUpError}</p>}
              <div style={{display:'flex',gap:10,justifyContent:'flex-end'}}>
                <button type="button" disabled={stepUpBusy} onClick={()=>finishStepUp(false)}
                  style={{...buttonStyle,width:'auto',background:'transparent',color:'var(--tm-ink,#111827)',border:'1px solid var(--tm-border,#d1d5db)'}}>Cancel</button>
                <button type="submit" disabled={stepUpBusy} style={{...buttonStyle,width:'auto'}}>
                  {stepUpBusy ? 'Verifying…' : 'Verify and continue'}
                </button>
              </div>
            </form>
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
