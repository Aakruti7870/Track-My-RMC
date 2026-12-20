use crate::error::AppError;
use reqwest::Client;
use serde_json::{json, Value};
use tracing::{error, info};

#[derive(Clone, Copy)]
pub(crate) enum TemplateContract {
    ApprovedOnly,
    StaticText,
    StaticImage,
    AppInvite,
}

// Static payloads allow a fixed URL CTA, but never dynamic body/button
// variables, authentication buttons, or an unprovided media header.
fn static_template_contract(item: &Value, image: bool) -> bool {
    let Some(components) = item["components"].as_array() else {
        return false;
    };
    let mut body_seen = false;
    let mut header_seen = false;
    let mut image_seen = false;
    let mut footer_seen = false;
    let mut buttons_seen = false;
    let fixed_text = |value: &Value| {
        value.as_str().is_some_and(|text| {
            !text.trim().is_empty() && !text.contains('{') && !text.contains('}')
        })
    };
    for component in components {
        match component["type"].as_str() {
            Some("BODY") if !body_seen && fixed_text(&component["text"]) => body_seen = true,
            Some("HEADER") if !header_seen => {
                header_seen = true;
                match component["format"].as_str() {
                    Some("TEXT") if fixed_text(&component["text"]) => {}
                    Some("IMAGE") if image => image_seen = true,
                    _ => return false,
                }
            }
            Some("FOOTER") if !footer_seen && fixed_text(&component["text"]) => footer_seen = true,
            Some("BUTTONS") if !buttons_seen => {
                buttons_seen = true;
                let Some(buttons) = component["buttons"].as_array() else {
                    return false;
                };
                if buttons.is_empty()
                    || !buttons.iter().all(|button| {
                        button["type"] == "URL"
                            && fixed_text(&button["text"])
                            && fixed_text(&button["url"])
                            && button["url"].as_str().is_some_and(|url| {
                                reqwest::Url::parse(url).is_ok_and(|parsed| {
                                    parsed.scheme() == "https"
                                        && parsed.host_str().is_some()
                                        && parsed.username().is_empty()
                                        && parsed.password().is_none()
                                })
                            })
                    })
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    body_seen && image_seen == image
}

pub(crate) fn supports_template_contract(item: &Value, contract: TemplateContract) -> bool {
    match contract {
        TemplateContract::ApprovedOnly => true,
        TemplateContract::AppInvite => {
            const PLAY_URL: &str =
                "https://play.google.com/store/apps/details?id=com.trackmyrmc.concreteking";
            static_template_contract(item, false)
                && item["components"].as_array().is_some_and(|parts| {
                    parts.iter().any(|part| {
                        part["type"] == "BUTTONS"
                            && part["buttons"].as_array().is_some_and(|buttons| {
                                buttons.iter().any(|button| button["url"] == PLAY_URL)
                            })
                    })
                })
        }
        TemplateContract::StaticText => static_template_contract(item, false),
        TemplateContract::StaticImage => static_template_contract(item, true),
    }
}

pub(crate) fn static_template_payload(name: &str, language: &str, media_id: Option<&str>) -> Value {
    let mut template = json!({"name":name,"language":{"code":language}});
    if let Some(id) = media_id {
        template["components"] =
            json!([{"type":"header","parameters":[{"type":"image","image":{"id":id}}]}]);
    }
    template
}

pub(crate) async fn require_approved_template(
    state: &crate::state::AppState,
    name: &str,
    language: &str,
    category: &str,
) -> Result<(), AppError> {
    let waba = if category == "MARKETING" {
        state
            .config
            .crm_meta_waba_id()
            .map_err(AppError::Forbidden)?
    } else {
        state.config.meta_whatsapp_waba_id.clone()
    }
    .ok_or_else(|| AppError::Forbidden("Meta WhatsApp Business Account not configured".into()))?;
    let contract = if category == "MARKETING" {
        TemplateContract::StaticText
    } else {
        TemplateContract::ApprovedOnly
    };
    require_template_contract(state, &waba, name, language, category, contract).await
}

pub(crate) async fn require_template_contract(
    state: &crate::state::AppState,
    waba: &str,
    name: &str,
    language: &str,
    category: &str,
    contract: TemplateContract,
) -> Result<(), AppError> {
    let token = state
        .config
        .meta_whatsapp_token
        .as_deref()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| AppError::Forbidden("Meta token unavailable".into()))?;
    let url = crate::routes::admin_whatsapp::meta_graph_endpoint(
        &state.config.meta_graph_api_version,
        waba,
        "message_templates",
    )?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|_| AppError::InternalError("HTTP client unavailable".into()))?;
    let response = client
        .get(url)
        .bearer_auth(token)
        .query(&[
            ("name", name),
            ("fields", "name,status,category,language,components"),
            ("limit", "30"),
        ])
        .send()
        .await
        .map_err(|_| AppError::Forbidden("Meta template approval could not be verified".into()))?;
    if !response.status().is_success() {
        return Err(AppError::Forbidden(
            "Cannot verify Meta template approval".into(),
        ));
    }
    let data: Value = response
        .json()
        .await
        .map_err(|_| AppError::Forbidden("Invalid Meta template approval response".into()))?;
    let approved = data["data"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            item["name"].as_str() == Some(name)
                && item["status"] == "APPROVED"
                && item["category"] == category
                && item["language"].as_str() == Some(language)
                && supports_template_contract(item, contract)
        })
    });
    if !approved {
        return Err(AppError::Forbidden(
            "Meta template must be approved for the requested category, locale and payload contract"
                .into(),
        ));
    }
    Ok(())
}
// An explicit standard authentication template opts into the Meta Copy Code
// contract. Until the coordinated credential cutover, preserve the legacy payload.
fn otp_template_payload(
    recipient: &str,
    otp: &str,
    configured: Option<&str>,
) -> Result<Value, AppError> {
    if let Some(name) = configured.filter(|name| !name.is_empty()) {
        if name.len() > 120
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(AppError::InternalError(
                "Invalid WhatsApp OTP template configuration".into(),
            ));
        }
        return Ok(json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": recipient,
            "type": "template",
            "template": {
                "name": name,
                "language": {"code": "en_US"},
                "components": [
                    {"type": "body", "parameters": [{"type": "text", "text": otp}]},
                    {"type": "button", "sub_type": "url", "index": "0",
                     "parameters": [{"type": "text", "text": otp}]}
                ]
            }
        }));
    }
    Ok(json!({
        "messaging_product": "whatsapp",
        "recipient_type": "individual",
        "to": recipient,
        "type": "template",
        "template": {
            "name": "trackmyrmc_login_otp",
            "language": {
                "code": "en_US"
            },
            "components": [
                {
                    "type": "body",
                    "parameters": [
                        {
                            "type": "text",
                            "text": otp
                        },
                        {
                            "type": "text",
                            "text": "Login"
                        }
                    ]
                },
                {
                    "type": "button",
                    "sub_type": "url",
                    "index": "0",
                    "parameters": [
                        {
                            "type": "text",
                            "text": "COPY_CODE"
                        }
                    ]
                }
            ]
        }
    }))
}

pub struct WhatsAppService {
    client: Client,
    token: Option<String>,
    phone_number_id: Option<String>,
    api_version: String,
}

impl WhatsAppService {
    pub fn validate_config(&self) -> Result<(), AppError> {
        match (&self.token, &self.phone_number_id) {
            (Some(token), Some(phone_number_id))
                if !token.trim().is_empty() && !phone_number_id.trim().is_empty() =>
            {
                Ok(())
            }
            _ => {
                error!("Meta WhatsApp credentials are missing");
                Err(AppError::InternalError(
                    "WhatsApp OTP service is not configured".to_string(),
                ))
            }
        }
    }

    pub fn new(
        token: Option<String>,
        phone_number_id: Option<String>,
        api_version: String,
    ) -> Self {
        Self {
            client: Client::builder()
                .timeout(std::time::Duration::from_secs(15))
                .build()
                .expect("HTTP client"),
            token,
            phone_number_id,
            api_version,
        }
    }

    /// Normalizes mobile numbers to E.164 format without '+' for Meta WhatsApp API.
    pub fn normalize_phone(phone: &str) -> String {
        let clean: String = phone.chars().filter(|c| c.is_ascii_digit()).collect();
        if clean.len() == 10 {
            format!("91{}", clean)
        } else {
            clean
        }
    }

    /// Dispatches WhatsApp OTP message via Meta WhatsApp Cloud API.
    pub async fn send_otp(&self, recipient_phone: &str, otp: &str) -> Result<(), AppError> {
        let recipient = Self::normalize_phone(recipient_phone);

        if !(10..=15).contains(&recipient.len()) || !recipient.chars().all(|c| c.is_ascii_digit()) {
            return Err(AppError::InternalError(
                "Invalid WhatsApp recipient number".to_string(),
            ));
        }

        let (token, phone_number_id) = match (&self.token, &self.phone_number_id) {
            (Some(t), Some(pid)) if !t.trim().is_empty() && !pid.trim().is_empty() => (t, pid),
            _ => {
                error!("Meta WhatsApp credentials are missing");
                return Err(AppError::InternalError(
                    "WhatsApp OTP service is not configured".to_string(),
                ));
            }
        };

        let url = format!(
            "https://graph.facebook.com/{}/{}/messages",
            self.api_version, phone_number_id
        );

        let configured = std::env::var("META_OTP_TEMPLATE_NAME").ok();
        let payload = otp_template_payload(&recipient, otp, configured.as_deref())?;

        let response = self
            .client
            .post(&url)
            .bearer_auth(token)
            .json(&payload)
            .send()
            .await
            .map_err(|_| {
                error!("Failed to connect to Meta WhatsApp Cloud API");
                AppError::InternalError(
                    "WhatsApp delivery service is temporarily unreachable".to_string(),
                )
            })?;

        if !response.status().is_success() {
            let status = response.status();
            error!(status = %status, "Meta WhatsApp Cloud API rejected message");
            return Err(AppError::InternalError(
                "Failed to send WhatsApp verification code. Please try again.".to_string(),
            ));
        }

        info!("WhatsApp OTP accepted by Meta Cloud API");
        Ok(())
    }
    // Consent, STOP and first-touch checks use this exact E.164 destination.
    // Meta expects digits only. Never infer a domestic prefix a second time.
    fn promotion_recipient(phone: &str) -> Option<&str> {
        let digits = phone.strip_prefix('+')?;
        ((10..=15).contains(&digits.len())
            && !digits.starts_with('0')
            && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some(digits)
    }

    /// Marketing is an independent approved template with *fixed* message text
    /// and fixed Play Store CTA. It is never appended to the Utility body.
    /// The consent and 30-day cooldown are enforced by dispatch_marketing::tick.
    pub async fn send_app_promotion_template(&self, recipient: &str) -> Result<String, String> {
        let template_name = std::env::var("META_MARKETING_TEMPLATE_NAME")
            .map_err(|_| "marketing_template_not_configured".to_string())?;
        if template_name.is_empty()
            || template_name.len() > 120
            || !template_name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        {
            return Err("marketing_template_invalid".into());
        }
        let (Some(token), Some(number_id)) = (&self.token, &self.phone_number_id) else {
            return Err("meta_sender_not_configured".into());
        };
        if token.trim().is_empty()
            || number_id.is_empty()
            || !number_id.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err("meta_sender_not_configured".into());
        }
        let to =
            Self::promotion_recipient(recipient).ok_or_else(|| "invalid_recipient".to_string())?;
        // Template content is approved in WhatsApp Manager. No dynamic body
        // parameters can be abused to smuggle promotional text into Utility.
        let payload = json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": to,
            "type": "template",
            "template": {
                "name": template_name,
                "language": {
                    "code": std::env::var("META_MARKETING_TEMPLATE_LOCALE")
                        .unwrap_or_else(|_| "en_US".to_string())
                }
            }
        });
        let url = format!(
            "https://graph.facebook.com/{}/{}/messages",
            self.api_version, number_id
        );
        let response = self
            .client
            .post(url)
            .bearer_auth(token)
            .json(&payload)
            .send()
            .await
            .map_err(|_| "provider_outcome_unknown".to_string())?;
        if !response.status().is_success() {
            let status = response.status();
            tracing::warn!(status = %status, "Meta rejected marketing template");
            return Err(format!("marketing_provider_http_{}", status.as_u16()));
        }
        let body: serde_json::Value = response
            .json()
            .await
            .map_err(|_| "provider_response_unknown".to_string())?;
        let provider_id = body["messages"][0]["id"]
            .as_str()
            .filter(|id| id.starts_with("wamid.") && id.len() < 200)
            .ok_or_else(|| "provider_message_id_missing".to_string())?;
        Ok(provider_id.to_string())
    }

    /// Utility dispatch only. The Meta template must already be approved with
    /// six positional body parameters in this precise order:
    /// plant, order, grade, quantity, mixer, secure tracking URL.
    /// Never reuse the login OTP or promotional marketing template.
    pub async fn send_dispatch_template(
        &self,
        recipient: &str,
        params: &[&str; 6],
    ) -> Result<String, String> {
        let template_name = std::env::var("META_DISPATCH_TEMPLATE_NAME")
            .map_err(|_| "dispatch_template_not_configured".to_string())?;
        if template_name.is_empty()
            || template_name.len() > 120
            || !template_name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        {
            return Err("dispatch_template_name_invalid".into());
        }
        let (Some(token), Some(number_id)) = (&self.token, &self.phone_number_id) else {
            return Err("meta_sender_not_configured".into());
        };
        if token.trim().is_empty()
            || number_id.is_empty()
            || !number_id.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err("meta_sender_not_configured".into());
        }
        let to = Self::normalize_phone(recipient);
        if !(10..=15).contains(&to.len()) || !to.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("invalid_recipient".into());
        }
        let payload = json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": to,
            "type": "template",
            "template": {
                "name": template_name,
                "language": {
                    "code": std::env::var("META_DISPATCH_TEMPLATE_LOCALE")
                        .unwrap_or_else(|_| "en_US".to_string())
                },
                "components": [{
                    "type": "body",
                    "parameters": params.iter().map(|text| json!({
                        "type": "text", "text": text
                    })).collect::<Vec<_>>()
                }]
            }
        });
        let url = format!(
            "https://graph.facebook.com/{}/{}/messages",
            self.api_version, number_id
        );
        let response = self
            .client
            .post(url)
            .bearer_auth(token)
            .json(&payload)
            .send()
            .await
            .map_err(|_| "provider_outcome_unknown".to_string())?;
        if !response.status().is_success() {
            // No customer phone, token, URL, or response body enters the logs.
            let status = response.status();
            tracing::warn!(status = %status, "Meta rejected dispatch utility template");
            return Err(format!("provider_http_{}", status.as_u16()));
        }
        let body: serde_json::Value = response
            .json()
            .await
            .map_err(|_| "provider_response_unknown".to_string())?;
        let message_id = body["messages"][0]["id"]
            .as_str()
            .filter(|id| id.starts_with("wamid.") && id.len() < 200)
            .ok_or_else(|| "provider_message_id_missing".to_string())?;
        Ok(message_id.to_string())
    }

    /// Approved internal utility template for new plant owner leads.
    /// Body parameters: request number, applicant name, registered business name.
    /// No applicant phone/email/address is sent to the operator's WhatsApp.
    pub(crate) async fn send_owner_welcome_template(
        &self,
        recipient: &str,
        name: &str,
        language: &str,
        request_id: uuid::Uuid,
    ) -> Result<String, &'static str> {
        let token = self.token.as_deref().ok_or("provider_not_configured")?;
        let sender_id = self
            .phone_number_id
            .as_deref()
            .ok_or("provider_not_configured")?;
        let url = crate::routes::admin_whatsapp::meta_graph_endpoint(
            &self.api_version,
            sender_id,
            "messages",
        )
        .map_err(|_| "provider_not_configured")?;
        let response = self
            .client
            .post(url)
            .bearer_auth(token)
            .json(&json!({
                "messaging_product":"whatsapp",
                "recipient_type":"individual",
                "to":recipient,
                "type":"template",
                "biz_opaque_callback_data":format!("plant-owner-welcome/{request_id}"),
                "template":{"name":name,"language":{"code":language}}
            }))
            .send()
            .await
            .map_err(|_| "provider_outcome_unknown")?;
        if !response.status().is_success() {
            return Err(match response.status().as_u16() {
                429 => "provider_rate_limited",
                400..=499 => "provider_rejected",
                _ => "provider_outcome_unknown",
            });
        }
        let data: Value = response
            .json()
            .await
            .map_err(|_| "provider_outcome_unknown")?;
        data["messages"][0]["id"]
            .as_str()
            .filter(|id| valid_message_id(id))
            .map(str::to_string)
            .ok_or("provider_outcome_unknown")
    }

    pub async fn send_owner_registration_template(
        &self,
        recipient: &str,
        params: &[&str; 3],
    ) -> Result<String, String> {
        let template_name = std::env::var("PLANT_OWNER_ALERT_TEMPLATE_NAME")
            .map_err(|_| "registration_template_not_configured".to_string())?;
        if template_name.is_empty()
            || template_name.len() > 120
            || !template_name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        {
            return Err("registration_template_invalid".into());
        }
        let (Some(token), Some(sender_id)) = (&self.token, &self.phone_number_id) else {
            return Err("meta_sender_not_configured".into());
        };
        if token.trim().is_empty()
            || sender_id.is_empty()
            || !sender_id.bytes().all(|b| b.is_ascii_digit())
        {
            return Err("meta_sender_not_configured".into());
        }
        let to = Self::normalize_phone(recipient);
        if to.len() != 12 || !to.starts_with("91") || !to.bytes().all(|b| b.is_ascii_digit()) {
            return Err("invalid_alert_recipient".into());
        }
        let payload = json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": to,
            "type": "template",
            "template": {
                "name": template_name,
                "language": {
                    "code": std::env::var("PLANT_OWNER_ALERT_TEMPLATE_LOCALE")
                        .unwrap_or_else(|_| "en_US".into())
                },
                "components": [{
                    "type": "body",
                    "parameters": params.iter().map(|value| json!({
                        "type": "text", "text": value
                    })).collect::<Vec<_>>()
                }]
            }
        });
        let url = format!(
            "https://graph.facebook.com/{}/{}/messages",
            self.api_version, sender_id
        );
        let response = self
            .client
            .post(url)
            .bearer_auth(token)
            .json(&payload)
            .send()
            .await
            .map_err(|_| "provider_outcome_unknown".to_string())?;
        if !response.status().is_success() {
            let status = response.status();
            tracing::warn!(status = %status, "Meta rejected registration alert template");
            return Err(format!("registration_provider_http_{}", status.as_u16()));
        }
        let body: serde_json::Value = response
            .json()
            .await
            .map_err(|_| "provider_response_unknown".to_string())?;
        let provider_id = body["messages"][0]["id"]
            .as_str()
            .filter(|id| id.starts_with("wamid.") && id.len() < 200)
            .ok_or_else(|| "provider_message_id_missing".to_string())?;
        Ok(provider_id.to_string())
    }
}

pub(crate) fn valid_message_id(id: &str) -> bool {
    id.starts_with("wamid.") && id.len() < 200 && !id.chars().any(char::is_control)
}

#[cfg(test)]
mod otp_template_cutover_tests {
    use super::*;

    #[test]
    fn standard_authentication_reuses_code_in_body_and_copy_button() {
        let payload = otp_template_payload("919876543210", "012345", Some("login_otp")).unwrap();
        assert_eq!(payload["template"]["name"], "login_otp");
        assert_eq!(payload["template"]["language"]["code"], "en_US");
        assert_eq!(
            payload["template"]["components"][0]["parameters"],
            json!([{"type":"text","text":"012345"}])
        );
        assert_eq!(
            payload["template"]["components"][1]["parameters"],
            json!([{"type":"text","text":"012345"}])
        );
        assert_eq!(payload["template"]["components"][1]["sub_type"], "url");
    }

    #[test]
    fn absent_setting_preserves_existing_payload_and_invalid_name_is_rejected() {
        let payload = otp_template_payload("919876543210", "123456", None).unwrap();
        assert_eq!(payload["template"]["name"], "trackmyrmc_login_otp");
        assert_eq!(
            payload["template"]["components"][0]["parameters"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert!(otp_template_payload("919876543210", "123456", Some("bad name")).is_err());
    }
}

#[cfg(test)]
mod secondary_static_marketing_contract_tests {
    use super::{static_template_contract, static_template_payload};
    use serde_json::json;

    #[test]
    fn requires_static_text_and_rejects_unknown_or_parameterized_components() {
        assert!(static_template_contract(
            &json!({"components":[
                {"type":"HEADER","format":"TEXT","text":"TrackMyRMC"},
                {"type":"BODY","text":"Discover TrackMyRMC."},
                {"type":"FOOTER","text":"Reply STOP to opt out"}
            ]}),
            false
        ));
        for invalid in [
            json!({}),
            json!({"components":[]}),
            json!({"components":[{"type":"BODY","text":"Hello {{1}}"}]}),
            json!({"components":[{"type":"HEADER","format":"IMAGE"},{"type":"BODY","text":"Hi"}]}),
            json!({"components":[{"type":"BODY","text":"Hi"},{"type":"BUTTONS","buttons":[]}]}),
            json!({"components":[{"type":"BODY","text":" "}]}),
        ] {
            assert!(!static_template_contract(&invalid, false));
        }
    }
    #[test]
    fn fixed_cta_and_image_header_require_exact_payload() {
        let image = json!({"components":[
            {"type":"HEADER","format":"IMAGE"},
            {"type":"BODY","text":"Discover TrackMyRMC"},
            {"type":"BUTTONS","buttons":[{"type":"URL","text":"Download","url":"https://play.google.com/store/apps/details?id=com.trackmyrmc.concreteking"}]}
        ]});
        assert!(static_template_contract(&image, true));
        assert!(!static_template_contract(&image, false));
        let payload = static_template_payload("invitation", "en_US", Some("123"));
        assert_eq!(
            payload["components"][0]["parameters"][0]["image"]["id"],
            "123"
        );
        let dynamic = json!({"components":[{"type":"BODY","text":"Hello"},{"type":"BUTTONS","buttons":[{"type":"URL","text":"Click","url":"https://example.com/{{1}}"}]}]});
        assert!(!static_template_contract(&dynamic, false));
    }
}

#[cfg(test)]
mod promotion_recipient_tests {
    use super::WhatsAppService;

    #[test]
    fn preserves_the_consented_country_code() {
        let recipient = WhatsAppService::promotion_recipient;
        assert_eq!(recipient("+4523456789"), Some("4523456789"));
        assert_eq!(recipient("+919000000001"), Some("919000000001"));
        for invalid in ["4523456789", "+04523456789", "+45 23456789", "+123"] {
            assert_eq!(recipient(invalid), None);
        }
    }
}
