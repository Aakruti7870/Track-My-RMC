export type VoiceAudience = "customer" | "owner";

export interface ParsedVoiceCommand {
  intent:
    | "new_order"
    | "track_order"
    | "nearby_plants"
    | "rmc_calculator"
    | "bulk_quote"
    | "my_orders"
    | "pending_orders"
    | "load_pipeline"
    | "dc_book"
    | "inventory"
    | "billing_ledger"
    | "attendance"
    | "whatsapp_dispatch"
    | "unknown";
  label: string;
  summary: string;
  grade?: string;
  quantity?: string;
}

const DEVANAGARI_DIGITS = "०१२३४५६७८९";
const GRADE_REGEX = /\b(m\s*-?\s*(?:10|15|20|25|30|35|40|45|50|55|60))\b/i;
const QTY_WITH_UNIT_REGEX =
  /(?:^|[^0-9.+-])(\d+(?:\.\d+)?)\s*(?:m3|m³|cum|cbm|cubic\s*meters?|cubic\s*metres?|घन\s*मीटर)(?![a-z0-9\u0900-\u097f])/i;
const ORDER_INTENT_REGEX = /(order|concrete|book|rmc|ऑर्डर|बुक|कंक्रीट|काँक्रीट)/i;

function normalizeIndic(input: string): string {
  return input
    .replace(/[०-९]/g, digit => String(DEVANAGARI_DIGITS.indexOf(digit)))
    .replace(/(?:एम|एम्)\s*-?\s*(10|15|20|25|30|35|40|45|50|55|60)/gi, "M$1");
}

function extractGrade(input: string): string | undefined {
  const match = input.match(GRADE_REGEX);
  if (!match) return undefined;
  return match[1].replace(/\s|-/g, "").toUpperCase();
}

function extractQuantity(input: string, allowBareNumber: boolean): string | undefined {
  const cleaned = input.replace(GRADE_REGEX, " ");
  // A truck load is not a fixed concrete volume. Never prefill from signed
  // quantities, weight units, or plain distance units.
  if (/[-+]\s*\d/.test(cleaned)) return undefined;
  const unitMatches = [...cleaned.matchAll(new RegExp(QTY_WITH_UNIT_REGEX.source, "gi"))];
  if (unitMatches.length > 1) return undefined;
  const remainder = cleaned.replace(QTY_WITH_UNIT_REGEX, " ");
  if (/(?:\bloads?\b|लोड|मीटर|\bkg\b|\btonnes?\b|\btons?\b|\bmet(?:er|re)s?\b)/i.test(remainder)) return undefined;
  const bareNumbers = cleaned.match(/\d+(?:\.\d+)?/g) ?? [];
  const raw = unitMatches[0]?.[1] ??
    (allowBareNumber && bareNumbers.length === 1 ? bareNumbers[0] : undefined);
  if (!raw) return undefined;
  const num = Number(raw);
  if (!Number.isFinite(num) || num <= 0 || num > 5000) return undefined;
  return String(num);
}

/**
 * Parses English, Hindi, and Marathi natural-language RMC commands into structured
 * app actions without requiring external cloud dependencies or RECORD_AUDIO permissions.
 */
export function parseVoiceCommand(rawInput: string, audience: VoiceAudience): ParsedVoiceCommand {
  const text = normalizeIndic(rawInput.trim());
  const q = text.toLowerCase();
  if (!q) {
    return {
      intent: "unknown",
      label: "Try a command",
      summary:
        audience === "owner"
          ? "Speak or type an action such as “Open Load Pipeline” or “Show pending orders”."
          : "Speak or type an action such as “Order 12 m³ M25” or “Track mixer”.",
    };
  }

  if (audience === "owner") {
    // Check WhatsApp before generic "dispatch" so "WhatsApp dispatch status" routes accurately.
    if (/(whatsapp|trip\s*detail|व्हाट्सएप|व्हॉट्सॲप)/i.test(q)) {
      return {
        intent: "whatsapp_dispatch",
        label: "WhatsApp Dispatch",
        summary: "Manage automated dispatch trip updates",
      };
    }
    if (/(pending|approval|प्रलंबित|पेंडिंग)/i.test(q)) {
      return {
        intent: "pending_orders",
        label: "Pending Orders",
        summary: "Open pending customer orders awaiting approval",
      };
    }
    if (/(pipeline|dispatch|batch|लोड|डिस्पैच|डिस्पॅच|production)/i.test(q)) {
      return {
        intent: "load_pipeline",
        label: "Load Pipeline",
        summary: "Jump to live production & mixer dispatch pipeline",
      };
    }
    if (/(challan|dc\s*book|चलन|चालान)/i.test(q)) {
      return {
        intent: "dc_book",
        label: "DC Book",
        summary: "Open digital delivery challan register",
      };
    }
    if (/(inventory|stock|cement|aggregate|स्टॉक|साठा|माल|इन्व्हेंटरी)/i.test(q)) {
      return {
        intent: "inventory",
        label: "Material Inventory",
        summary: "Review raw material stock & low-stock alerts",
      };
    }
    if (/(billing|ledger|invoice|payment|बिल|खाते|हिसाब)/i.test(q)) {
      return {
        intent: "billing_ledger",
        label: "Billing & Ledger",
        summary: "Open plant billing, invoices & collections",
      };
    }
    if (/(attendance|staff|erp|हजेरी|हाजिरी)/i.test(q)) {
      return {
        intent: "attendance",
        label: "Geofenced Attendance ERP",
        summary: "Check site-based staff check-ins",
      };
    }
    return {
      intent: "unknown",
      label: "Command not recognized",
      summary: "Try “Pending orders”, “Load pipeline”, “DC book”, “Inventory”, or “WhatsApp dispatch”.",
    };
  }

  const grade = extractGrade(text);
  const hasOrderWord = ORDER_INTENT_REGEX.test(q);
  const quantity = extractQuantity(text, Boolean(grade || hasOrderWord));

  if (/(bulk|quote|quotation|rate|दर|कोटेशन|बल्क)/i.test(q)) {
    return {
      intent: "bulk_quote",
      label: "Bulk Order Quote",
      summary: "Request competitive bulk RMC pricing",
      grade,
      quantity,
    };
  }
  if (/(track|mixer|\btm\b|where|kaha|kuthe|कुठे|कहाँ|ट्रैक|ट्रॅक)/i.test(q)) {
    return {
      intent: "track_order",
      label: "Track Transit Mixer",
      summary: "View live mixer ETA and GPS route",
    };
  }
  if (/(calc|volume|pour|planner|कैलकुलेटर|कॅल्क्युलेटर|हिसाब)/i.test(q)) {
    return {
      intent: "rmc_calculator",
      label: "RMC Calculator & Tools",
      summary: "Calculate slab/column concrete volume",
    };
  }
  if (/(nearby|plant|find|search|प्लांट|जवळचे|पास)/i.test(q)) {
    return {
      intent: "nearby_plants",
      label: "Nearby RMC Plants",
      summary: "Browse verified RMC plants near your site",
    };
  }
  if (/(my\s*order|history|past|माझे\s*ऑर्डर|मेरे\s*ऑर्डर)/i.test(q)) {
    return {
      intent: "my_orders",
      label: "My Orders",
      summary: "View active and past concrete orders",
    };
  }
  if (grade || quantity || hasOrderWord) {
    const detail = [grade, quantity ? `${quantity} m³` : null].filter(Boolean).join(" · ");
    return {
      intent: "new_order",
      label: detail ? `New Order (${detail})` : "New Concrete Order",
      summary: detail
        ? `Pre-fill ${detail} in the order builder`
        : "Start a new ready-mix concrete order",
      grade,
      quantity,
    };
  }

  return {
    intent: "unknown",
    label: "Command not recognized",
    summary: "Try “Order 15 m³ M25”, “Track mixer”, “RMC calculator”, or “Bulk quote”.",
  };
}

export const VOICE_PRESETS: Record<VoiceAudience, { id: string; text: string; lang: string }[]> = {
  customer: [
    { id: "c1", text: "Order 15 m3 M25 concrete", lang: "EN" },
    { id: "c2", text: "Track my transit mixer", lang: "EN" },
    { id: "c3", text: "M30 20 cum bulk quote", lang: "EN" },
    { id: "c4", text: "RMC calculator open karo", lang: "HI" },
    { id: "c5", text: "जवळचे RMC प्लांट दाखवा", lang: "MR" },
  ],
  owner: [
    { id: "o1", text: "Open Load Pipeline", lang: "EN" },
    { id: "o2", text: "Show pending orders", lang: "EN" },
    { id: "o3", text: "Open DC Book", lang: "EN" },
    { id: "o4", text: "WhatsApp dispatch status", lang: "EN" },
    { id: "o5", text: "स्टॉक आणि इन्व्हेंटरी दाखवा", lang: "MR" },
  ],
};
