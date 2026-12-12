// Razorpay Standard Checkout is web-only. Only the public live key is used.
export type RazorpayProof = {
  razorpay_order_id: string;
  razorpay_payment_id: string;
  razorpay_signature: string;
};
export type RazorpayLiveOrder = {
  provider: "razorpay";
  id: string;
  environment: string;
  amount_minor: number;
  currency: string;
  order_id: string;
  key_id: string;
};
type CheckoutOptions = {
  key: string; amount: number; currency: "INR"; order_id: string;
  name: string; description: string;
  handler: (proof: RazorpayProof) => void;
  modal: { confirm_close: boolean; ondismiss: () => void };
  theme: { color: string };
};
type RazorpayConstructor = new (options: CheckoutOptions) => {
  open(): void; close(): void; on(event: "payment.failed", handler: () => void): void;
};
let loading: Promise<RazorpayConstructor> | null = null;
function load(): Promise<RazorpayConstructor> {
  const browser = window as unknown as { Razorpay?: RazorpayConstructor };
  if (typeof browser.Razorpay === "function") return Promise.resolve(browser.Razorpay);
  if (loading) return loading;
  loading = new Promise<RazorpayConstructor>((resolve, reject) => {
    const script = document.createElement("script");
    script.src = "https://checkout.razorpay.com/v1/checkout.js";
    script.async = true;
    const timer = window.setTimeout(() => fail(), 15000);
    const fail = () => {
      window.clearTimeout(timer);
      script.remove();
      reject(new Error("Razorpay checkout could not load. Resume the existing order."));
    };
    script.onerror = fail;
    script.onload = () => {
      window.clearTimeout(timer);
      typeof browser.Razorpay === "function" ? resolve(browser.Razorpay) : fail();
    };
    document.head.appendChild(script);
  }).catch(error => { loading = null; throw error; });
  return loading;
}

export async function openRazorpayLive(
  order: RazorpayLiveOrder,
  onFailed: () => void,
  active: () => boolean,
): Promise<RazorpayProof | null> {
  if (window.location.origin !== "https://trackmyrmc.com" ||
      order.environment !== "production" || order.currency !== "INR" ||
      !/^rzp_live_[A-Za-z0-9]+$/.test(order.key_id) ||
      !/^order_[A-Za-z0-9]+$/.test(order.order_id) ||
      !Number.isSafeInteger(order.amount_minor) || order.amount_minor < 100) {
    throw new Error("Invalid production Razorpay order");
  }
  const Razorpay = await load();
  if (!active()) return null;
  return new Promise((resolve, reject) => {
    let settled = false;
    const finish = (value: RazorpayProof | null, error?: Error) => {
      if (settled) return;
      settled = true;
      error ? reject(error) : resolve(value);
    };
    const checkout = new Razorpay({
      key: order.key_id, amount: order.amount_minor, currency: "INR",
      order_id: order.order_id, name: "TrackMyRMC",
      description: "Prepaid commercial package", theme: { color: "#3B82F6" },
      modal: { confirm_close: true, ondismiss: () => finish(null) },
      handler: proof => {
        if (!proof || proof.razorpay_order_id !== order.order_id ||
            !/^pay_[A-Za-z0-9]+$/.test(proof.razorpay_payment_id) ||
            !/^[0-9a-fA-F]{64}$/.test(proof.razorpay_signature)) {
          finish(null, new Error("Unexpected checkout response; check the existing payment"));
        } else {
          finish(proof);
        }
      },
    });
    checkout.on("payment.failed", () => { if (!settled && active()) onFailed(); });
    try { checkout.open(); }
    catch { finish(null, new Error("Razorpay checkout could not open")); }
  });
}
