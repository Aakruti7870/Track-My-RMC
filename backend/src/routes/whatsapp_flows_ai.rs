//! WhatsApp Flows v6.0 blueprints, multilingual (EN/MR/HI) RMC order extraction,
//! and human-in-the-loop operator reply drafting for Central Admin WhatsApp Inbox.
use crate::{auth::control_center::WebAdmin, error::AppError};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtractOrderInput {
    pub text: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftReplyInput {
    pub messages: Vec<String>,
    #[serde(default)]
    pub customer_phone: Option<String>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ExtractedRmcOrder {
    pub grade: Option<String>,
    pub quantity_m3: Option<f64>,
    pub pump_required: Option<bool>,
    pub urgency: &'static str,
    pub language: &'static str,
    pub confidence: &'static str,
}

pub(crate) fn detect_language(raw: &str) -> &'static str {
    let lower = raw.to_ascii_lowercase();
    if raw.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c)) {
        let mr_devanagari = ["आहे", "पाहिजे", "उद्या"];
        if mr_devanagari.iter().any(|m| raw.contains(m)) {
            return "mr";
        }
        return "hi";
    }
    let mr_markers = [
        "udya", "sakali", "sobat", "pahije", "ahe", "namaskar", "la ",
    ];
    if mr_markers.iter().any(|m| lower.contains(m)) {
        return "mr";
    }
    let hi_markers = ["kal ", "subah", "chahiye", "ke sath", "bhejo", "kitna"];
    if hi_markers.iter().any(|m| lower.contains(m)) {
        return "hi";
    }
    "en"
}

fn parse_grade_token(token: &str) -> Option<String> {
    let rest = token.strip_prefix('m')?;
    let num = rest.parse::<u16>().ok()?;
    if matches!(num, 10 | 15 | 20 | 25 | 30 | 35 | 40 | 45 | 50 | 55 | 60) {
        Some(format!("M{num}"))
    } else {
        None
    }
}

fn parse_inline_quantity(token: &str) -> Option<f64> {
    let stripped = token
        .trim_end_matches("m3")
        .trim_end_matches("cum")
        .trim_end_matches("cbm");
    if stripped == token {
        return None;
    }
    stripped
        .parse::<f64>()
        .ok()
        .filter(|val| (1.0..=5000.0).contains(val))
}

fn is_quantity_unit(token: &str) -> bool {
    matches!(
        token,
        "m3" | "cum" | "cbm" | "cubic" | "meter" | "meters" | "brass" | "tm"
    )
}

pub(crate) fn parse_rmc_order_text(raw: &str) -> ExtractedRmcOrder {
    let cleaned = raw.trim();
    let lower = cleaned.to_ascii_lowercase();
    let tokens: Vec<String> = lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();

    // Detect concrete grade (M10..M60 in 5 MPa steps, e.g. M20, M25, M30, M35, M40).
    let grade = tokens.iter().find_map(|token| parse_grade_token(token));

    // Detect quantity in m3 / cum / cubic meter.
    let mut quantity_m3: Option<f64> = None;
    for (idx, token) in tokens.iter().enumerate() {
        if let Some(val) = parse_inline_quantity(token) {
            quantity_m3 = Some(val);
            break;
        }
        let next = tokens.get(idx + 1).map_or("", String::as_str);
        if is_quantity_unit(next) {
            let parsed = token
                .parse::<f64>()
                .ok()
                .filter(|val| (1.0..=5000.0).contains(val));
            if let Some(val) = parsed {
                quantity_m3 = Some(val);
                break;
            }
        }
    }

    let pump_required = if lower.contains("no pump")
        || lower.contains("without pump")
        || lower.contains("bina pump")
    {
        Some(false)
    } else if lower.contains("pump") || lower.contains("boom") || lower.contains("line pump") {
        Some(true)
    } else {
        None
    };

    let urgency = if lower.contains("urgent")
        || lower.contains("today")
        || lower.contains("aaj")
        || lower.contains("abhi")
        || lower.contains("ata")
    {
        "TODAY"
    } else if lower.contains("tomorrow") || lower.contains("udya") || lower.contains("kal") {
        "TOMORROW"
    } else {
        "FLEXIBLE"
    };

    let language = detect_language(cleaned);
    let confidence = match (grade.is_some(), quantity_m3.is_some()) {
        (true, true) => "HIGH",
        (true, false) | (false, true) => "MEDIUM",
        (false, false) => "LOW",
    };

    ExtractedRmcOrder {
        grade,
        quantity_m3,
        pump_required,
        urgency,
        language,
        confidence,
    }
}

pub(crate) fn build_operator_draft(messages: &[String]) -> (&'static str, &'static str, String) {
    let joined = messages
        .iter()
        .rev()
        .take(5)
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    let lower = joined.to_ascii_lowercase();
    let language = detect_language(&joined);
    let parsed = parse_rmc_order_text(&joined);

    if parsed.grade.is_some() || parsed.quantity_m3.is_some() {
        let grade_txt = parsed.grade.as_deref().unwrap_or("your concrete grade");
        let qty_txt = parsed
            .quantity_m3
            .map(|q| format!("{q} m3"))
            .unwrap_or_else(|| "required quantity".to_string());
        let pump_txt = match parsed.pump_required {
            Some(true) => " with concrete pump",
            Some(false) => " without pump",
            None => "",
        };
        let draft = match language {
            "mr" => format!(
                "Namaskar! Tumchi {qty_txt} {grade_txt}{pump_txt} requirement nond zali ahe. Krupaya site location pin aani delivery vel share kara mhanje aamhi jawalchya verified RMC plant kadun rate pathavu."
            ),
            "hi" => format!(
                "Namaskar! Aapki {qty_txt} {grade_txt}{pump_txt} requirement note kar li gayi hai. Kripya site location pin aur delivery time share karein taaki hum nazdeeki verified RMC plant se quote bhej sakein."
            ),
            _ => format!(
                "Thank you for reaching out to TrackMyRMC! We noted your requirement for {qty_txt} of {grade_txt}{pump_txt}. Please share your site location pin and preferred delivery slot so we can send verified RMC plant quotes."
            ),
        };
        return ("ORDER_QUOTE", language, draft);
    }

    if lower.contains("plant")
        || lower.contains("onboard")
        || lower.contains("register")
        || lower.contains("owner")
        || lower.contains("mixer")
    {
        let draft = match language {
            "mr" => "Namaskar! TrackMyRMC war tumcha RMC plant onboard karnyasathi krupaya Plant Name, City/MIDC, Official Email, aani Transit Mixers chi sankhya share kara. Aamchi team tumchi onboarding lagech suru karel.".to_string(),
            "hi" => "Namaskar! TrackMyRMC par apna RMC plant onboard karne ke liye kripya Plant Name, City/MIDC, Official Email aur Transit Mixers ki sankhya share karein. Hamari team turant onboarding shuru kar degi.".to_string(),
            _ => "Welcome to TrackMyRMC! To onboard your RMC plant, please share your Plant Name, City/MIDC, Official Work Email, and number of Transit Mixers (TMs). Our team will activate your Plant Owner dashboard right away.".to_string(),
        };
        return ("PLANT_ONBOARDING", language, draft);
    }

    if lower.contains("track")
        || lower.contains("where")
        || lower.contains("eta")
        || lower.contains("driver")
        || lower.contains("challan")
    {
        let draft = "Thank you for contacting TrackMyRMC Support. Please share your Order Number or registered mobile number so we can check live Transit Mixer GPS status and challan details for you.".to_string();
        return ("TRACKING_SUPPORT", language, draft);
    }

    let draft = "Namaskar! Welcome to TrackMyRMC — Ready-Mix Concrete plant & live transit mixer tracking. Reply with your Concrete Grade & Quantity (e.g. M25 20 m3) for quotes, or share your Plant Name to onboard as a Plant Partner.".to_string();
    ("GENERAL_ASSIST", language, draft)
}

/// Ready-to-publish Meta WhatsApp Flows v6.0 JSON schemas for 60-second order booking
/// and Plant Owner onboarding directly inside WhatsApp.
pub async fn flow_templates(admin: WebAdmin) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    Ok(Json(json!({
        "flows": [
            {
                "key": "rmc_order_booking_flow_v1",
                "title": "60-Second RMC Order Booking",
                "version": "6.0",
                "screens": [
                    {
                        "id": "ORDER_DETAILS",
                        "title": "Book Ready-Mix Concrete",
                        "fields": [
                            {"name": "grade", "type": "Dropdown", "options": ["M15", "M20", "M25", "M30", "M35", "M40"]},
                            {"name": "quantity_m3", "type": "TextInput", "input_type": "number"},
                            {"name": "pump_required", "type": "RadioButtonsGroup", "options": ["Yes - Boom/Line Pump", "No - Direct Chute"]},
                            {"name": "site_city", "type": "TextInput", "input_type": "text"},
                            {"name": "delivery_date", "type": "DatePicker"}
                        ]
                    }
                ]
            },
            {
                "key": "plant_owner_onboarding_flow_v1",
                "title": "60-Second Plant Owner Onboarding",
                "version": "6.0",
                "screens": [
                    {
                        "id": "PLANT_INFO",
                        "title": "Register Your RMC Plant",
                        "fields": [
                            {"name": "plant_name", "type": "TextInput", "input_type": "text"},
                            {"name": "owner_name", "type": "TextInput", "input_type": "text"},
                            {"name": "official_email", "type": "TextInput", "input_type": "email"},
                            {"name": "city_midc", "type": "TextInput", "input_type": "text"},
                            {"name": "transit_mixers", "type": "TextInput", "input_type": "number"}
                        ]
                    }
                ]
            }
        ],
        "sarvam_stt_configured": std::env::var("SARVAM_API_KEY")
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
    })))
}

/// Extract structured RMC order fields from English, Marathi, or Hindi text/voice transcripts.
pub async fn extract_order(
    admin: WebAdmin,
    Json(body): Json<ExtractOrderInput>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    let text = body.text.trim();
    if text.is_empty() || text.chars().count() > 2000 {
        return Err(AppError::BadRequest(
            "Provide between 1 and 2,000 characters to extract an RMC order".into(),
        ));
    }
    let parsed = parse_rmc_order_text(text);
    Ok(Json(json!({
        "grade": parsed.grade,
        "quantity_m3": parsed.quantity_m3,
        "pump_required": parsed.pump_required,
        "urgency": parsed.urgency,
        "language": parsed.language,
        "confidence": parsed.confidence,
        "human_confirmation_required": true
    })))
}

/// Human-in-the-loop reply draft generator (never auto-sends; operator reviews + MFA sends).
pub async fn draft_reply(
    admin: WebAdmin,
    Json(body): Json<DraftReplyInput>,
) -> Result<Json<Value>, AppError> {
    admin.require("support.manage")?;
    let _phone = body.customer_phone.as_deref();
    let (intent, language, draft) = build_operator_draft(&body.messages);
    Ok(Json(json!({
        "intent": intent,
        "language": language,
        "draft": draft,
        "human_review_required": true
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_marathi_hindi_and_english_rmc_orders() {
        let mr = parse_rmc_order_text("Udya sakali 18 cubic meter M25 pump sobat Panvel site la");
        assert_eq!(mr.grade.as_deref(), Some("M25"));
        assert_eq!(mr.quantity_m3, Some(18.0));
        assert_eq!(mr.pump_required, Some(true));
        assert_eq!(mr.urgency, "TOMORROW");
        assert_eq!(mr.language, "mr");
        assert_eq!(mr.confidence, "HIGH");

        let hi = parse_rmc_order_text("Kal subah 25m3 M30 boom pump ke sath chahiye");
        assert_eq!(hi.grade.as_deref(), Some("M30"));
        assert_eq!(hi.quantity_m3, Some(25.0));
        assert_eq!(hi.pump_required, Some(true));
        assert_eq!(hi.language, "hi");

        let en = parse_rmc_order_text("Need 30 m3 M20 concrete today without pump");
        assert_eq!(en.grade.as_deref(), Some("M20"));
        assert_eq!(en.quantity_m3, Some(30.0));
        assert_eq!(en.pump_required, Some(false));
        assert_eq!(en.urgency, "TODAY");
        assert_eq!(en.language, "en");
    }

    #[test]
    fn drafts_human_reviewed_replies_by_intent() {
        let (intent, lang, draft) =
            build_operator_draft(&["Udya 15 m3 M25 pump sobat pahije".to_string()]);
        assert_eq!(intent, "ORDER_QUOTE");
        assert_eq!(lang, "mr");
        assert!(draft.contains("M25"));

        let (intent, _, draft) =
            build_operator_draft(&["I want to register my RMC plant as owner".to_string()]);
        assert_eq!(intent, "PLANT_ONBOARDING");
        assert!(draft.contains("Plant Name"));
    }
}
