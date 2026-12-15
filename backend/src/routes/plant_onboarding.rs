use crate::{
    auth::control_center::WebAdmin, auth::password::hash_password, error::AppError, state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct PlacesQuery {
    pub q: String,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct PlantOnboardingBody {
    pub owner_name: String,
    pub email: String,
    pub mobile: String,
    pub plant_name: String,
    pub address: String,
    pub lat: f64,
    pub lng: f64,
    pub city: Option<String>,
    pub state: Option<String>,
    pub google_place_id: Option<String>,
    #[serde(default)]
    pub welcome_whatsapp: bool,
}

#[derive(Debug, Deserialize)]
pub struct RejectListingBody {
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ApproveListingBody {
    pub city: String,
    pub state: String,
    pub pincode: String,
    pub plant_code: Option<String>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct PlantListingRequest {
    pub id: Uuid,
    pub request_number: String,
    pub source: String,
    pub google_place_id: Option<String>,
    pub name: String,
    pub address: String,
    pub city: Option<String>,
    pub state: Option<String>,
    pub lat: f64,
    pub lng: f64,
    pub contact_phone: Option<String>,
    pub status: String,
    pub requested_role: Option<String>,
    pub claim_requested: bool,
    pub applicant_owner_name: Option<String>,
    pub applicant_email: Option<String>,
    pub applicant_mobile: Option<String>,
    pub plant_id: Option<Uuid>,
    pub reject_reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, sqlx::FromRow)]
struct ApprovalSource {
    request_number: String,
    source: String,
    google_place_id: Option<String>,
    name: String,
    address: String,
    lat: f64,
    lng: f64,
    applicant_owner_name: Option<String>,
    applicant_email: Option<String>,
    applicant_mobile: Option<String>,
    status: String,
}

pub(crate) fn normalized_email(raw: &str) -> Result<String, AppError> {
    let email = raw.trim().to_ascii_lowercase();
    let Some((local, domain)) = email.split_once('@') else {
        return Err(AppError::BadRequest(
            "Enter a valid email address".to_string(),
        ));
    };
    if email.len() > 254
        || local.is_empty()
        || domain.is_empty()
        || !domain.contains('.')
        || domain.split('.').any(|label| {
            label.is_empty()
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
        || email.matches('@').count() != 1
        || !email.is_ascii()
        || email
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(AppError::BadRequest(
            "Enter a valid email address".to_string(),
        ));
    }
    Ok(email)
}

fn normalized_mobile(raw: &str) -> Result<String, AppError> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let phone = if digits.len() == 10 {
        format!("91{digits}")
    } else {
        digits
    };
    if !(10..=15).contains(&phone.len()) {
        return Err(AppError::BadRequest(
            "Enter a valid mobile number".to_string(),
        ));
    }
    Ok(phone)
}

fn bounded_text(value: &str, min: usize, max: usize, label: &str) -> Result<String, AppError> {
    let value = value.trim();
    if value.chars().count() < min || value.chars().count() > max {
        return Err(AppError::BadRequest(format!(
            "{label} must be between {min} and {max} characters"
        )));
    }
    Ok(value.to_string())
}

pub async fn search_places(
    State(state): State<AppState>,
    Query(query): Query<PlacesQuery>,
) -> Result<impl IntoResponse, AppError> {
    search_places_inner(&state, query, 6, None).await
}

#[derive(Debug, Deserialize)]
pub struct AcquisitionPlacesQuery {
    q: String,
    lat: Option<f64>,
    lng: Option<f64>,
    page_token: Option<String>,
}

pub async fn search_acquisition_places(
    State(state): State<AppState>,
    admin: WebAdmin,
    Query(query): Query<AcquisitionPlacesQuery>,
) -> Result<Json<Value>, AppError> {
    admin.require("plant.view")?;
    admin.require("user.view")?;
    if query.page_token.as_ref().is_some_and(|token| {
        token.is_empty() || token.len() > 4096 || token.chars().any(char::is_control)
    }) {
        return Err(AppError::BadRequest("Invalid Places page token".into()));
    }
    if !super::discovery::allow_google_search(admin.user_id) {
        return Err(AppError::RateLimited(
            "Google nearby search limit reached. Try again shortly.".into(),
        ));
    }
    search_places_inner(
        &state,
        PlacesQuery {
            q: query.q,
            lat: query.lat,
            lng: query.lng,
        },
        20,
        query.page_token.as_deref(),
    )
    .await
}

async fn search_places_inner(
    state: &AppState,
    query: PlacesQuery,
    page_size: u32,
    page_token: Option<&str>,
) -> Result<Json<Value>, AppError> {
    let q = bounded_text(&query.q, 3, 120, "Search query")?;
    let Some(key) = state.config.google_places_api_key.as_deref() else {
        return Ok(Json(json!({"configured": false, "places": []})));
    };
    if query.lat.is_some() != query.lng.is_some() {
        return Err(AppError::BadRequest(
            "Latitude and longitude must be supplied together".to_string(),
        ));
    }

    let mut request_body = json!({
        "textQuery": q,
        "pageSize": page_size,
        "languageCode": "en",
        "regionCode": "IN"
    });
    if let (Some(lat), Some(lng)) = (query.lat, query.lng) {
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lng) {
            return Err(AppError::BadRequest("Invalid coordinates".to_string()));
        }
        request_body["locationBias"] = json!({
            "circle": {
                "center": {"latitude": lat, "longitude": lng},
                "radius": 50000.0
            }
        });
    }

    if let Some(token) = page_token {
        request_body["pageToken"] = json!(token);
    }
    let fields = if page_size == 20 {
        "places.id,places.displayName,places.formattedAddress,places.location,places.googleMapsUri,places.businessStatus,nextPageToken"
    } else {
        "places.id,places.displayName,places.formattedAddress,places.location,places.googleMapsUri,places.businessStatus"
    };

    let response = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|_| AppError::InternalError("Places client initialization failed".to_string()))?
        .post("https://places.googleapis.com/v1/places:searchText")
        .header("X-Goog-Api-Key", key)
        .header("X-Goog-FieldMask", fields)
        .json(&request_body)
        .send()
        .await
        .map_err(|_| {
            AppError::InternalError("Location search is temporarily unavailable".to_string())
        })?;

    if !response.status().is_success() {
        return Err(AppError::InternalError(
            "Location search is temporarily unavailable".to_string(),
        ));
    }

    let payload: Value = response
        .json()
        .await
        .map_err(|_| AppError::InternalError("Invalid location search response".to_string()))?;
    let places = payload["places"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|place| {
            let id = place["id"].as_str()?;
            let name = place["displayName"]["text"].as_str().unwrap_or_default();
            let address = place["formattedAddress"].as_str().unwrap_or_default();
            let location = &place["location"];
            Some(json!({
                // Keep both names during migration: the Expo form's PlaceResult
                // contract uses place_id while persistence uses google_place_id.
                "place_id": id,
                "google_place_id": id,
                "name": name,
                "address": address,
                "city": null,
                "taluka": null,
                "district": null,
                "state": null,
                "lat": location["latitude"],
                "lng": location["longitude"],
                "google_maps_uri": place["googleMapsUri"],
                "business_status": place["businessStatus"]
            }))
        })
        .collect::<Vec<_>>();

    let mut result = json!({"configured": true, "places": places});
    if page_size == 20 {
        result["next_page_token"] = json!(payload["nextPageToken"].as_str());
    }
    Ok(Json(result))
}

pub async fn submit_onboarding(
    State(state): State<AppState>,
    Json(payload): Json<PlantOnboardingBody>,
) -> Result<impl IntoResponse, AppError> {
    let owner_name = bounded_text(&payload.owner_name, 2, 120, "Owner name")?;
    let plant_name = bounded_text(&payload.plant_name, 2, 160, "Plant name")?;
    let address = bounded_text(&payload.address, 3, 255, "Address")?;
    if !payload.lat.is_finite()
        || !payload.lng.is_finite()
        || !(-90.0..=90.0).contains(&payload.lat)
        || !(-180.0..=180.0).contains(&payload.lng)
    {
        return Err(AppError::BadRequest(
            "Invalid plant coordinates".to_string(),
        ));
    }

    let email = normalized_email(&payload.email)?;
    let mobile = normalized_mobile(&payload.mobile)?;
    let google_place_id = payload
        .google_place_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    let existing_email: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM users WHERE LOWER(email) = $1 LIMIT 1")
            .bind(&email)
            .fetch_optional(&state.db)
            .await?;
    if existing_email.is_some() {
        return Err(AppError::Conflict(
            "This email already has a TrackMyRMC account. Use the appropriate login flow."
                .to_string(),
        ));
    }

    let existing_phone: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM users WHERE phone = $1 LIMIT 1")
            .bind(&mobile)
            .fetch_optional(&state.db)
            .await?;
    if existing_phone.is_some() {
        return Err(AppError::Conflict(
            "This mobile number already belongs to a TrackMyRMC account.".to_string(),
        ));
    }

    if let Some(place_id) = google_place_id.as_deref() {
        let registered: Option<(Uuid,)> =
            sqlx::query_as("SELECT id FROM rmc_plants WHERE google_place_id = $1 LIMIT 1")
                .bind(place_id)
                .fetch_optional(&state.db)
                .await?;
        if registered.is_some() {
            return Err(AppError::Conflict(
                "This plant is already registered in TrackMyRMC".to_string(),
            ));
        }
        let queued: Option<(Uuid,)> = sqlx::query_as(
            "SELECT id FROM plant_listing_requests
             WHERE google_place_id = $1 AND status IN ('PENDING', 'APPROVED') LIMIT 1",
        )
        .bind(place_id)
        .fetch_optional(&state.db)
        .await?;
        if queued.is_some() {
            return Err(AppError::Conflict(
                "This plant is already under TrackMyRMC review".to_string(),
            ));
        }
    }

    let city = payload
        .city
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let region = payload
        .state
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());

    let mut tx = state.db.begin().await?;
    let row: (Uuid, String) = sqlx::query_as(
        "INSERT INTO plant_listing_requests
            (source, google_place_id, name, address, city, state, lat, lng,
             contact_phone, requested_role, claim_requested, applicant_owner_name,
             applicant_email, applicant_mobile, welcome_whatsapp_opt_in_at)
         VALUES ('self_onboarding', $1, $2, $3, $4, $5, $6, $7, $8,
                 'owner', TRUE, $9, $10, $11, CASE WHEN $12 THEN NOW() END)
         RETURNING id, request_number",
    )
    .bind(&google_place_id)
    .bind(&plant_name)
    .bind(&address)
    .bind(city)
    .bind(region)
    .bind(payload.lat)
    .bind(payload.lng)
    .bind(&mobile)
    .bind(&owner_name)
    .bind(&email)
    .bind(&mobile)
    .bind(payload.welcome_whatsapp)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO audit_logs (user_id, action, resource_type, resource_id, metadata)
         VALUES (NULL, 'plant_onboarding.submit', 'plant_listing_request', $1, $2)",
    )
    .bind(row.0.to_string())
    .bind(json!({"request_number": row.1, "source": "self_onboarding", "welcome_whatsapp":payload.welcome_whatsapp}))
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO notifications (user_id, title, body, notification_type, reference_id)
         SELECT id, 'Plant onboarding request received',
                $1, 'plant_onboarding', $2
         FROM users WHERE role IN ('admin', 'central_admin') AND is_active = TRUE",
    )
    .bind(format!(
        "A new plant partner request ({}) is waiting for review.",
        row.1
    ))
    .bind(row.0.to_string())
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(Json(json!({
        "status": "PENDING",
        "request_id": row.1,
        "message": "Your TrackMyRMC onboarding request has been submitted for review."
    })))
}

pub async fn list_requests(
    State(state): State<AppState>,
    auth_user: WebAdmin,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require("plant_owners.manage")?;
    let requests = sqlx::query_as::<_, PlantListingRequest>(
        "SELECT id, request_number, source, google_place_id, name, address, city, state,
                lat, lng, contact_phone, status, requested_role, claim_requested,
                applicant_owner_name, applicant_email, applicant_mobile, plant_id,
                reject_reason, created_at, updated_at
         FROM plant_listing_requests
         WHERE status = 'PENDING'
         ORDER BY updated_at DESC
         LIMIT 500",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({"success": true, "requests": requests})))
}

pub async fn reject_listing(
    State(state): State<AppState>,
    auth_user: WebAdmin,
    Path(request_id): Path<Uuid>,
    headers: HeaderMap,
    Json(payload): Json<RejectListingBody>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require("plant_owners.manage")?;
    super::control_center_routes::require_recent_step_up(&state, &auth_user, &headers).await?;
    let reason = payload
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("Not approved by TrackMyRMC administrator");
    if reason.chars().count() > 500 {
        return Err(AppError::BadRequest(
            "Rejection reason must be 500 characters or fewer".to_string(),
        ));
    }

    let mut tx = state.db.begin().await?;
    let updated: Option<(String,)> = sqlx::query_as(
        "UPDATE plant_listing_requests
         SET status = 'REJECTED', reject_reason = $1, reviewed_by = $2,
             reviewed_at = NOW(), updated_at = NOW()
         WHERE id = $3 AND status = 'PENDING'
         RETURNING request_number",
    )
    .bind(reason)
    .bind(auth_user.user_id)
    .bind(request_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((request_number,)) = updated else {
        return Err(AppError::NotFound(
            "Pending plant listing request not found".to_string(),
        ));
    };

    sqlx::query(
        "INSERT INTO audit_logs (user_id, action, resource_type, resource_id, metadata)
         VALUES ($1, 'plant_listing.reject', 'plant_listing_request', $2, $3)",
    )
    .bind(auth_user.user_id)
    .bind(request_id.to_string())
    .bind(json!({"request_number": request_number, "reason": reason}))
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(Json(
        json!({"success": true, "status": "REJECTED", "request_number": request_number}),
    ))
}

pub async fn approve_listing(
    State(state): State<AppState>,
    auth_user: WebAdmin,
    Path(request_id): Path<Uuid>,
    headers: HeaderMap,
    Json(payload): Json<ApproveListingBody>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require("plant_owners.manage")?;
    super::control_center_routes::require_recent_step_up(&state, &auth_user, &headers).await?;
    let mut tx = state.db.begin().await?;
    let result = approve_in_tx(&auth_user, request_id, payload, &mut tx, None).await?;
    tx.commit().await?;
    Ok(result)
}

async fn approve_in_tx(
    auth_user: &WebAdmin,
    request_id: Uuid,
    payload: ApproveListingBody,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    admin_reason: Option<&str>,
) -> Result<Json<Value>, AppError> {
    let city = bounded_text(&payload.city, 2, 100, "City")?;
    let region = bounded_text(&payload.state, 2, 100, "State")?;
    let pincode = bounded_text(&payload.pincode, 4, 10, "PIN code")?;
    if !pincode
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(AppError::BadRequest("Invalid PIN code".into()));
    }
    let req: Option<ApprovalSource> = sqlx::query_as(
        "SELECT request_number, source, google_place_id, name, address, lat, lng,
                contact_phone, applicant_owner_name, applicant_email, applicant_mobile, status
         FROM plant_listing_requests WHERE id = $1 FOR UPDATE",
    )
    .bind(request_id)
    .fetch_optional(&mut **tx)
    .await?;
    let req =
        req.ok_or_else(|| AppError::NotFound("Plant listing request not found".to_string()))?;
    if req.status != "PENDING" {
        return Err(AppError::Conflict(
            "Only pending plant listings can be approved".to_string(),
        ));
    }
    if req.source != "self_onboarding" {
        return Err(AppError::BadRequest(
            "This approval path currently supports self-onboarding requests only".to_string(),
        ));
    }

    let owner_name = req.applicant_owner_name.as_deref().ok_or_else(|| {
        AppError::BadRequest("Onboarding request is missing owner name".to_string())
    })?;
    let owner_email = req.applicant_email.as_deref().ok_or_else(|| {
        AppError::BadRequest("Onboarding request is missing owner email".to_string())
    })?;
    let owner_phone = req.applicant_mobile.as_deref().ok_or_else(|| {
        AppError::BadRequest("Onboarding request is missing owner mobile".to_string())
    })?;

    if let Some(place_id) = req.google_place_id.as_deref() {
        let exists: Option<(Uuid,)> =
            sqlx::query_as("SELECT id FROM rmc_plants WHERE google_place_id = $1 LIMIT 1")
                .bind(place_id)
                .fetch_optional(&mut **tx)
                .await?;
        if exists.is_some() {
            return Err(AppError::Conflict(
                "This Google plant is already registered".to_string(),
            ));
        }
    }

    // Serialize registration with the existing staff email registration path.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(owner_email)
        .execute(&mut **tx)
        .await?;
    type OwnerIdentity = (Uuid, String, Option<String>, Option<String>, bool);
    let matches: Vec<OwnerIdentity> = sqlx::query_as(
        "SELECT id, role, phone, email, is_active FROM users
         WHERE LOWER(email) = $1 OR phone = $2
         ORDER BY id
         FOR UPDATE",
    )
    .bind(owner_email)
    .bind(owner_phone)
    .fetch_all(&mut **tx)
    .await?;
    if matches.len() > 1 {
        return Err(AppError::Conflict(
            "Owner email and mobile belong to different accounts".to_string(),
        ));
    }

    let owner_id = if let Some((id, role, phone, email, active)) = matches.first() {
        if !*active
            || !matches!(role.as_str(), "owner" | "plant_owner")
            || phone.as_deref() != Some(owner_phone)
            || email.as_deref().map(str::to_ascii_lowercase).as_deref() != Some(owner_email)
        {
            return Err(AppError::Conflict(
                "The submitted email or mobile already belongs to a different account".to_string(),
            ));
        }
        *id
    } else {
        let random_password = Uuid::new_v4().to_string();
        let hashed = hash_password(&random_password)?;
        let owner_id: Uuid = sqlx::query_scalar(
            "INSERT INTO users (phone, email, hashed_password, full_name, role)
             VALUES ($1, $2, $3, $4, 'owner')
             RETURNING id",
        )
        .bind(owner_phone)
        .bind(owner_email)
        .bind(&hashed)
        .bind(owner_name)
        .fetch_one(&mut **tx)
        .await?;
        sqlx::query(
            "INSERT INTO user_profiles (user_id, business_name, kyc_status)
             VALUES ($1, $2, 'unverified')",
        )
        .bind(owner_id)
        .bind(&req.name)
        .execute(&mut **tx)
        .await?;
        owner_id
    };

    let plant_code = payload
        .plant_code
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(&req.request_number);
    if plant_code.len() > 50 {
        return Err(AppError::BadRequest(
            "Plant code must be 50 characters or fewer".to_string(),
        ));
    }

    let plant_id: Uuid = sqlx::query_scalar(
        "INSERT INTO rmc_plants
            (owner_id, name, code, latitude, longitude, address_line, city, state,
             pincode, contact_phone, contact_email, google_place_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
         RETURNING id",
    )
    .bind(owner_id)
    .bind(&req.name)
    .bind(plant_code)
    .bind(req.lat)
    .bind(req.lng)
    .bind(&req.address)
    .bind(&city)
    .bind(&region)
    .bind(&pincode)
    .bind(owner_phone)
    .bind(owner_email)
    .bind(&req.google_place_id)
    .fetch_one(&mut **tx)
    .await?;

    sqlx::query(
        "UPDATE plant_listing_requests
         SET status = 'APPROVED', plant_id = $1, reviewed_by = $2,
             reviewed_at = NOW(), updated_at = NOW()
         WHERE id = $3",
    )
    .bind(plant_id)
    .bind(auth_user.user_id)
    .bind(request_id)
    .execute(&mut **tx)
    .await?;

    // Admin-assisted onboarding never silently enables direct orders or awards
    // the separate TMRMC Verified trust status.
    if let Some(why) = admin_reason {
        sqlx::query(
            "INSERT INTO plant_admin_controls(plant_id,order_intake_mode,changed_by,change_reason)
            VALUES($1,'RFQ_ONLY',$2,$3)",
        )
        .bind(plant_id)
        .bind(auth_user.user_id)
        .bind(why)
        .execute(&mut **tx)
        .await?;
    }

    // Reconcile customer quotation interests linked by the permanent Place ID.
    // This runs in the same transaction as approval, never before verification.
    if let Some(place_id) = req.google_place_id.as_deref() {
        sqlx::query(
            "UPDATE google_plant_quote_interests
             SET status='MATCHED', matched_plant_id=$1, updated_at=NOW()
             WHERE google_place_id=$2 AND status='PENDING_PARTNER'",
        )
        .bind(plant_id)
        .bind(place_id)
        .execute(&mut **tx)
        .await?;
        // Match rich customer-submitted leads, but require customer reconfirmation
        // before any personal details are disclosed to the newly onboarded supplier.
        sqlx::query(
            "WITH matched AS (
                UPDATE rmc_rfq_leads SET plant_id=$1, status='MATCHED_RECONFIRMATION_REQUIRED',updated_at=NOW()
                WHERE google_place_id=$2 AND status='PENDING_SUPPLIER' AND expires_at>NOW()
                RETURNING id,customer_id
             )
             INSERT INTO notifications(user_id,title,body,notification_type,reference_id)
             SELECT customer_id,'RMC supplier joined TrackMyRMC',
                    'Your selected supplier is now registered. Confirm your quotation request to share your details.',
                    'rmc_rfq_match',id::text FROM matched"
        )
        .bind(plant_id).bind(place_id).execute(&mut **tx).await?;
    }

    sqlx::query(
        "INSERT INTO audit_logs (user_id, action, resource_type, resource_id, metadata)
         VALUES ($1, 'plant_listing.approve', 'plant_listing_request', $2, $3)",
    )
    .bind(auth_user.user_id)
    .bind(request_id.to_string())
    .bind(json!({"request_number": req.request_number, "plant_id": plant_id, "owner_id": owner_id,
        "admin_assisted": admin_reason.is_some(), "reason": admin_reason,
        "location_source": if req.google_place_id.is_some() { "google_place" } else { "manual_address" }}))
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT INTO notifications (user_id, title, body, notification_type, reference_id)
         VALUES ($1, 'Plant Owner access enabled', $2, 'plant_onboarding', $3)",
    )
    .bind(owner_id)
    .bind(format!(
        "Your plant {} was approved. Sign in using email OTP to continue setup.",
        req.name
    ))
    .bind(plant_id.to_string())
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT INTO plant_owner_welcome_deliveries(request_id,owner_id,channel)
         SELECT id,$2,'email' FROM plant_listing_requests WHERE id=$1
         UNION ALL
         SELECT id,$2,'whatsapp' FROM plant_listing_requests
         WHERE id=$1 AND welcome_whatsapp_opt_in_at IS NOT NULL
         ON CONFLICT(request_id,channel) DO NOTHING",
    )
    .bind(request_id)
    .bind(owner_id)
    .execute(&mut **tx)
    .await?;

    Ok(Json(json!({
        "success": true,
        "status": "APPROVED",
        "request_number": req.request_number,
        "plant_id": plant_id,
        "owner_id": owner_id
    })))
}

// Only fixed Google origins are accepted. Never follow an arbitrary redirect or
// forward the Places API key to a URL supplied by a browser.
fn checked_maps_url(raw: &str) -> Result<reqwest::Url, AppError> {
    let url = reqwest::Url::parse(raw.trim())
        .map_err(|_| AppError::BadRequest("Paste a valid Google Maps link".into()))?;
    let host = url.host_str().unwrap_or_default();
    if raw.len() > 2048
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || !matches!(
            host,
            "maps.app.goo.gl"
                | "goo.gl"
                | "www.google.com"
                | "google.com"
                | "maps.google.com"
                | "www.google.co.in"
                | "google.co.in"
                | "maps.google.co.in"
        )
        || (host == "goo.gl" && !url.path().starts_with("/maps/"))
        || (!matches!(
            host,
            "maps.app.goo.gl" | "goo.gl" | "maps.google.com" | "maps.google.co.in"
        ) && !(url.path() == "/maps" || url.path().starts_with("/maps/")))
    {
        return Err(AppError::BadRequest(
            "Only HTTPS Google Maps links are accepted".into(),
        ));
    }
    Ok(url)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapLinkBody {
    pub link: String,
}

pub(crate) fn checked_place_id(raw: &str) -> Result<&str, AppError> {
    if !(3..=100).contains(&raw.len())
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(AppError::BadRequest("Invalid Google Place ID".into()));
    }
    Ok(raw)
}

pub(crate) async fn google_place_details(state: &AppState, id: &str) -> Result<Value, AppError> {
    let id = checked_place_id(id)?;
    let key = state
        .config
        .google_places_api_key
        .as_deref()
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| AppError::BadRequest("Google Places is not configured".into()))?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|_| AppError::InternalError("Location client unavailable".into()))?;
    let response = client.get(format!("https://places.googleapis.com/v1/places/{id}"))
        .header("X-Goog-Api-Key", key)
        .header("X-Goog-FieldMask", "id,displayName,formattedAddress,location,businessStatus,addressComponents,googleMapsUri")
        .send().await.map_err(|_| AppError::InternalError("Google Place lookup unavailable".into()))?;
    if !response.status().is_success() {
        return Err(AppError::BadRequest(
            "Google could not confirm this Place ID".into(),
        ));
    }
    let value: Value = response
        .json()
        .await
        .map_err(|_| AppError::InternalError("Invalid Google Place response".into()))?;
    if value["id"].as_str() != Some(id) {
        return Err(AppError::BadRequest(
            "Google Place identity mismatch".into(),
        ));
    }
    Ok(value)
}

fn address_part(value: &Value, kind: &str) -> Option<String> {
    value["addressComponents"]
        .as_array()?
        .iter()
        .find(|part| {
            part["types"]
                .as_array()
                .is_some_and(|types| types.iter().any(|t| t.as_str() == Some(kind)))
        })
        .and_then(|part| part["longText"].as_str())
        .map(str::to_string)
}

pub async fn resolve_admin_map(
    State(state): State<AppState>,
    admin: WebAdmin,
    Json(body): Json<MapLinkBody>,
) -> Result<Json<Value>, AppError> {
    admin.require("plant.view")?;
    admin.require("user.view")?;
    if !super::discovery::allow_search(admin.user_id) {
        return Err(AppError::RateLimited(
            "Please wait before searching again".into(),
        ));
    }
    let mut url = checked_maps_url(&body.link)?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|_| AppError::InternalError("Location client unavailable".into()))?;
    for _ in 0..3 {
        if !matches!(url.host_str(), Some("maps.app.goo.gl" | "goo.gl")) {
            break;
        }
        let response =
            client.get(url.clone()).send().await.map_err(|_| {
                AppError::BadRequest("Maps short link could not be expanded".into())
            })?;
        if !response.status().is_redirection() {
            return Err(AppError::BadRequest(
                "Open the Maps link and paste its expanded address".into(),
            ));
        }
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| AppError::BadRequest("Maps redirect has no location".into()))?;
        let next = url
            .join(location)
            .map_err(|_| AppError::BadRequest("Invalid Maps redirect".into()))?;
        url = checked_maps_url(next.as_str())?;
    }
    if matches!(url.host_str(), Some("maps.app.goo.gl" | "goo.gl")) {
        return Err(AppError::BadRequest(
            "Maps short link exceeded the redirect limit".into(),
        ));
    }
    let params: std::collections::HashMap<String, String> =
        url.query_pairs().into_owned().collect();
    if let Some(id) = params
        .get("query_place_id")
        .or_else(|| params.get("place_id"))
    {
        let v = google_place_details(&state, id).await?;
        return Ok(Json(json!({"place": {
            "place_id": v["id"], "name": v["displayName"]["text"], "address": v["formattedAddress"],
            "city": address_part(&v,"locality").or_else(|| address_part(&v,"administrative_area_level_3")),
            "state": address_part(&v,"administrative_area_level_1"),
            "pincode": address_part(&v,"postal_code"),
            "lat": v["location"]["latitude"], "lng": v["location"]["longitude"]
        }})));
    }
    // A long link with a name or map pin is a search hint, not proof of identity.
    // Decode a path segment using URL's query decoding, preserving encoded plus signs.
    let path_query = url
        .path()
        .split("/place/")
        .nth(1)
        .and_then(|p| p.split('/').next())
        .and_then(|p| reqwest::Url::parse(&format!("https://www.google.com/maps?q={p}")).ok())
        .and_then(|u| {
            u.query_pairs()
                .find(|(k, _)| k == "q")
                .map(|(_, v)| v.into_owned())
        });
    let query = params
        .get("query")
        .or_else(|| params.get("q"))
        .cloned()
        .or(path_query);
    let coordinates = query
        .as_deref()
        .and_then(parse_map_coordinates)
        .or_else(|| {
            url.path()
                .split("/@")
                .nth(1)
                .and_then(|s| s.split('/').next())
                .and_then(parse_map_coordinates)
        });
    if let Some(q) = query {
        if let Some((lat, lng)) = parse_map_coordinates(&q) {
            return Ok(Json(json!({"pin":{"lat":lat,"lng":lng}})));
        }
        let query = bounded_text(&q, 3, 120, "Plant search")?;
        return Ok(Json(json!({"query":query})));
    }
    if let Some((lat, lng)) = coordinates {
        // An @ coordinate may be the map camera centre, so require explicit admin confirmation.
        return Ok(Json(json!({"pin":{"lat":lat,"lng":lng}})));
    }
    Err(AppError::BadRequest(
        "This link has no plant name, Place ID or coordinates; enter plant address".into(),
    ))
}

fn parse_map_coordinates(value: &str) -> Option<(f64, f64)> {
    let mut parts = value.split(',');
    let lat: f64 = parts.next()?.trim().parse().ok()?;
    let lng: f64 = parts.next()?.trim().parse().ok()?;
    if !(-90.0..=90.0).contains(&lat)
        || !(-180.0..=180.0).contains(&lng)
        || (lat == 0.0 && lng == 0.0)
    {
        return None;
    }
    Some((lat, lng))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminOnboarding {
    pub place_id: Option<String>,
    pub plant_name: Option<String>,
    pub address: Option<String>,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    pub confirm_location: Option<bool>,
    pub owner_name: String,
    pub email: String,
    pub mobile: String,
    pub city: String,
    pub state: String,
    pub pincode: String,
    pub reason: String,
    #[serde(default)]
    pub welcome_whatsapp: bool,
}

pub async fn admin_onboard(
    State(state): State<AppState>,
    admin: WebAdmin,
    headers: HeaderMap,
    Json(body): Json<AdminOnboarding>,
) -> Result<Json<Value>, AppError> {
    admin.require("plant.view")?;
    admin.require("user.view")?;
    admin.require("plant_owners.manage")?;
    super::control_center_routes::require_recent_step_up(&state, &admin, &headers).await?;
    let mut tx = state.db.begin().await?;
    let result = admin_onboard_in_tx(&state, &admin, &headers, body, &mut tx).await?;
    tx.commit().await?;
    Ok(result)
}

pub(crate) async fn admin_onboard_in_tx(
    state: &AppState,
    admin: &WebAdmin,
    headers: &HeaderMap,
    body: AdminOnboarding,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<Json<Value>, AppError> {
    let why = bounded_text(&body.reason, 10, 500, "Audit reason")?;
    let name = bounded_text(&body.owner_name, 2, 120, "Owner name")?;
    let email = normalized_email(&body.email)?;
    let mobile = normalized_mobile(&body.mobile)?;
    let id = body.place_id.as_deref().map(checked_place_id).transpose()?;
    let (plant_name, address, lat, lng) = if let Some(id) = id {
        if body.plant_name.is_some()
            || body.address.is_some()
            || body.lat.is_some()
            || body.lng.is_some()
        {
            return Err(AppError::BadRequest(
                "Choose Google listing or manual location, not both".into(),
            ));
        }
        // Refetch authoritative location at commit time; never trust client coordinates for a Google listing.
        let place = google_place_details(state, id).await?;
        if place["businessStatus"].as_str() == Some("CLOSED_PERMANENTLY") {
            return Err(AppError::Conflict(
                "Google lists this business as permanently closed".into(),
            ));
        }
        (
            bounded_text(
                place["displayName"]["text"].as_str().unwrap_or_default(),
                2,
                160,
                "Plant name",
            )?,
            bounded_text(
                place["formattedAddress"].as_str().unwrap_or_default(),
                3,
                255,
                "Plant address",
            )?,
            place["location"]["latitude"]
                .as_f64()
                .filter(|v| (-90.0..=90.0).contains(v))
                .ok_or_else(|| {
                    AppError::BadRequest("Google did not provide valid latitude".into())
                })?,
            place["location"]["longitude"]
                .as_f64()
                .filter(|v| (-180.0..=180.0).contains(v))
                .ok_or_else(|| {
                    AppError::BadRequest("Google did not provide valid longitude".into())
                })?,
        )
    } else {
        if body.confirm_location != Some(true) {
            return Err(AppError::BadRequest(
                "Confirm the exact plant location before registration".into(),
            ));
        }
        let lat = body
            .lat
            .filter(|v| v.is_finite() && (-90.0..=90.0).contains(v))
            .ok_or_else(|| AppError::BadRequest("Confirm valid plant latitude".into()))?;
        let lng = body
            .lng
            .filter(|v| v.is_finite() && (-180.0..=180.0).contains(v))
            .ok_or_else(|| AppError::BadRequest("Confirm valid plant longitude".into()))?;
        if lat == 0.0 && lng == 0.0 {
            return Err(AppError::BadRequest(
                "Confirm the actual plant location, not the default map origin".into(),
            ));
        }
        (
            bounded_text(
                body.plant_name.as_deref().unwrap_or_default(),
                2,
                160,
                "Plant name",
            )?,
            bounded_text(
                body.address.as_deref().unwrap_or_default(),
                3,
                255,
                "Plant address",
            )?,
            lat,
            lng,
        )
    };
    let city = bounded_text(&body.city, 2, 100, "City")?;
    let region = bounded_text(&body.state, 2, 100, "State")?;
    super::control_center_routes::require_recent_step_up_using(&mut **tx, admin, headers).await?;
    // Serialize admin-created records with the same normalized plant name.
    // A nearby same-name or exact same-address record needs manual review rather than a duplicate.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended(lower(btrim($1)), 741))")
        .bind(&plant_name)
        .execute(&mut **tx)
        .await?;
    let existing: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM rmc_plants
        WHERE google_place_id=$1 OR (lower(btrim(name))=lower(btrim($2))
          AND (lower(btrim(address_line))=lower(btrim($3))
            OR (abs(latitude-$4)<0.001 AND abs(longitude-$5)<0.001))))
        OR EXISTS(SELECT 1 FROM plant_listing_requests WHERE status IN ('PENDING','APPROVED')
          AND (google_place_id=$1 OR (lower(btrim(name))=lower(btrim($2))
            AND (lower(btrim(address))=lower(btrim($3))
              OR (abs(lat-$4)<0.001 AND abs(lng-$5)<0.001)))))",
    )
    .bind(id)
    .bind(&plant_name)
    .bind(&address)
    .bind(lat)
    .bind(lng)
    .fetch_one(&mut **tx)
    .await?;
    if existing {
        return Err(AppError::Conflict("Plant already registered or awaiting approval; open the existing record or approval queue".into()));
    }
    let request_id: Uuid = sqlx::query_scalar(
        "INSERT INTO plant_listing_requests
        (source,google_place_id,name,address,city,state,lat,lng,contact_phone,requested_role,
        claim_requested,applicant_owner_name,applicant_email,applicant_mobile,requested_by,
        welcome_whatsapp_opt_in_at)
        VALUES('self_onboarding',$1,$2,$3,$4,$5,$6,$7,$8,'owner',TRUE,$9,$10,$8,$11,
        CASE WHEN $12 THEN NOW() END) RETURNING id",
    )
    .bind(id)
    .bind(&plant_name)
    .bind(&address)
    .bind(&city)
    .bind(&region)
    .bind(lat)
    .bind(lng)
    .bind(&mobile)
    .bind(&name)
    .bind(&email)
    .bind(admin.user_id)
    .bind(body.welcome_whatsapp)
    .fetch_one(&mut **tx)
    .await
    .map_err(|e| {
        if e.as_database_error()
            .is_some_and(|d| d.is_unique_violation())
        {
            AppError::Conflict(
                "Plant or owner already has a pending registration; review existing requests"
                    .into(),
            )
        } else {
            AppError::DatabaseError(e)
        }
    })?;
    approve_in_tx(
        admin,
        request_id,
        ApproveListingBody {
            city,
            state: region,
            pincode: body.pincode,
            plant_code: None,
        },
        tx,
        Some(&why),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::{
        checked_maps_url, checked_place_id, normalized_email, normalized_mobile,
        parse_map_coordinates,
    };

    #[test]
    fn map_pin_coordinates_are_bounded() {
        assert_eq!(
            parse_map_coordinates("19.02,73.12,18z"),
            Some((19.02, 73.12))
        );
        for invalid in ["NaN,73", "19,181", "0,0", "Panvel", "91,73"] {
            assert!(parse_map_coordinates(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn admin_map_resolution_rejects_non_google_and_invalid_inputs() {
        for bad in [
            "http://maps.app.goo.gl/abc",
            "https://maps.app.goo.gl.evil.example/abc",
            "https://user@maps.app.goo.gl/abc",
            "https://www.google.com/url?q=https://example.com",
            "https://goo.gl/other",
            "https://127.0.0.1/maps",
        ] {
            assert!(checked_maps_url(bad).is_err(), "{bad}");
        }
        assert!(checked_maps_url("https://maps.app.goo.gl/example").is_ok());
        assert!(checked_maps_url(
            "https://www.google.com/maps/search/?api=1&query_place_id=ChIJ_test"
        )
        .is_ok());
        assert!(checked_place_id("ChIJ_test").is_ok());
        assert!(checked_place_id("../other").is_err());
    }

    #[test]
    fn normalizes_onboarding_identifiers() {
        assert_eq!(
            normalized_email(" OWNER@Example.com ").unwrap(),
            "owner@example.com"
        );
        assert_eq!(normalized_mobile("98765 43210").unwrap(), "919876543210");
    }

    #[test]
    fn rejects_invalid_onboarding_identifiers() {
        assert!(normalized_email("owner@localhost").is_err());
        assert!(normalized_mobile("123").is_err());
    }
}
