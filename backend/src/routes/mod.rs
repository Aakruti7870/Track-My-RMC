pub mod account_deletion;
pub mod admin_campaign;
pub mod admin_governance;
pub mod admin_routes;
pub mod admin_whatsapp;
pub mod assistant_routes;
pub mod auth_routes;
pub mod authority_governance;
pub mod automation_routes;
mod bulk_onboarding;
pub mod business_routes;
pub mod cashfree_rmc_prepaid;
pub mod cashfree_sandbox;
pub mod commercial_cashfree_live;
pub mod commercial_cashfree_sandbox;
pub mod concrete_transit_ai;
pub mod control_center_routes;
pub mod customer_order_drafts;
pub mod customer_routes;
pub mod customer_services;
pub mod digilocker_kyc;
pub mod discovery;
pub mod dispatch_whatsapp;
pub mod dispatcher_routes;
pub mod driver_dropoffs;
pub mod driver_profile_routes;
pub mod driver_routes;
pub mod finance_ops_routes;
pub mod health;
pub mod hr_routes;
pub mod invoice_print;
pub mod invoice_workflow;
pub mod loads_routes;
pub mod maps_routes;
pub mod master_data_routes;
pub mod native_automation_routes;
pub mod notifications;
pub mod order_payment;
pub mod owner_access;
pub mod owner_dispatches;
pub mod owner_routes;
pub mod payroll_routes;
pub mod permission_consent;
pub mod plant_onboarding;
mod plant_operations;
pub mod plant_order_review;
pub mod plant_owner_registration;
pub mod plant_plans_routes;
pub mod plant_profile;
pub mod plant_promotions;
pub mod plant_staff_manager;
pub mod play_review;
pub mod provisional_requests;
pub mod rmc_rfq_leads;
pub mod staff_adaptive_workspace;
pub mod staff_collections;
pub mod staff_lifecycle;
pub mod staff_module_permissions;
pub mod staff_routes;
pub mod staff_workspace_drafts;
pub mod storage_routes;
pub mod supervisor_incidents;
pub mod well_known;
pub mod whatsapp_flows_ai;
pub mod workforce_reports;
pub mod workforce_routes;

use crate::state::AppState;
use axum::{
    extract::DefaultBodyLimit,
    routing::{delete, get, patch, post, put},
    Router,
};

pub fn build_app_router(state: AppState) -> Router {
    Router::new()
        .route(
            "/api/admin/auth/logout",
            post(crate::auth::control_center::logout),
        )
        .route(
            "/api/control-center/collections/:kind",
            get(control_center_routes::collection),
        )
        // Meta inbound support inbox: dedicated web-MFA Central Admin only.
        .route(
            "/api/control-center/whatsapp/stats",
            get(admin_whatsapp::stats),
        )
        .route(
            "/api/control-center/whatsapp/chats",
            get(admin_whatsapp::chats),
        )
        .route(
            "/api/control-center/whatsapp/chats/:phone",
            get(admin_whatsapp::messages),
        )
        .route(
            "/api/control-center/whatsapp/chats/:phone/read",
            post(admin_whatsapp::mark_read),
        )
        .route(
            "/api/control-center/whatsapp/chats/:phone/reply",
            post(admin_whatsapp::reply),
        )
        .route(
            "/api/control-center/whatsapp/media/:media_id",
            get(admin_whatsapp::media_proxy),
        )
        .route(
            "/api/control-center/whatsapp/templates",
            get(admin_whatsapp::list_approved_templates),
        )
        .route(
            "/api/control-center/whatsapp/chats/:phone/reopen-template",
            post(admin_whatsapp::reopen_template),
        )
        // Wave 3: WhatsApp Flows v6.0 blueprints, EN/MR/HI order extraction, and AI draft assist.
        .route(
            "/api/control-center/whatsapp/flows/templates",
            get(whatsapp_flows_ai::flow_templates),
        )
        .route(
            "/api/control-center/whatsapp/ai/extract-order",
            post(whatsapp_flows_ai::extract_order),
        )
        .route(
            "/api/control-center/whatsapp/ai/draft-reply",
            post(whatsapp_flows_ai::draft_reply),
        )
        // Wave 3: IS 4926:2003 2-hour concrete transit setting-time risk feed.
        .route(
            "/api/control-center/transit-risk",
            get(concrete_transit_ai::admin_transit_risk),
        )
        .route(
            "/api/owner/plants/:plant_id/transit-risk",
            get(concrete_transit_ai::plant_transit_risk),
        )
        .route(
            "/api/control-center/plants/onboarding-imports",
            post(bulk_onboarding::preview).layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route(
            "/api/control-center/plants/onboarding-imports/:id",
            get(bulk_onboarding::status)
                .post(bulk_onboarding::commit)
                .layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route(
            "/api/control-center/plants/onboarding-imports/:id/cancel",
            post(bulk_onboarding::cancel),
        )
        // Central Admin Plant Master is a distinct, permission-gated read model.
        .route(
            "/api/control-center/plants/master",
            get(control_center_routes::list_plant_master),
        )
        .route(
            "/api/control-center/plants/:plant_id/master",
            get(control_center_routes::get_plant_master),
        )
        .route(
            "/api/control-center/plants/:plant_id/welcome/:request_id/:channel/retry",
            post(control_center_routes::retry_owner_welcome),
        )
        .route(
            "/api/control-center/plants/:plant_id/staff-workspace-draft",
            get(staff_workspace_drafts::get_draft).put(staff_workspace_drafts::save_draft),
        )
        .route(
            "/api/control-center/plants/:plant_id/staff-workspace-draft/register",
            post(staff_workspace_drafts::register_planned),
        )
        .route(
            "/api/control-center/plants/:plant_id/staff-workspace-draft/activation",
            post(staff_adaptive_workspace::set_activation),
        )
        .route(
            "/api/owner/plants/:plant_id/adaptive-workspace",
            get(staff_adaptive_workspace::owner_review)
                .post(staff_adaptive_workspace::owner_decision),
        )
        .route(
            "/api/staff/adaptive-workspace/collection/:kind",
            get(staff_collections::get_adaptive_collection),
        )
        .route(
            "/api/staff/adaptive-workspace/operational-role",
            post(staff_adaptive_workspace::switch_operational_role),
        )
        .route(
            "/api/staff/adaptive-workspace/incidents/:incident_id/acknowledge",
            post(supervisor_incidents::acknowledge_adaptive),
        )
        .route(
            "/api/staff/adaptive-workspace/production/:order_id/start",
            post(staff_routes::start_adaptive_production),
        )
        .route(
            "/api/staff/adaptive-workspace/production/:order_id/complete",
            post(staff_routes::complete_adaptive_production),
        )
        .route(
            "/api/staff/adaptive-workspace/production/:order_id/batch",
            post(staff_routes::record_adaptive_batch),
        )
        .route(
            "/api/staff/adaptive-workspace/inventory/:material_id/adjust",
            post(staff_routes::adjust_adaptive_inventory),
        )
        .route(
            "/api/staff/adaptive-workspace/fleet/:vehicle_id/status",
            post(staff_routes::update_adaptive_fleet_status),
        )
        .route(
            "/api/staff/adaptive-workspace/dispatch/:order_id/dispatch",
            post(staff_routes::dispatch_adaptive_order),
        )
        // Exact Google Place ID hold for linked and unregistered map listings.
        .route(
            "/api/control-center/plants/google-visibility",
            get(admin_governance::held_google_places)
                .post(admin_governance::decide_google_place_visibility),
        )
        .route(
            "/api/control-center/plant-order-requests/:id/decision",
            post(plant_order_review::decide),
        )
        .route(
            "/api/control-center/plant-order-requests/:id/place-name",
            get(plant_order_review::admin_place_name),
        )
        // Phase 2: explicit MFA-gated plant decisions and consent-only CRM.
        .route(
            "/api/control-center/plants/:plant_id/governance",
            get(admin_governance::plant_governance).post(admin_governance::decide_plant),
        )
        .route(
            "/api/control-center/marketing/overview",
            get(admin_governance::marketing_overview),
        )
        .route(
            "/api/control-center/marketing/broadcasts",
            post(admin_governance::create_broadcast),
        )
        .route(
            "/api/control-center/marketing/segments",
            post(admin_governance::create_segment),
        )
        .route(
            "/api/control-center/marketing/contacts/import",
            post(admin_governance::import_contacts),
        )
        .route(
            "/api/control-center/marketing/campaigns",
            post(admin_governance::create_campaign_draft),
        )
        .route(
            "/api/control-center/marketing/contacts",
            get(admin_campaign::contacts),
        )
        .route(
            "/api/control-center/marketing/contacts/consent",
            post(admin_campaign::consent),
        )
        .route(
            "/api/control-center/marketing/campaigns/:id/approve",
            post(admin_campaign::approve),
        )
        .route(
            "/api/control-center/marketing/campaigns/:id/launch",
            post(admin_campaign::launch),
        )
        .route(
            "/api/control-center/marketing/campaigns/:id/cancel",
            post(admin_campaign::cancel),
        )
        .route(
            "/api/control-center/marketing/campaigns/:id/:operation",
            post(admin_campaign::sending_state),
        )
        .route(
            "/api/admin/auth/method",
            post(crate::auth::control_center::method),
        )
        .route(
            "/api/admin/auth/verify-totp",
            post(crate::auth::control_center::login),
        )
        .route("/api/admin/auth/me", get(crate::auth::control_center::me))
        .route(
            "/api/admin/auth/session",
            post(crate::auth::control_center::restore_session),
        )
        .route(
            "/api/admin/auth/session/remember",
            post(crate::auth::control_center::remember_session),
        )
        .route(
            "/api/admin/auth/otp/send",
            post(crate::auth::control_center::send_email_otp),
        )
        .route(
            "/api/admin/auth/recover",
            post(crate::auth::control_center::recover),
        )
        // Authority has its own web-only authentication surface and scoped sessions.
        .route(
            "/api/authority/auth/verify-totp",
            post(crate::auth::authority::login),
        )
        .route(
            "/api/authority/auth/set-initial-password",
            post(crate::auth::authority::set_initial_password),
        )
        .route("/api/authority/auth/me", get(crate::auth::authority::me))
        .route(
            "/api/authority/auth/change-password",
            post(crate::auth::authority::change_password),
        )
        .route(
            "/api/authority/auth/logout",
            post(crate::auth::authority::logout),
        )
        .route(
            "/api/authority/auth/step-up",
            post(crate::auth::authority::step_up),
        )
        .route(
            "/api/authority/collections/:kind",
            get(crate::auth::authority::collection),
        )
        .route(
            "/api/admin/auth/step-up",
            post(control_center_routes::admin_step_up),
        )
        .route(
            "/api/admin/auth/logout-all",
            post(control_center_routes::admin_logout_all),
        )
        // Health check (monitoring & probes)
        .route("/health", get(health::health_check))
        // Android Digital Asset Links and KYC return page
        .route("/.well-known/assetlinks.json", get(well_known::asset_links))
        .route("/kyc/return", get(well_known::kyc_return))
        // --- Account deletion requests (verified public request + authenticated status/cancel) ---
        .route(
            "/api/account-deletion/otp/send",
            post(account_deletion::send_public_otp),
        )
        .route(
            "/api/account-deletion/otp/send-authenticated",
            post(account_deletion::send_signed_in_otp),
        )
        .route(
            "/api/account-deletion/public-request",
            post(account_deletion::submit_public_request),
        )
        .route(
            "/api/account-deletion/status",
            get(account_deletion::status),
        )
        .route(
            "/api/account-deletion/request",
            post(account_deletion::submit_signed_in_request),
        )
        .route(
            "/api/account-deletion/cancel",
            post(account_deletion::cancel),
        )
        // --- User-scoped notifications and push-token registration ---
        .route("/api/notifications", get(notifications::list_notifications))
        .route(
            "/api/notifications/read-all",
            post(notifications::mark_all_read),
        )
        .route(
            "/api/notifications/:id/read",
            post(notifications::mark_one_read),
        )
        .route(
            "/api/notifications/device/register",
            post(notifications::register_device_token),
        )
        .route(
            "/api/notifications/device/unregister",
            post(notifications::unregister_device_token),
        )
        // --- Authentication & Profile ---
        .route("/api/auth/play-review", post(play_review::login))
        .route("/api/auth/register", post(auth_routes::register))
        .route("/api/auth/login", post(auth_routes::login))
        .route("/api/me", get(auth_routes::get_me))
        .route("/api/auth/logout", post(auth_routes::logout))
        .route("/api/auth/refresh", post(crate::auth::refresh::refresh))
        // --- User & Driver Authentication: Meta WhatsApp Cloud API ---
        .route(
            "/api/auth/otp/whatsapp/send",
            post(auth_routes::send_whatsapp_otp),
        )
        .route(
            "/api/auth/otp/whatsapp/verify",
            post(auth_routes::verify_whatsapp_otp),
        )
        // --- Other Roles (Staff, Owner, Super Admin): Email OTP ---
        .route(
            "/api/auth/otp/email/send",
            post(auth_routes::send_email_otp),
        )
        .route(
            "/api/auth/otp/email/verify",
            post(auth_routes::verify_email_otp),
        )
        // Backward-compatible aliases for existing client mobile & admin app code
        .route(
            "/api/staff/auth/send-otp",
            post(auth_routes::send_email_otp),
        )
        .route(
            "/api/staff/auth/verify-otp",
            post(auth_routes::verify_email_otp),
        )
        .route(
            "/api/auth/staff/mfa/method",
            post(auth_routes::staff_mfa_method),
        )
        .route(
            "/api/auth/staff/mfa/enroll/start",
            post(auth_routes::start_staff_mfa_enrollment),
        )
        .route(
            "/api/auth/staff/mfa/enroll/confirm",
            post(auth_routes::confirm_staff_mfa_enrollment),
        )
        // Staff login second factor. Requires verified opaque challenge.
        .route(
            "/api/auth/staff/mfa/verify-totp",
            post(auth_routes::verify_staff_mfa),
        )
        .route(
            "/api/auth/staff/mfa/verify-recovery",
            post(auth_routes::verify_staff_mfa),
        )
        // --- Authenticator App (RFC 6238 TOTP) ---
        .route("/api/auth/totp/setup", post(auth_routes::setup_totp))
        .route(
            "/api/auth/totp/verify-setup",
            post(auth_routes::verify_totp_setup),
        )
        .route("/api/auth/totp/login", post(auth_routes::totp_login))
        // WebAuthn passkey endpoints are intentionally not exposed until full
        // challenge, origin, RP-ID, signature, and counter verification is implemented.
        // --- Master Data & Plant Configuration ---
        .route(
            "/api/master/plants/:plant_id/profile",
            get(master_data_routes::get_plant_profile)
                .post(master_data_routes::update_plant_profile)
                .put(master_data_routes::update_plant_profile),
        )
        .route(
            "/api/master/plants/:plant_id/rate-cards",
            get(master_data_routes::list_rate_cards).post(master_data_routes::create_rate_card),
        )
        .route(
            "/api/master/plants/:plant_id/mix-designs",
            get(master_data_routes::list_mix_designs).post(master_data_routes::create_mix_design),
        )
        .route(
            "/api/master/plants/:plant_id/resources",
            get(master_data_routes::get_plant_resources),
        )
        .route(
            "/api/master/plants/:plant_id/summary",
            get(master_data_routes::get_plant_summary),
        )
        .route(
            "/api/master/plants/:plant_id/summary/export",
            get(master_data_routes::export_plant_summary),
        )
        .route(
            "/api/master/plants/:plant_id/people",
            get(master_data_routes::list_plant_people),
        )
        .route(
            "/api/master/plants/:plant_id/suppliers",
            get(master_data_routes::list_plant_suppliers)
                .post(master_data_routes::create_plant_supplier),
        )
        .route(
            "/api/master/plants/:plant_id/materials",
            get(business_routes::list_materials).post(business_routes::create_material),
        )
        .route(
            "/api/master/plants/:plant_id/materials/:material_id/adjust",
            post(business_routes::adjust_material_stock),
        )
        .route(
            "/api/master/plants/:plant_id/vehicles",
            get(business_routes::list_vehicles).post(business_routes::create_vehicle),
        )
        .route(
            "/api/master/plants/:plant_id/vehicles/:vehicle_id/status",
            patch(business_routes::update_vehicle_status)
                .post(business_routes::update_vehicle_status),
        )
        .route(
            "/api/master/plants/:plant_id/staff",
            post(business_routes::add_plant_staff),
        )
        .route(
            "/api/master/plants/:plant_id/staff/:user_id/suspend",
            post(business_routes::suspend_plant_staff),
        )
        .route(
            "/api/master/plants/:plant_id/staff/:user_id/activate",
            post(business_routes::activate_plant_staff),
        )
        .route(
            "/api/master/plants/:plant_id/staff/:user_id/remove",
            post(business_routes::remove_plant_staff),
        )
        .route(
            "/api/master/plants/:plant_id/customers",
            get(business_routes::list_plant_customers),
        )
        // --- Business Module Operations ---
        .route(
            "/api/business/plants/:plant_id/materials",
            get(business_routes::list_materials).post(business_routes::create_material),
        )
        .route(
            "/api/business/plants/:plant_id/materials/:material_id/adjust",
            post(business_routes::adjust_material_stock),
        )
        .route(
            "/api/business/plants/:plant_id/vehicles",
            get(business_routes::list_vehicles).post(business_routes::create_vehicle),
        )
        .route(
            "/api/business/plants/:plant_id/vehicles/:vehicle_id/status",
            patch(business_routes::update_vehicle_status)
                .post(business_routes::update_vehicle_status),
        )
        .route(
            "/api/staff/manager-access",
            get(plant_staff_manager::get_my_access),
        )
        .route(
            "/api/business/plants/:plant_id/staff/:user_id/manager/grant",
            post(plant_staff_manager::grant),
        )
        .route(
            "/api/business/plants/:plant_id/staff/:user_id/manager/revoke",
            post(plant_staff_manager::revoke),
        )
        .route(
            "/api/business/plants/:plant_id/people",
            get(master_data_routes::list_plant_people).post(business_routes::add_plant_staff),
        )
        .route(
            "/api/business/plants/:plant_id/staff/invitations",
            post(staff_lifecycle::invite),
        )
        .route(
            "/api/business/plants/:plant_id/staff/history",
            get(staff_lifecycle::history),
        )
        .route(
            "/api/business/plants/:plant_id/staff/:user_id/lifecycle",
            post(staff_lifecycle::transition),
        )
        .route(
            "/api/business/plants/:plant_id/people/:user_id/suspend",
            post(business_routes::suspend_plant_staff),
        )
        .route(
            "/api/business/plants/:plant_id/people/:user_id/activate",
            post(business_routes::activate_plant_staff),
        )
        .route(
            "/api/business/plants/:plant_id/people/:user_id/remove",
            post(business_routes::remove_plant_staff),
        )
        .route(
            "/api/business/plants/:plant_id/staff",
            post(business_routes::add_plant_staff),
        )
        .route(
            "/api/business/plants/:plant_id/staff/:user_id/suspend",
            post(business_routes::suspend_plant_staff),
        )
        .route(
            "/api/business/plants/:plant_id/staff/:user_id/activate",
            post(business_routes::activate_plant_staff),
        )
        .route(
            "/api/business/plants/:plant_id/staff/:user_id/remove",
            post(business_routes::remove_plant_staff),
        )
        .route(
            "/api/business/plants/:plant_id/drivers",
            get(driver_profile_routes::list_plant_drivers)
                .put(driver_profile_routes::save_driver_profile),
        )
        .route(
            "/api/business/plants/:plant_id/drivers/invitations",
            post(driver_profile_routes::invite_driver),
        )
        .route(
            "/api/business/plants/:plant_id/drivers/:user_id/status",
            post(driver_profile_routes::set_driver_status),
        )
        .route(
            "/api/business/plants/:plant_id/customers",
            get(business_routes::list_plant_customers),
        )
        .route(
            "/api/master/sites/:site_id",
            delete(master_data_routes::delete_customer_site),
        )
        .route(
            "/api/master/customer/sites",
            get(customer_routes::list_sites).post(customer_routes::create_site),
        )
        .route(
            "/api/master/customer/sites/:site_id",
            delete(master_data_routes::delete_customer_site),
        )
        // Server-driven plant profile: customer sees only centrally approved snapshots.
        .route("/api/plant-profile/schema", get(plant_profile::schema))
        .route(
            "/api/plant-profile/:plant_id",
            get(plant_profile::public_profile),
        )
        .route(
            "/api/plant-profile/:plant_id/editor",
            get(plant_profile::editor),
        )
        .route(
            "/api/plant-profile/:plant_id/sections/:section",
            put(plant_profile::save),
        )
        .route(
            "/api/plant-profile/:plant_id/sections/:section/submit",
            post(plant_profile::submit),
        )
        .route(
            "/api/plant-profile/:plant_id/document/:certificate",
            get(plant_profile::public_document),
        )
        .route(
            "/api/control-center/plant-profile/pending",
            get(plant_profile::pending),
        )
        .route(
            "/api/control-center/plants/:plant_id/profile/:section/decision",
            post(plant_profile::decide),
        )
        .route(
            "/api/control-center/plants/:plant_id/profile/document/:certificate",
            get(plant_profile::review_document),
        )
        // --- Customer Domain ---
        // Customer service enquiries are not orders or official quotations.
        .route(
            "/api/customer/service-enquiries",
            get(customer_services::list_customer).post(customer_services::create),
        )
        .route(
            "/api/staff/supplier-enquiries",
            get(customer_services::list_supplier).post(customer_services::create_supplier),
        )
        .route(
            "/api/owner/dealer-enquiries",
            get(customer_services::list_dealer).post(customer_services::create_dealer),
        )
        .route(
            "/api/control-center/service-enquiries/assignees",
            get(customer_services::list_assignees),
        )
        .route(
            "/api/control-center/service-enquiries/:id/assignment",
            patch(customer_services::assign),
        )
        .route(
            "/api/admin/service-enquiries",
            get(customer_services::list_admin),
        )
        .route(
            "/api/admin/service-enquiries/:id/status",
            patch(customer_services::update_status),
        )
        .route("/api/customer/plants", get(customer_routes::list_plants))
        .route(
            "/api/customer/plants/promoted",
            get(plant_promotions::customer_promoted_plants),
        )
        .route("/api/customer/plants/search", post(discovery::search))
        .route(
            "/api/customer/plants/google-nearby",
            post(discovery::google_nearby),
        )
        .route(
            "/api/customer/plants/google-quote-interest",
            post(discovery::request_google_quote),
        )
        // Full requirement capture for approved and unregistered RMC suppliers.
        .route(
            "/api/customer/rmc-rfq-leads",
            get(rmc_rfq_leads::list_customer).post(rmc_rfq_leads::create),
        )
        .route(
            "/api/customer/plant-order-requests",
            get(plant_order_review::list_customer).post(plant_order_review::create),
        )
        .route(
            "/api/customer/plant-order-requests/:id/place-name",
            get(plant_order_review::customer_place_name),
        )
        .route(
            "/api/customer/rmc-rfq-leads/:lead_id/confirm",
            post(rmc_rfq_leads::confirm_match),
        )
        .route("/api/admin/rmc-rfq-leads", get(rmc_rfq_leads::list_admin))
        .route(
            "/api/admin/rmc-rfq-leads/:lead_id/outreach",
            patch(rmc_rfq_leads::update_admin_outreach),
        )
        .route(
            "/api/control-center/rmc-rfq-leads/:lead_id/outreach",
            patch(rmc_rfq_leads::update_control_center_outreach),
        )
        .route("/api/customer/plants/locate", post(discovery::locate))
        .route(
            "/api/me/permission-consent",
            get(permission_consent::get).put(permission_consent::save),
        )
        .route(
            "/api/customer/compare-plants",
            get(customer_routes::compare_plants),
        )
        .route("/api/customer/grades", get(customer_routes::get_grades))
        .route(
            "/api/customer/project-sites",
            get(customer_routes::project_sites),
        )
        .route(
            "/api/customer/sites",
            get(customer_routes::list_sites).post(customer_routes::create_site),
        )
        .route(
            "/api/customer/sites/:site_id",
            delete(master_data_routes::delete_customer_site),
        )
        .route(
            "/api/customer/home",
            get(customer_routes::get_customer_home),
        )
        .route(
            "/api/customer/orders",
            get(customer_routes::list_orders).post(customer_routes::place_order),
        )
        .route(
            "/api/customer/order-drafts",
            get(customer_order_drafts::list).post(customer_order_drafts::save),
        )
        .route(
            "/api/customer/order-drafts/:id",
            get(customer_order_drafts::get_one).delete(customer_order_drafts::remove),
        )
        .route(
            "/api/customer/order-drafts/:id/provisional",
            post(provisional_requests::submit),
        )
        .route(
            "/api/owner/provisional-requests",
            get(provisional_requests::owner_list),
        )
        .route(
            "/api/owner/provisional-requests/:id/respond",
            post(provisional_requests::respond),
        )
        .route(
            "/api/customer/orders/:id",
            get(customer_routes::get_order_details),
        )
        .route(
            "/api/customer/orders/:id/cancel",
            post(customer_routes::cancel_order),
        )
        .route(
            "/api/customer/orders/:id/accept-payment-terms",
            post(order_payment::accept),
        )
        .route(
            "/api/customer/orders/:id/prepaid/checkout",
            post(cashfree_rmc_prepaid::checkout),
        )
        .route(
            "/api/customer/orders/:id/prepaid/status",
            get(cashfree_rmc_prepaid::status),
        )
        .route(
            "/api/customer/orders/:id/tracking",
            get(customer_routes::get_order_tracking),
        )
        .route(
            "/api/customer/orders/:id/challan",
            get(customer_routes::get_order_challan),
        )
        .route(
            "/api/customer/orders/:id/challan/:load_id",
            get(customer_routes::get_load_challan),
        )
        .route(
            "/api/owner/orders/:id/challan",
            get(customer_routes::get_order_challan),
        )
        .route(
            "/api/owner/orders/:id/challan/:load_id",
            get(customer_routes::get_load_challan),
        )
        .route(
            "/api/customer/rfqs",
            get(customer_routes::list_customer_rfqs)
                .post(customer_routes::create_quotation_request),
        )
        .route(
            "/api/customer/quotation-requests",
            get(customer_routes::list_customer_rfqs)
                .post(customer_routes::create_quotation_request),
        )
        .route(
            "/api/customer/quotations",
            get(finance_ops_routes::list_customer_quotations),
        )
        .route(
            "/api/customer/quotations/:quotation_id/decide",
            post(finance_ops_routes::decide_customer_quotation),
        )
        .route(
            "/api/ops/customer/quotations",
            get(finance_ops_routes::list_customer_quotations),
        )
        .route(
            "/api/ops/customer/quotations/:quotation_id/decision",
            post(finance_ops_routes::decide_customer_quotation),
        )
        .route(
            "/api/customer/pour-plans",
            get(customer_routes::list_pour_plans).post(customer_routes::create_pour_plan),
        )
        .route(
            "/api/customer/pour-plans/:id",
            delete(customer_routes::delete_pour_plan),
        )
        .route(
            "/api/customer/receiving-records",
            get(customer_routes::list_receiving_records)
                .post(customer_routes::create_receiving_record),
        )
        .route(
            "/api/customer/receiving-records/:id",
            delete(customer_routes::delete_receiving_record),
        )
        .route(
            "/api/customer/receiving-records/:record_id/cube-tests",
            post(customer_routes::add_cube_test_result),
        )
        .route(
            "/api/customer/receiving-records/:record_id/cube-results",
            patch(customer_routes::add_cube_test_result)
                .post(customer_routes::add_cube_test_result),
        )
        .route("/api/customer/kyc", get(digilocker_kyc::status))
        .route("/api/customer/kyc/start", post(digilocker_kyc::start))
        // --- Driver Domain ---
        .route("/api/driver/home", get(driver_routes::get_driver_home))
        .route("/api/driver/drop-offs", get(driver_dropoffs::overview))
        .route("/api/driver/vehicle-logs", post(driver_dropoffs::record))
        .route(
            "/api/driver/identity",
            get(driver_profile_routes::get_driver_identity),
        )
        .route(
            "/api/driver/attendance",
            get(driver_routes::get_driver_attendance),
        )
        .route(
            "/api/driver/attendance/checkin",
            post(driver_routes::check_in_driver),
        )
        .route(
            "/api/driver/attendance/checkout",
            post(driver_routes::check_out_driver),
        )
        .route("/api/driver/trips", get(driver_routes::get_driver_trips))
        .route("/api/driver/location", post(driver_routes::update_location))
        .route(
            "/api/driver/trips/:trip_id/location",
            post(driver_routes::update_trip_location),
        )
        .route(
            "/api/driver/trips/:load_id/sign",
            post(driver_routes::sign_challan),
        )
        .route(
            "/api/driver/trips/:load_id/pod",
            post(driver_routes::submit_pod),
        )
        .route(
            "/api/driver/trips/:trip_id",
            get(driver_routes::get_trip_details),
        )
        .route(
            "/api/driver/trips/:trip_id/start",
            post(driver_routes::start_trip),
        )
        .route(
            "/api/driver/trips/:trip_id/arrive",
            post(driver_routes::arrive_trip),
        )
        .route(
            "/api/driver/trips/:trip_id/unload",
            post(driver_routes::unload_trip),
        )
        .route("/api/driver/sos", post(driver_routes::trigger_driver_sos))
        .route(
            "/api/driver/sos/status",
            get(driver_routes::get_driver_sos_status),
        )
        // --- Dispatcher Domain ---
        .route(
            "/api/dispatcher/fleet/:plant_id",
            get(dispatcher_routes::get_plant_fleet),
        )
        .route(
            "/api/dispatcher/loads/assign",
            post(dispatcher_routes::assign_load),
        )
        .route(
            "/api/dispatcher/orders/:id/status",
            patch(dispatcher_routes::update_order_status),
        )
        // --- Plant Loads & Production Dispatch Operations ---
        .route(
            "/api/loads/order/:order_id",
            get(loads_routes::list_order_loads).post(loads_routes::create_order_load),
        )
        .route(
            "/api/loads/orders/:order_id",
            get(loads_routes::list_order_loads).post(loads_routes::create_order_load),
        )
        .route(
            "/api/loads/:load_id/assign",
            post(loads_routes::assign_load_mixer_driver)
                .put(loads_routes::assign_load_mixer_driver),
        )
        .route(
            "/api/loads/:load_id/assignment",
            put(loads_routes::assign_load_mixer_driver)
                .post(loads_routes::assign_load_mixer_driver),
        )
        .route(
            "/api/loads/:load_id/prepare",
            post(loads_routes::prepare_load),
        )
        .route(
            "/api/loads/:load_id/dispatch",
            post(loads_routes::dispatch_load),
        )
        .route(
            "/api/loads/:load_id/cancel",
            post(loads_routes::cancel_load),
        )
        .route("/api/loads/gate-pass", post(loads_routes::issue_gate_pass))
        // --- Staff Operations Domain ---
        .route(
            "/api/staff/module-permissions",
            get(staff_module_permissions::get_mine),
        )
        .route(
            "/api/owner/plants/:plant_id/staff/:staff_id/module-permissions",
            get(staff_module_permissions::get_staff).put(staff_module_permissions::replace_staff),
        )
        .route("/api/staff/home", get(staff_routes::get_staff_home))
        .route(
            "/api/staff/incidents/:incident_id/acknowledge",
            post(supervisor_incidents::acknowledge),
        )
        .route(
            "/api/staff/collection/:kind",
            get(staff_collections::get_staff_collection),
        )
        .route("/api/staff/fleet", get(staff_routes::list_staff_fleet))
        .route("/api/staff/drivers", get(staff_routes::list_staff_drivers))
        .route(
            "/api/staff/orders/:order_id",
            get(staff_routes::get_staff_order),
        )
        .route(
            "/api/staff/orders/:order_id/assign-tm",
            post(staff_routes::assign_tm_to_order),
        )
        .route(
            "/api/staff/orders/:order_id/assign-driver",
            post(staff_routes::assign_driver_to_order),
        )
        .route(
            "/api/staff/orders/:order_id/generate-challan",
            post(staff_routes::generate_order_challan),
        )
        .route(
            "/api/staff/orders/:order_id/dispatch",
            post(staff_routes::dispatch_order),
        )
        .route(
            "/api/staff/orders/:order_id/production",
            get(staff_routes::get_production_status),
        )
        .route(
            "/api/staff/orders/:order_id/production/start",
            post(staff_routes::start_production),
        )
        .route(
            "/api/staff/orders/:order_id/production/batch",
            post(staff_routes::record_batch),
        )
        .route(
            "/api/staff/orders/:order_id/production/complete",
            post(staff_routes::complete_production),
        )
        .route(
            "/api/staff/quality",
            post(staff_routes::record_quality_test),
        )
        .route(
            "/api/staff/quality/:order_id",
            get(staff_routes::get_quality_details),
        )
        .route(
            "/api/staff/orders/:order_id/quality",
            get(staff_routes::get_quality_details).post(staff_routes::record_order_quality_test),
        )
        .route(
            "/api/staff/invoices/:invoice_id/payment",
            post(staff_routes::record_invoice_payment),
        )
        .route(
            "/api/staff/customers/:customer_id/kyc/approve",
            post(staff_routes::approve_customer_kyc),
        )
        .route(
            "/api/staff/customers/:customer_id/kyc/reject",
            post(staff_routes::reject_customer_kyc),
        )
        .route(
            "/api/staff/customers/:customer_id/kyc/reset",
            post(staff_routes::reset_customer_kyc),
        )
        // --- Commercial Operations & Plant Finances ---
        .route(
            "/api/ops/plants/:plant_id/quotations",
            get(finance_ops_routes::list_plant_quotations)
                .post(finance_ops_routes::create_plant_quotation),
        )
        .route(
            "/api/ops/plants/:plant_id/quotation-requests",
            get(finance_ops_routes::list_plant_quotation_requests),
        )
        .route(
            "/api/ops/plants/:plant_id/quotation-requests/:request_id/respond",
            post(finance_ops_routes::respond_quotation_request),
        )
        .route(
            "/api/ops/plants/:plant_id/expenses",
            get(finance_ops_routes::list_plant_expenses)
                .post(finance_ops_routes::record_plant_expense),
        )
        .route(
            "/api/ops/plants/:plant_id/diesel",
            get(finance_ops_routes::list_diesel_transactions)
                .post(finance_ops_routes::record_diesel_transaction),
        )
        .route(
            "/api/ops/plants/:plant_id/purchases",
            get(finance_ops_routes::list_purchase_receipts)
                .post(finance_ops_routes::record_purchase_receipt),
        )
        // Admin-assisted onboarding and staff invitations use the existing web admin session.
        .route(
            "/api/control-center/plant-onboarding/resolve-map",
            post(plant_onboarding::resolve_admin_map),
        )
        .route(
            "/api/control-center/plant-onboarding",
            post(plant_onboarding::admin_onboard),
        )
        .route(
            "/api/control-center/plants/:plant_id/staff/invitations",
            post(staff_lifecycle::admin_invite),
        )
        // --- Plant discovery and public partner onboarding ---
        .route(
            "/api/plant-onboarding/places",
            get(plant_onboarding::search_places),
        )
        .route(
            "/api/plant-onboarding/requests",
            post(plant_onboarding::submit_onboarding),
        )
        // Five-field contact registration does not approve a plant or account.
        .route(
            "/api/plant-owner-registration/verified-status",
            post(plant_owner_registration::verified_status),
        )
        .route(
            "/api/plant-owner-registration/requests",
            post(plant_owner_registration::submit),
        )
        .route(
            "/api/control-center/plant-owner-registration/requests",
            get(plant_owner_registration::list),
        )
        .route(
            "/api/control-center/plant-owner-registration/:request_id/contacted",
            post(plant_owner_registration::mark_contacted),
        )
        .route(
            "/api/plant-discovery/requests",
            get(plant_onboarding::list_requests),
        )
        .route(
            "/api/plant-discovery/requests/:request_id/approve",
            post(plant_onboarding::approve_listing),
        )
        .route(
            "/api/plant-discovery/requests/:request_id/reject",
            post(plant_onboarding::reject_listing),
        )
        // --- Owner Domain ---
        .route("/api/master/my-plants", get(owner_routes::my_plants))
        .route(
            "/api/owner/plants",
            get(owner_routes::list_owner_plants).post(owner_routes::create_plant),
        )
        .route(
            "/api/owner/billing",
            get(owner_routes::get_billing_overview),
        )
        .route("/api/owner/home", get(owner_routes::get_owner_home))
        .route(
            "/api/owner/plants/:plant_id/business-summary",
            get(owner_routes::business_summary),
        )
        .route(
            "/api/plant-operations/:plant_id/pipeline",
            get(plant_operations::pipeline),
        )
        .route(
            "/api/plant-operations/:plant_id/registers/:kind",
            get(plant_operations::register),
        )
        .route("/api/owner/dispatches/today", get(owner_dispatches::today))
        .route(
            "/api/control-center/owners/:user_id/status",
            post(owner_access::status),
        )
        .route(
            "/api/owner/orders/:order_id/production",
            get(staff_routes::get_production_status),
        )
        .route(
            "/api/owner/orders/:order_id/production/start",
            post(staff_routes::start_production),
        )
        .route(
            "/api/owner/orders/:order_id/production/batch",
            post(staff_routes::record_batch),
        )
        .route(
            "/api/owner/orders/:order_id/production/complete",
            post(staff_routes::complete_production),
        )
        .route(
            "/api/owner/orders/:order_id/invoice",
            post(owner_routes::create_order_invoice),
        )
        .route(
            "/api/staff/orders/:order_id/invoice",
            post(owner_routes::create_order_invoice),
        )
        .route(
            "/api/owner/orders/:order_id",
            get(customer_routes::get_order_details),
        )
        .route("/api/owner/orders", get(owner_routes::list_owner_orders))
        .route(
            "/api/owner/orders/:order_id/approve",
            post(owner_routes::approve_order),
        )
        .route(
            "/api/owner/orders/:order_id/payment-offer",
            post(order_payment::offer),
        )
        .route(
            "/api/owner/orders/:order_id/reject",
            post(owner_routes::reject_order),
        )
        .route("/api/owner/fleet", get(owner_routes::list_owner_fleet))
        .route("/api/owner/drivers", get(owner_routes::list_owner_drivers))
        .route(
            "/api/owner/incidents",
            get(owner_routes::list_owner_incidents),
        )
        .route(
            "/api/owner/incidents/:alert_id/resolve",
            post(owner_routes::resolve_incident),
        )
        .route(
            "/api/owner/invoices",
            get(owner_routes::list_owner_invoices),
        )
        .route(
            "/api/owner/plants/:plant_id/invoices",
            get(owner_routes::list_owner_plant_invoices),
        )
        // One global invoice template, plant-scoped buyer master and draft review.
        .route(
            "/api/invoice-workspace/orders/:order_id",
            get(invoice_workflow::workspace),
        )
        .route(
            "/api/invoice-workspace/plants/:plant_id/buyers",
            post(invoice_workflow::buyer_upsert),
        )
        .route(
            "/api/invoice-workspace/plants/:plant_id/compliance",
            post(invoice_workflow::record_compliance),
        )
        .route(
            "/api/invoice-workspace/drafts/:draft_id",
            put(invoice_workflow::save_draft),
        )
        .route(
            "/api/invoice-workspace/drafts/:draft_id/preview",
            get(invoice_workflow::preview),
        )
        .route(
            "/api/invoice-workspace/drafts/:draft_id/issue",
            post(invoice_workflow::issue),
        )
        .route(
            "/api/invoices/:invoice_id/print",
            get(invoice_workflow::issued_document),
        )
        .route(
            "/api/owner/invoices/:invoice_id/payment",
            post(owner_routes::record_owner_invoice_payment),
        )
        .route(
            "/api/owner/payments",
            post(owner_routes::record_owner_payment),
        )
        .route("/api/owner/ledger", get(owner_routes::get_owner_ledger))
        .route("/api/owner/insights", get(owner_routes::get_owner_insights))
        // --- Enquiry-Based Plant Promotions & 2-Min Cyclic Rotation ---
        .route(
            "/api/owner/promotions",
            get(plant_promotions::owner_overview),
        )
        .route(
            "/api/owner/promotions/enquiries",
            post(plant_promotions::submit_enquiry),
        )
        .route(
            "/api/control-center/promotions",
            get(plant_promotions::admin_list),
        )
        .route(
            "/api/control-center/promotions/activate",
            post(plant_promotions::admin_activate),
        )
        .route(
            "/api/control-center/promotions/:plant_id/radius",
            patch(plant_promotions::admin_update_radius),
        )
        .route(
            "/api/control-center/promotions/:plant_id/status",
            post(plant_promotions::admin_set_status),
        )
        // --- Plant Subscriptions & Commercial Plans ---
        .route(
            "/api/payments/cashfree/commercial-live/plants/:plant_id",
            get(commercial_cashfree_live::context),
        )
        .route(
            "/api/payments/cashfree/commercial-live/plants/:plant_id/history",
            get(commercial_cashfree_live::history),
        )
        .route(
            "/api/payments/cashfree/commercial-live/checkout",
            post(commercial_cashfree_live::checkout),
        )
        .route(
            "/api/payments/cashfree/commercial-live/orders/:id/reconcile",
            post(commercial_cashfree_live::status),
        )
        .route(
            "/api/payments/cashfree/commercial-live/orders/:id/invoice",
            get(commercial_cashfree_live::invoice),
        )
        .route(
            "/api/control-center/plants/:plant_id/commercial-payments",
            get(commercial_cashfree_live::admin_review),
        )
        .route(
            "/api/control-center/plants/:plant_id/commercial-payments/:id/reconcile",
            post(commercial_cashfree_live::admin_reconcile),
        )
        .route(
            "/api/payments/cashfree/commercial-registration/context",
            post(commercial_cashfree_live::registration_context),
        )
        .route(
            "/api/payments/cashfree/commercial-registration/checkout",
            post(commercial_cashfree_live::registration_checkout),
        )
        .route(
            "/api/payments/cashfree/commercial-registration/status",
            post(commercial_cashfree_live::registration_status),
        )
        .route(
            "/api/control-center/plants/:plant_id/commercial-registration/link",
            post(commercial_cashfree_live::admin_link_registration),
        )
        .route(
            "/api/payments/cashfree/commercial-live/webhook",
            post(commercial_cashfree_live::webhook),
        )
        .route(
            "/api/payments/cashfree/commercial-sandbox/plants/:plant_id",
            get(commercial_cashfree_sandbox::context),
        )
        .route(
            "/api/payments/cashfree/commercial-sandbox/checkout",
            post(commercial_cashfree_sandbox::checkout),
        )
        .route(
            "/api/payments/cashfree/commercial-sandbox/orders/:id/reconcile",
            post(commercial_cashfree_sandbox::status),
        )
        .route(
            "/api/payments/cashfree/commercial-sandbox/webhook",
            post(commercial_cashfree_sandbox::webhook),
        )
        .route(
            "/api/control-center/commercial-catalog",
            post(plant_plans_routes::publish_catalog),
        )
        .route(
            "/api/plant-plans/launch-catalog",
            get(plant_plans_routes::get_launch_catalog),
        )
        .route(
            "/api/plant-plans/lifecycle",
            get(plant_plans_routes::get_lifecycle),
        )
        .route(
            "/api/plant-plans/context",
            get(plant_plans_routes::get_plan_context),
        )
        .route(
            "/api/plant-plans/quote",
            post(plant_plans_routes::quote_plan),
        )
        .route(
            "/api/plant-plans/validate-promo",
            post(plant_plans_routes::validate_promo_code),
        )
        .route(
            "/api/plant-plans/activate",
            post(plant_plans_routes::activate_plan),
        )
        .route(
            "/api/plant-plans/payments",
            get(plant_plans_routes::list_payment_history),
        )
        .route(
            "/api/plant-plans/payment-history",
            get(plant_plans_routes::list_payment_history),
        )
        .route(
            "/api/plant-plans/payments/:order_number",
            get(plant_plans_routes::get_payment_order_status),
        )
        .route(
            "/api/plant-plans/orders/:order_number",
            get(plant_plans_routes::get_payment_order_status),
        )
        // Cashfree PG sandbox. Disabled by default; credentials and pricing not deployed.
        // No real payment, entitlement or invoice ledger can be posted by these handlers.
        .route(
            "/api/payments/cashfree/sandbox/checkout",
            post(cashfree_sandbox::checkout),
        )
        .route(
            "/api/payments/cashfree/sandbox/webhook",
            post(cashfree_sandbox::webhook),
        )
        .route(
            "/api/payments/cashfree/rmc-prepaid/webhook",
            post(cashfree_rmc_prepaid::webhook),
        )
        .route(
            "/api/payments/cashfree/sandbox/orders/:id",
            get(cashfree_sandbox::order_status),
        )
        .route(
            "/api/payments/cashfree/sandbox/orders/:id/refund-proposals",
            post(cashfree_sandbox::propose_refund),
        )
        // --- Maps & Location Intelligence ---
        .route("/api/maps/status", get(maps_routes::get_maps_status))
        .route(
            "/api/maps/place/:place_id",
            get(maps_routes::get_place_details),
        )
        .route(
            "/api/maps/place-details/:place_id",
            get(maps_routes::get_place_details),
        )
        .route(
            "/api/maps/autocomplete",
            get(maps_routes::autocomplete_places),
        )
        .route("/api/maps/geocode", get(maps_routes::geocode_address))
        .route("/api/maps/route", get(maps_routes::calculate_route))
        // --- Conversational Assistant & Support Cases ---
        .route(
            "/api/assistant/orders/prepare",
            post(assistant_routes::prepare_order_intent),
        )
        .route(
            "/api/assistant/orders/intent",
            post(assistant_routes::prepare_order_intent),
        )
        .route(
            "/api/assistant/orders/confirm",
            post(assistant_routes::confirm_order_intent),
        )
        .route(
            "/api/assistant/support",
            post(assistant_routes::create_support_case),
        )
        .route(
            "/api/assistant/support/cases",
            get(assistant_routes::list_support_cases).post(assistant_routes::create_support_case),
        )
        .route(
            "/api/assistant/support/cases/:case_id",
            get(assistant_routes::get_support_case_details),
        )
        .route(
            "/api/assistant/support/cases/:case_id/reply",
            post(assistant_routes::add_case_reply),
        )
        .route(
            "/api/assistant/support/cases/:case_id/replies",
            post(assistant_routes::add_case_reply),
        )
        .route(
            "/api/assistant/support/cases/:case_id/status",
            patch(assistant_routes::update_case_status).post(assistant_routes::update_case_status),
        )
        .route(
            "/api/assistant/support/staff/alerts",
            get(assistant_routes::list_staff_support_alerts),
        )
        .route(
            "/api/assistant/support/staff/alerts/:alert_id/read",
            post(assistant_routes::mark_staff_support_alert_read),
        )
        .route(
            "/api/assistant/support/staff/cases",
            get(assistant_routes::list_staff_support_cases),
        )
        .route(
            "/api/assistant/support/staff/cases/:case_id",
            get(assistant_routes::get_staff_support_case),
        )
        .route(
            "/api/assistant/support/staff/cases/:case_id/replies",
            post(assistant_routes::add_staff_case_reply),
        )
        .route(
            "/api/assistant/support/staff/cases/:case_id/status",
            patch(assistant_routes::update_case_status).post(assistant_routes::update_case_status),
        )
        // --- Files & Storage ---
        .route(
            "/api/upload",
            post(storage_routes::upload_file).layer(DefaultBodyLimit::max(3 * 1024 * 1024)),
        )
        .route("/api/files/*path", get(storage_routes::get_file))
        // --- Workforce, Attendance, Shifts & Field Visits ---
        .route("/api/workforce/me", get(workforce_routes::get_workforce_me))
        .route("/api/workforce/punch-in", post(workforce_routes::punch_in))
        .route(
            "/api/workforce/punch-out",
            post(workforce_routes::punch_out),
        )
        .route(
            "/api/workforce/attendance/punch-in",
            post(workforce_routes::punch_in),
        )
        .route(
            "/api/workforce/attendance/punch-out",
            post(workforce_routes::punch_out),
        )
        .route("/api/workforce/leave", post(workforce_routes::apply_leave))
        .route("/api/workforce/leaves", post(workforce_routes::apply_leave))
        .route(
            "/api/workforce/visits",
            post(workforce_routes::create_client_visit),
        )
        .route(
            "/api/workforce/visits/:visit_id/start",
            post(workforce_routes::start_client_visit),
        )
        .route(
            "/api/workforce/visits/:visit_id/complete",
            post(workforce_routes::complete_client_visit),
        )
        .route(
            "/api/workforce/expenses",
            post(workforce_routes::submit_expense_claim),
        )
        .route(
            "/api/workforce/expenses/accountant",
            get(workforce_routes::list_accountant_expenses),
        )
        .route(
            "/api/workforce/accountant/expenses",
            get(workforce_routes::list_accountant_expenses),
        )
        .route(
            "/api/workforce/expenses/:claim_id/accountant-decision",
            post(workforce_routes::accountant_expense_decision),
        )
        .route(
            "/api/workforce/accountant/expenses/:claim_id/decision",
            post(workforce_routes::accountant_expense_decision),
        )
        .route(
            "/api/workforce/owner-control",
            get(workforce_routes::get_owner_control),
        )
        .route(
            "/api/workforce/owner/control",
            get(workforce_routes::get_owner_control),
        )
        .route(
            "/api/workforce/leaves/:leave_id/decision",
            post(workforce_routes::owner_leave_decision),
        )
        .route(
            "/api/workforce/expenses/:claim_id/owner-decision",
            post(workforce_routes::owner_expense_decision),
        )
        .route(
            "/api/workforce/owner/:kind/:id/decision",
            post(workforce_routes::owner_unified_decision),
        )
        .route("/api/workforce/roster", get(workforce_routes::get_roster))
        .route(
            "/api/workforce/attendance/mark",
            post(workforce_routes::mark_attendance),
        )
        // --- Workforce Roster Screen Endpoints ---
        .route(
            "/api/workforce-roster/me",
            get(workforce_routes::get_my_roster_me),
        )
        .route(
            "/api/workforce-roster/overview/:date_key",
            get(workforce_routes::get_roster_overview),
        )
        .route(
            "/api/workforce-roster/plants/:plant_id/attendance-config",
            put(workforce_routes::update_attendance_config),
        )
        .route(
            "/api/workforce-roster/plants/:plant_id/shifts",
            post(workforce_routes::create_shift),
        )
        .route(
            "/api/workforce-roster/plants/:plant_id/roster/:date_key/:user_id",
            put(workforce_routes::assign_roster_schedule)
                .post(workforce_routes::assign_roster_schedule),
        )
        .route(
            "/api/workforce/plants/:plant_id/shifts",
            post(workforce_routes::create_shift),
        )
        .route(
            "/api/workforce/plants/:plant_id/roster/:date_key/:user_id",
            put(workforce_routes::assign_roster_schedule)
                .post(workforce_routes::assign_roster_schedule),
        )
        // --- Workforce Reports & Payroll Operations ---
        .route(
            "/api/workforce-reports/monthly",
            get(workforce_reports::monthly_summary),
        )
        .route(
            "/api/workforce-reports/monthly/:month",
            get(workforce_reports::monthly_workforce_report),
        )
        .route(
            "/api/workforce-reports/plants/:plant_id/payroll/:month/:user_id/draft",
            put(workforce_reports::save_payroll_draft).post(workforce_reports::save_payroll_draft),
        )
        .route(
            "/api/workforce-reports/plants/:plant_id/payroll/:month/:user_id/owner-decision",
            post(workforce_reports::owner_payroll_decision),
        )
        .route(
            "/api/workforce-reports/plants/:plant_id/payroll/:month/:user_id/mark-paid",
            post(workforce_reports::mark_payroll_paid),
        )
        // --- Payroll & HR ---
        .route("/api/hr/employees", get(hr_routes::list_employees))
        .route(
            "/api/hr/plants/:plant_id/employees/:user_id",
            get(hr_routes::get_employee_hr_profile),
        )
        .route(
            "/api/hr/plants/:plant_id/employees/:user_id/profile",
            put(hr_routes::update_employee_profile).post(hr_routes::update_employee_profile),
        )
        .route(
            "/api/hr/plants/:plant_id/employees/:user_id/salary",
            put(hr_routes::update_employee_salary).post(hr_routes::update_employee_salary),
        )
        .route(
            "/api/hr/plants/:plant_id/employees/:user_id/salary-suggestion/:month",
            get(hr_routes::get_salary_suggestion),
        )
        .route(
            "/api/payroll-periods/:month",
            get(payroll_routes::get_payroll_period_summary),
        )
        .route(
            "/api/payroll-periods/:plant_id/:month/close",
            post(payroll_routes::close_payroll_period),
        )
        .route(
            "/api/payroll-periods/plants/:plant_id/:month/close",
            post(payroll_routes::close_payroll_period),
        )
        .route(
            "/api/payroll-periods/:plant_id/:month/reopen",
            post(payroll_routes::reopen_payroll_period),
        )
        .route(
            "/api/payroll-periods/plants/:plant_id/:month/reopen",
            post(payroll_routes::reopen_payroll_period),
        )
        .route(
            "/api/payroll-periods/:plant_id/:month/payslips",
            get(payroll_routes::list_period_payslips),
        )
        .route(
            "/api/payroll-periods/plants/:plant_id/:month/payslips",
            get(payroll_routes::list_period_payslips),
        )
        .route(
            "/api/payroll-periods/:plant_id/:month/export",
            get(payroll_routes::export_payroll_csv),
        )
        .route(
            "/api/payroll-periods/plants/:plant_id/:month/export",
            get(payroll_routes::export_payroll_csv),
        )
        .route(
            "/api/payroll-periods/:month/my-payslip",
            get(payroll_routes::get_my_payslip),
        )
        .route(
            "/api/payroll-periods/me/:month",
            get(payroll_routes::get_my_payslip),
        )
        // --- Control Center & Admin ---
        .route(
            "/api/admin/auth/login",
            post(crate::auth::control_center::verify_email_otp),
        )
        .route(
            "/api/admin/portal/overview",
            get(admin_routes::portal_overview),
        )
        .route(
            "/api/admin/portal/summary",
            get(control_center_routes::get_portal_summary),
        )
        .route(
            "/api/control-center/ai-command",
            post(control_center_routes::run_ai_command),
        )
        .route(
            "/api/control-center/capabilities",
            get(control_center_routes::get_capabilities),
        )
        .route(
            "/api/control-center/reviewer-access",
            get(control_center_routes::get_reviewer_access)
                .post(control_center_routes::set_reviewer_access),
        )
        .route(
            "/api/control-center/admin-access",
            get(control_center_routes::list_admin_access)
                .post(control_center_routes::update_admin_access),
        )
        .route(
            "/api/control-center/authority-access",
            get(authority_governance::list).post(authority_governance::upsert),
        )
        .route(
            "/api/control-center/customers/:customer_id/kyc/:decision",
            post(control_center_routes::central_kyc_decision),
        )
        .route(
            "/api/control-center/unowned-plants",
            get(control_center_routes::list_unowned_plants),
        )
        .route(
            "/api/control-center/assign-plant-owner",
            post(control_center_routes::assign_plant_owner),
        )
        .route(
            "/api/control-center/step-up",
            post(control_center_routes::admin_step_up),
        )
        .route(
            "/api/control-center/logout-all",
            post(control_center_routes::admin_logout_all),
        )
        .route(
            "/api/control-center/summary",
            get(control_center_routes::get_portal_summary),
        )
        // --- Native Rust automation (no external automation engine) ---
        .route(
            "/api/control-center/automation/templates",
            get(native_automation_routes::admin_templates),
        )
        .route(
            "/api/control-center/automation/templates/:template_key/policy",
            post(native_automation_routes::set_template_policy),
        )
        .route(
            "/api/control-center/automation/templates/:template_key/conditions",
            put(native_automation_routes::admin_set_conditions),
        )
        .route(
            "/api/control-center/automation/templates/:template_key/revisions",
            get(native_automation_routes::admin_revisions),
        )
        .route(
            "/api/control-center/automation/jobs",
            get(native_automation_routes::admin_jobs),
        )
        .route(
            "/api/control-center/automation/health",
            get(native_automation_routes::admin_health),
        )
        .route(
            "/api/control-center/automation/jobs/:job_id/requeue",
            post(native_automation_routes::admin_requeue_dead_letter),
        )
        .route(
            "/api/owner/plants/:plant_id/automation/tasks",
            get(native_automation_routes::owner_tasks),
        )
        .route(
            "/api/owner/plants/:plant_id/automation/history",
            get(native_automation_routes::owner_history),
        )
        .route(
            "/api/owner/plants/:plant_id/automation/domain-tasks/:task_id/acknowledge",
            post(native_automation_routes::owner_acknowledge_domain_task),
        )
        .route(
            "/api/owner/plants/:plant_id/automation/domain-tasks/:task_id/events",
            get(native_automation_routes::owner_task_events),
        )
        .route(
            "/api/owner/plants/:plant_id/automation/rules",
            get(native_automation_routes::owner_rules),
        )
        .route(
            "/api/owner/plants/:plant_id/automation/rules/:template_key",
            put(native_automation_routes::set_owner_rule),
        )
        // --- Order Status Automation Queue & Worker Endpoints ---
        .route(
            "/api/automation/events/claim",
            post(automation_routes::claim_events),
        )
        .route(
            "/api/automation/worker-health",
            get(automation_routes::get_worker_health),
        )
        .route(
            "/api/automation/events/:event_id/ack",
            post(automation_routes::ack_event),
        )
        .route(
            "/api/automation/events/:event_id/fail",
            post(automation_routes::fail_event),
        )
        .route(
            "/api/automation/events/:event_id/deliver",
            post(automation_routes::deliver_event),
        )
        .route(
            "/api/automation/provider-callback",
            post(automation_routes::provider_callback),
        )
        .route(
            "/api/resend/plant-owner-welcome/webhook",
            post(crate::services::welcome_email_receipts::receive)
                .layer(DefaultBodyLimit::max(64 * 1024)),
        )
        // --- Transactional WhatsApp: never reuse OTP / marketing templates ---
        .route(
            "/api/public/trip-share/:load_id/:signature",
            get(dispatch_whatsapp::public_trip),
        )
        // Preserve the callback URL already configured in Meta. Both paths
        // use the same authenticated GET challenge and HMAC-signed POST handler;
        // a separate callback cannot be assumed safe for existing OTP traffic.
        .route(
            "/api/meta/whatsapp/webhook",
            get(dispatch_whatsapp::verify_meta_webhook)
                .post(dispatch_whatsapp::receive_meta_webhook),
        )
        .route(
            "/api/meta/dispatch-webhook",
            get(dispatch_whatsapp::verify_meta_webhook)
                .post(dispatch_whatsapp::receive_meta_webhook),
        )
        .route(
            "/api/customer/orders/:order_id/dispatch-whatsapp-consent",
            get(dispatch_whatsapp::get_customer_consent).post(dispatch_whatsapp::customer_consent),
        )
        .route(
            "/api/staff/orders/:order_id/dispatch-whatsapp-contact",
            post(dispatch_whatsapp::staff_record_contact),
        )
        .route(
            "/api/owner/plants/:plant_id/dispatch-whatsapp",
            get(dispatch_whatsapp::get_owner_preference)
                .put(dispatch_whatsapp::set_owner_preference),
        )
        .route(
            "/api/loads/:load_id/dispatch-whatsapp-status",
            get(dispatch_whatsapp::load_status),
        )
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::auth::limits::guard,
        ))
        .layer(axum::middleware::from_fn(private_response_cache))
        .with_state(state)
}

// API data may contain identities, location, payment details or bearer links.
// Static assets and website caching are configured independently at the origin.
async fn private_response_cache(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let api = req.uri().path().starts_with("/api/");
    let mut response = next.run(req).await;
    if api {
        response.headers_mut().insert(
            axum::http::header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-store"),
        );
    }
    response
}
