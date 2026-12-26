#!/usr/bin/env bash
set -euo pipefail

: "${RELEASE_SHA:?RELEASE_SHA is required}"
[[ "$RELEASE_SHA" =~ ^[0-9a-f]{40}$ ]] || { echo 'Invalid release SHA' >&2; exit 1; }
# The recovery timer and deployments must never rewrite app.env concurrently.
# Take the lock before changing certificates, binaries, or runtime credentials.
install -d -m 0755 /run/lock
exec 200>/run/lock/trackmyrmc-production.lock
flock -x 200

REGION="ap-south-1"
BUCKET="trackmyrmc-prod-artifacts-260234292958-ap-south-1"
RDS_SECRET="arn:aws:secretsmanager:ap-south-1:260234292958:secret:rds!db-725487fe-ba11-4b7a-acdd-6c60010aa20f-CdtJlW"
APP_SECRET="trackmyrmc/app-runtime"

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq nginx curl ca-certificates jq unzip certbot openssl postgresql-client >/dev/null

if ! command -v aws >/dev/null 2>&1; then
  curl -fsSL https://awscli.amazonaws.com/v2/install.sh | bash -s -- --system
fi

id -u trackmyrmc >/dev/null 2>&1 || useradd --system --home /opt/trackmyrmc --shell /usr/sbin/nologin trackmyrmc
secure_release_directory() {
  local directory="$1"
  if [[ -L "$directory" ]]; then
    echo "Unexpected symlink at release directory: $directory" >&2
    return 1
  fi
  mkdir -p -- "$directory"
  chown -h root:root -- "$directory"
  chmod 0755 -- "$directory"
}

# Existing installations may still grant the service account write access.
# Secure each parent before creating or inspecting files beneath it.
secure_release_directory /opt/trackmyrmc
secure_release_directory /opt/trackmyrmc/releases
secure_release_directory /opt/trackmyrmc/release-tools
RELEASE_STAGE="$(mktemp -d /opt/trackmyrmc/.release-stage.XXXXXX)"
APP_ENV_TMP=""
cleanup_release_stage() {
  rm -rf -- "$RELEASE_STAGE"
  if [[ -n "$APP_ENV_TMP" ]]; then
    rm -f -- "$APP_ENV_TMP"
  fi
}
trap cleanup_release_stage EXIT

# Obtain a certificate only when absent; routine deploys keep HTTPS online.
if [ ! -s /etc/letsencrypt/live/trackmyrmc.com/fullchain.pem ] || [ ! -s /etc/letsencrypt/live/trackmyrmc.com/privkey.pem ]; then
# Bootstrap HTTP virtual host for ACME HTTP-01 validation.
install -d -m 0755 /var/www/certbot/.well-known/acme-challenge
cat > /etc/nginx/sites-available/trackmyrmc <<'NGINX_BOOTSTRAP'
server {
    access_log off;
    listen 80 default_server;
    listen [::]:80 default_server;
    server_name trackmyrmc.com _;

    location ^~ /.well-known/acme-challenge/ {
        root /var/www/certbot;
        default_type text/plain;
        try_files $uri =404;
    }

    location = /healthz {
        default_type text/plain;
        return 200 "ok";
    }

    # Only ACME and the static health marker are available before TLS.
    location / {
        return 503;
    }
}
NGINX_BOOTSTRAP

rm -f /etc/nginx/sites-enabled/default
ln -sf /etc/nginx/sites-available/trackmyrmc /etc/nginx/sites-enabled/trackmyrmc
nginx -t
systemctl enable nginx
systemctl restart nginx

# Obtain/renew a publicly trusted certificate through the existing proxied HTTP origin.
certbot certonly --webroot -w /var/www/certbot \
    --non-interactive --agree-tos --register-unsafely-without-email \
    --keep-until-expiring --cert-name trackmyrmc.com \
    -d trackmyrmc.com
fi

test -s /etc/letsencrypt/live/trackmyrmc.com/fullchain.pem
test -s /etc/letsencrypt/live/trackmyrmc.com/privkey.pem

install -d -m 0755 /etc/letsencrypt/renewal-hooks/deploy
cat > /etc/letsencrypt/renewal-hooks/deploy/reload-nginx <<'HOOK'
#!/bin/sh
systemctl reload nginx
HOOK
chmod 0755 /etc/letsencrypt/renewal-hooks/deploy/reload-nginx

cat > /etc/nginx/sites-available/trackmyrmc <<'NGINX'
# Reviewed against https://www.cloudflare.com/ips-v4 and /ips-v6.
# Only a socket peer in these networks can establish a visitor address.
set_real_ip_from 173.245.48.0/20;
set_real_ip_from 103.21.244.0/22;
set_real_ip_from 103.22.200.0/22;
set_real_ip_from 103.31.4.0/22;
set_real_ip_from 141.101.64.0/18;
set_real_ip_from 108.162.192.0/18;
set_real_ip_from 190.93.240.0/20;
set_real_ip_from 188.114.96.0/20;
set_real_ip_from 197.234.240.0/22;
set_real_ip_from 198.41.128.0/17;
set_real_ip_from 162.158.0.0/15;
set_real_ip_from 104.16.0.0/13;
set_real_ip_from 104.24.0.0/14;
set_real_ip_from 172.64.0.0/13;
set_real_ip_from 131.0.72.0/22;
set_real_ip_from 2400:cb00::/32;
set_real_ip_from 2606:4700::/32;
set_real_ip_from 2803:f800::/32;
set_real_ip_from 2405:b500::/32;
set_real_ip_from 2405:8100::/32;
set_real_ip_from 2a06:98c0::/29;
set_real_ip_from 2c0f:f248::/32;
# Request paths and referrers can contain trip signatures or provider return data.
log_format trackmyrmc_safe '$request_method $status $body_bytes_sent $request_time';
real_ip_header CF-Connecting-IP;
real_ip_recursive off;
limit_req_zone $binary_remote_addr zone=privileged_auth:10m rate=10r/m;
limit_req_zone $binary_remote_addr zone=public_auth:10m rate=60r/m;

# HTTP remains available for ACME renewal; all application traffic uses HTTPS.
server {
    access_log /var/log/nginx/access.log trackmyrmc_safe;
    listen 80 default_server;
    listen [::]:80 default_server;
    server_name trackmyrmc.com _;

    location ^~ /.well-known/acme-challenge/ {
        root /var/www/certbot;
        default_type text/plain;
        try_files $uri =404;
    }

    location / {
        return 301 https://$host$request_uri;
    }
}

server {
    access_log /var/log/nginx/access.log trackmyrmc_safe;
    listen 443 ssl;
    listen [::]:443 ssl;
    server_name trackmyrmc.com;
    server_tokens off;

    ssl_certificate /etc/letsencrypt/live/trackmyrmc.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/trackmyrmc.com/privkey.pem;
    ssl_protocols TLSv1.2 TLSv1.3;
    ssl_session_cache shared:TrackMyRMCTLS:10m;
    ssl_session_timeout 1d;
    ssl_session_tickets off;

    add_header Strict-Transport-Security "max-age=31536000" always;

    root /opt/trackmyrmc/frontend;
    index index.html;

    location = /healthz {
        default_type text/plain;
        return 200 "ok";
    }

    # Admin dashboard is a separately built SPA mounted under /admin/.
    location = /admin {
        return 301 /admin/;
    }

    location = /admin/ {
        # Use root + an explicit file lookup. An alias to index.html makes
        # Nginx's index module append a second "index.html" and return HTTP 500.
        root /opt/trackmyrmc/admin-web;
        try_files /index.html =404;
        add_header Cache-Control "no-cache, no-store, must-revalidate";
        add_header Strict-Transport-Security "max-age=31536000" always;
        add_header X-Content-Type-Options "nosniff" always;
        add_header X-Frame-Options "DENY" always;
        add_header Referrer-Policy "no-referrer" always;
        add_header Content-Security-Policy "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self' https://trackmyrmc.com; base-uri 'none'; form-action 'self'; frame-ancestors 'none'" always;

    }

    location ^~ /admin/assets/ {
        alias /opt/trackmyrmc/admin-web/assets/;
        add_header Strict-Transport-Security "max-age=31536000" always;
        add_header X-Content-Type-Options "nosniff" always;
        add_header X-Frame-Options "DENY" always;
        add_header Referrer-Policy "no-referrer" always;
        add_header Content-Security-Policy "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self' https://trackmyrmc.com; base-uri 'none'; form-action 'self'; frame-ancestors 'none'" always;

        expires 1y;
        add_header Cache-Control "public, max-age=31536000, immutable";
    }

    # Legacy plant-staff deep links now use the Expo route prefix.
    location ~ ^/admin/(orders|fleet|more)/?$ {
        return 308 /plant-admin/$1$is_args$args;
    }

    location /admin/ {
        # The alias maps dashboard files directly; missing files naturally 404.
        alias /opt/trackmyrmc/admin-web/;
        add_header Strict-Transport-Security "max-age=31536000" always;
        add_header X-Content-Type-Options "nosniff" always;
        add_header X-Frame-Options "DENY" always;
        add_header Referrer-Policy "no-referrer" always;
        add_header Content-Security-Policy "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self' https://trackmyrmc.com; base-uri 'none'; form-action 'self'; frame-ancestors 'none'" always;
        add_header Cache-Control "no-store" always;

    }

    location ~ ^/api/(admin/auth|authority/auth)(/|$) {
        limit_req zone=privileged_auth burst=10 nodelay;
        limit_req_status 429;
        add_header Cache-Control "no-store" always;
        add_header Strict-Transport-Security "max-age=31536000" always;
        add_header X-Content-Type-Options "nosniff" always;
        proxy_pass http://127.0.0.1:8000;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-For $remote_addr;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header CF-Connecting-IP "";
    }

    location ~ ^/api/(auth|staff/auth|account-deletion)(/|$) {
        limit_req zone=public_auth burst=20 nodelay;
        limit_req_status 429;
        add_header Cache-Control "no-store" always;
        add_header Strict-Transport-Security "max-age=31536000" always;
        add_header X-Content-Type-Options "nosniff" always;
        proxy_pass http://127.0.0.1:8000;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-For $remote_addr;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header CF-Connecting-IP "";
    }

    location /api/ {
        add_header Strict-Transport-Security "max-age=31536000" always;
        add_header X-Content-Type-Options "nosniff" always;
        proxy_pass http://127.0.0.1:8000;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-For $remote_addr;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header CF-Connecting-IP "";
        proxy_read_timeout 120s;
    }

    location = /health {
        add_header Strict-Transport-Security "max-age=31536000" always;
        add_header X-Content-Type-Options "nosniff" always;
        proxy_pass http://127.0.0.1:8000/health;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-For $remote_addr;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header CF-Connecting-IP "";
    }

    location = /.well-known/assetlinks.json {
        proxy_pass http://127.0.0.1:8000/.well-known/assetlinks.json;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
    }

    location = /kyc/return {
        proxy_pass http://127.0.0.1:8000/kyc/return;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
    }

    # A location-level add_header stops inheritance of the server-level HSTS
    # on Nginx versions without add_header_inherit. Keep mandatory security
    # headers explicit on both the app shell and hashed assets.
    location = /sitemap.xml {
        root /opt/trackmyrmc/frontend;
        try_files $uri =404;
    }

    location = /robots.txt {
        root /opt/trackmyrmc/frontend;
        try_files $uri =404;
    }

    location /_expo/static/ {
        try_files $uri =404;
        expires 1y;
        add_header Cache-Control "public, max-age=31536000, immutable";
        add_header Strict-Transport-Security "max-age=31536000" always;
        add_header X-Content-Type-Options "nosniff" always;
        add_header X-Frame-Options "DENY" always;
        add_header Referrer-Policy "no-referrer" always;
        add_header Content-Security-Policy "object-src 'none'; base-uri 'self'; frame-ancestors 'none'" always;
    }

    location / {
        try_files $uri $uri.html /index.html;
        add_header Cache-Control "no-cache, no-store, must-revalidate" always;
        add_header Strict-Transport-Security "max-age=31536000" always;
        add_header X-Content-Type-Options "nosniff" always;
        add_header X-Frame-Options "DENY" always;
        add_header Referrer-Policy "no-referrer" always;
        # Minimal web-app CSP; do not impose Admin's script-src restrictions on Expo.
        add_header Content-Security-Policy "object-src 'none'; base-uri 'self'; frame-ancestors 'none'" always;
    }
}
NGINX

nginx -t

systemctl enable nginx
systemctl restart nginx

APP_JSON="$(aws secretsmanager get-secret-value --secret-id "$APP_SECRET" --query SecretString --output text)"
printf '%s' "$APP_JSON" | jq -e '
  (.JWT_SECRET | type == "string" and length >= 64) and
  (.TOTP_ENCRYPTION_ACTIVE_KEY_ID | type == "string" and test("^[a-zA-Z0-9_]{1,32}$")) and
  (.TOTP_ENCRYPTION_KEYS | type == "string" and test("^[a-zA-Z0-9_]{1,32}=[0-9a-fA-F]{64}(,[a-zA-Z0-9_]{1,32}=[0-9a-fA-F]{64})*$")) and
  (.TOTP_ENCRYPTION_ACTIVE_KEY_ID as $active |
    (.TOTP_ENCRYPTION_KEYS | split(",") | map(split("=")[0])) as $ids |
    (($ids | unique | length) == ($ids | length)) and ($ids | index($active) != null)) and
  (.OTP_PEPPER | type == "string" and length >= 32) and
  (.META_WHATSAPP_TOKEN | type == "string" and length > 0) and
  (.META_PHONE_NUMBER_ID | type == "string" and length > 0) and
  (.META_WABA_ID | type == "string" and length > 0) and
  (.EMAIL_API_KEY | type == "string" and length > 0) and
  (.EMAIL_FROM_ADDRESS | type == "string" and length > 0) and
  (if (.PLAY_REVIEW_ACCESS_CODE // "") == "" then true else ((.PLAY_REVIEW_ACCESS_CODE | type) == "string" and (.PLAY_REVIEW_ACCESS_CODE | test("^[0-9]{6}$"))) end) and
  (.DB_NAME == "trackmyrmc")
' >/dev/null || {
  echo "Required production runtime fields are missing or invalid; refusing release." >&2
  exit 1
}
DB_NAME="$(printf '%s' "$APP_JSON" | jq -r '.DB_NAME // "trackmyrmc"')"
if [[ ! "$DB_NAME" =~ ^[A-Za-z0-9_]+$ ]]; then
  echo "DB_NAME contains unsupported characters; refusing deployment." >&2
  exit 1
fi

# Do not cut production data over to a different database as a side effect of
# a web/backend release. Until the database parity/backup gate is completed,
# preserve the database already configured by the running release.
CURRENT_DB_NAME=""
if [ -r /etc/trackmyrmc/app.env ]; then
  CURRENT_DB_NAME="$(python3 - /etc/trackmyrmc/app.env <<'PY'
import sys
from urllib.parse import urlsplit, unquote
with open(sys.argv[1], encoding="utf-8") as f:
    values = [line.split("=", 1)[1].strip() for line in f if line.startswith("DATABASE_URL=")]
if len(values) != 1:
    sys.exit("Expected exactly one DATABASE_URL")
parsed = urlsplit(values[0].strip("\\\"'"))
if parsed.scheme not in ("postgres", "postgresql") or not parsed.hostname:
    sys.exit("Malformed existing DATABASE_URL; refusing deployment")
name = unquote(parsed.path.lstrip("/"))
if not name or any(ch in name for ch in ("/", ":", "%", '"')):
    sys.exit("Invalid existing database name; refusing deployment")
print(name)
PY
)"
fi
# Production database cutovers are NEVER authorized through a web release flag.
# Reconcile data and migrations out of band, after isolated restore evidence.
if [[ -n "$CURRENT_DB_NAME" && "$CURRENT_DB_NAME" != "$DB_NAME" ]]; then
  echo "Database cutover is blocked: runtime currently uses '$CURRENT_DB_NAME' while secret DB_NAME is '$DB_NAME'. Preserving '$CURRENT_DB_NAME' until a verified backup and data/migration parity check authorizes cutover."
  DB_NAME="$CURRENT_DB_NAME"
fi

# Install the official regional Amazon RDS trust anchors before constructing a
# production database URI. System CA validation authenticates the HTTPS origin;
# PostgreSQL must then authenticate BOTH the issuer and the RDS hostname.
# A missing/invalid certificate is a hard deployment failure, not a downgrade.
RDS_CA_FILE="/etc/trackmyrmc/rds-ca-bundle.pem"
# The backend service must be able to traverse this directory to read the CA.
install -d -o root -g trackmyrmc -m 0750 /etc/trackmyrmc
RDS_CA_TMP="$(mktemp /etc/trackmyrmc/.rds-ca-bundle.XXXXXX)"
if ! curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 --max-time 30 \
  "https://truststore.pki.rds.amazonaws.com/ap-south-1/ap-south-1-bundle.pem" \
  --output "$RDS_CA_TMP" \
  || ! openssl x509 -in "$RDS_CA_TMP" -noout -checkend 0 >/dev/null 2>&1; then
  rm -f "$RDS_CA_TMP"
  echo "RDS trust bundle download/validation failed; refusing deployment" >&2
  exit 1
fi
install -o root -g root -m 0644 "$RDS_CA_TMP" "$RDS_CA_FILE"
rm -f "$RDS_CA_TMP"
if ! runuser -u trackmyrmc -- test -r "$RDS_CA_FILE"; then
  echo "Backend service cannot read the RDS trust bundle; refusing deployment" >&2
  exit 1
fi

DB_JSON="$(aws secretsmanager get-secret-value --secret-id "$RDS_SECRET" --query SecretString --output text)"
DATABASE_URL="$(printf '%s' "$DB_JSON" | TRACKMYRMC_DB_NAME="$DB_NAME" python3 -c '
import json
import os
import sys
from urllib.parse import quote, urlencode

credentials = json.load(sys.stdin)
username = quote(credentials["username"], safe="")
password = quote(credentials["password"], safe="")
database = quote(os.environ["TRACKMYRMC_DB_NAME"], safe="")
query = urlencode({
    "sslmode": "verify-full",
    "sslrootcert": "/etc/trackmyrmc/rds-ca-bundle.pem",
})
print("postgres://{}:{}@trackmyrmc-postgres.cf8mmcwuuinx.ap-south-1.rds.amazonaws.com:5432/{}?{}".format(
    username, password, database, query
))
')"

# Validate the generated connection string without exposing credentials.
TRACKMYRMC_DATABASE_URL="$DATABASE_URL" TRACKMYRMC_EXPECTED_DB_NAME="$DB_NAME" python3 - <<'PY'
import os
from urllib.parse import urlsplit, unquote, parse_qs
url = os.environ["TRACKMYRMC_DATABASE_URL"]
parsed = urlsplit(url)
name = unquote(parsed.path.lstrip("/"))
if (parsed.scheme not in ("postgres", "postgresql")
        or parsed.hostname != "trackmyrmc-postgres.cf8mmcwuuinx.ap-south-1.rds.amazonaws.com"
        or parsed.port != 5432 or not parsed.username or not parsed.password
        or parsed.fragment
        or parse_qs(parsed.query, keep_blank_values=True) != {
            "sslmode": ["verify-full"],
            "sslrootcert": ["/etc/trackmyrmc/rds-ca-bundle.pem"],
        }
        or not os.path.isfile("/etc/trackmyrmc/rds-ca-bundle.pem")
        or name != os.environ["TRACKMYRMC_EXPECTED_DB_NAME"]
        or any(ch in url for ch in ('"', "'", "\\n", "\\r"))):
    raise SystemExit("Invalid PostgreSQL connection configuration; deployment blocked")
# Verify the live server's certificate chain, hostname, and current managed
# database secret BEFORE replacing application binaries or writing app.env.
# Never pass a connection URL or password on a process command line.
import subprocess
# Isolate the probe from inherited libpq settings. An empty PGSERVICE still
# requests a service lookup and causes libpq to abort before connecting.
environment = {key: value for key, value in os.environ.items() if not key.startswith(("PG", "TRACKMYRMC_"))}
environment.update(PGHOST=parsed.hostname, PGPORT="5432",
                   PGDATABASE=name, PGUSER=unquote(parsed.username),
                   PGPASSWORD=unquote(parsed.password), PGSSLMODE="verify-full",
                   PGSSLROOTCERT="/etc/trackmyrmc/rds-ca-bundle.pem",
                   PGCONNECT_TIMEOUT="8",
                   PGOPTIONS="-c default_transaction_read_only=on -c statement_timeout=5000")
try:
    probe = subprocess.run(
        ["psql", "--no-psqlrc", "-X", "-w", "-A", "-t", "-q",
         "-v", "ON_ERROR_STOP=1", "-c", "SELECT 1"],
        env=environment, capture_output=True, text=True, timeout=15, check=False)
except (OSError, subprocess.SubprocessError):
    raise SystemExit("RDS verified TLS preflight unavailable; deployment blocked") from None
if probe.returncode != 0 or probe.stdout.strip() != "1":
    raise SystemExit("RDS verified TLS preflight failed; deployment blocked")
PY

JWT_SECRET="$(printf '%s' "$APP_JSON" | jq -r '.JWT_SECRET')"
OTP_PEPPER="$(printf '%s' "$APP_JSON" | jq -r '.OTP_PEPPER')"
TOTP_ENCRYPTION_ACTIVE_KEY_ID="$(printf '%s' "$APP_JSON" | jq -r '.TOTP_ENCRYPTION_ACTIVE_KEY_ID')"
TOTP_ENCRYPTION_KEYS="$(printf '%s' "$APP_JSON" | jq -r '.TOTP_ENCRYPTION_KEYS')"
META_TOKEN="$(printf '%s' "$APP_JSON" | jq -r '.META_WHATSAPP_TOKEN // empty')"
META_PHONE="$(printf '%s' "$APP_JSON" | jq -r '.META_PHONE_NUMBER_ID // empty')"
META_WABA="$(printf '%s' "$APP_JSON" | jq -r '.META_WABA_ID // empty')"
EMAIL_KEY="$(printf '%s' "$APP_JSON" | jq -r '.EMAIL_API_KEY // empty')"
EMAIL_FROM="$(printf '%s' "$APP_JSON" | jq -r '.EMAIL_FROM_ADDRESS // "noreply@trackmyrmc.com"')"
META_GRAPH_API_VERSION="$(printf '%s' "$APP_JSON" | jq -r '.META_GRAPH_API_VERSION // "v26.0"')"
PLAY_SIGNING_SHA256="$(printf '%s' "$APP_JSON" | jq -r '.PLAY_SIGNING_SHA256 // empty')"
PLAY_REVIEW_ACCESS_CODE="$(printf '%s' "$APP_JSON" | jq -r '.PLAY_REVIEW_ACCESS_CODE // empty')"
GOOGLE_PLACES_API_KEY="$(printf '%s' "$APP_JSON" | jq -r '.GOOGLE_PLACES_API_KEY // empty')"
# A single existing Secrets Manager key controls the native worker. Existing
# production releases remain fail-closed unless explicitly approved/activated.
NATIVE_AUTOMATION_WORKER_ENABLED="$(printf '%s' "$APP_JSON" | jq -er '
  (.NATIVE_AUTOMATION_WORKER_ENABLED // false)
  | if type == "boolean" then tostring else error("Invalid native automation worker flag") end
')"
# Platform support follow-ups require BOTH flags. Neither boolean may be
# inferred from the existing plant-scoped automation switch alone.
NATIVE_SUPPORT_AUTOMATION_ENABLED="$(printf '%s' "$APP_JSON" | jq -er '
  (.NATIVE_SUPPORT_AUTOMATION_ENABLED // false)
  | if type == "boolean" then tostring else error("Invalid native support automation flag") end
')"
# Provisional requests expire even if the optional in-app reminder worker is off.
TRACKMYRMC_PROVISIONAL_REMINDERS_ENABLED="$(printf '%s' "$APP_JSON" | jq -er '(.TRACKMYRMC_PROVISIONAL_REMINDERS_ENABLED // false) | if type == "boolean" then tostring else error("Invalid provisional reminder flag") end')"
TRACKMYRMC_PROVISIONAL_TTL_HOURS="$(printf '%s' "$APP_JSON" | jq -er '(.TRACKMYRMC_PROVISIONAL_TTL_HOURS // 168) | if type == "number" and floor == . and . >= 24 and . <= 720 then tostring else error("Invalid provisional expiry") end')"
TRACKMYRMC_PROVISIONAL_REMINDER_HOURS="$(printf '%s' "$APP_JSON" | jq -er '(.TRACKMYRMC_PROVISIONAL_REMINDER_HOURS // 24) | if type == "number" and floor == . and . >= 1 and . <= 720 then tostring else error("Invalid provisional reminder interval") end')"
# DigiLocker activation is opt-in, environment-scoped and uses different
# credentials for Test versus Live. Generic KYC_API_KEY values are NOT fallback.
TRACKMYRMC_KYC_ENABLED="$(printf '%s' "$APP_JSON" | jq -r '.TRACKMYRMC_KYC_ENABLED // "false" | tostring')"
TRACKMYRMC_KYC_ENV="$(printf '%s' "$APP_JSON" | jq -r '.TRACKMYRMC_KYC_ENV // "disabled"')"
TRACKMYRMC_KYC_LIVE_APPROVED="$(printf '%s' "$APP_JSON" | jq -r '.TRACKMYRMC_KYC_LIVE_APPROVED // "false" | tostring')"
SANDBOX_KYC_API_KEY=
SANDBOX_KYC_API_SECRET=
LIVE_KYC_API_KEY=
LIVE_KYC_API_SECRET=
[[ "$TRACKMYRMC_KYC_ENABLED" == 'true' || "$TRACKMYRMC_KYC_ENABLED" == 'false' ]] || { echo 'Invalid DigiLocker feature switch' >&2; exit 1; }
[[ "$TRACKMYRMC_KYC_LIVE_APPROVED" == 'true' || "$TRACKMYRMC_KYC_LIVE_APPROVED" == 'false' ]] || { echo 'Invalid DigiLocker live approval' >&2; exit 1; }
if [[ "$TRACKMYRMC_KYC_ENABLED" == 'true' ]]; then
  case "$TRACKMYRMC_KYC_ENV" in
    sandbox)
      SANDBOX_KYC_API_KEY="$(printf '%s' "$APP_JSON" | jq -r '.SANDBOX_KYC_API_KEY // empty')"
      SANDBOX_KYC_API_SECRET="$(printf '%s' "$APP_JSON" | jq -r '.SANDBOX_KYC_API_SECRET // empty')"
      KYC_SELECTED_KEY="$SANDBOX_KYC_API_KEY"
      KYC_SELECTED_SECRET="$SANDBOX_KYC_API_SECRET"
      ;;
    live)
      [[ "$TRACKMYRMC_KYC_LIVE_APPROVED" == 'true' ]] || { echo 'Live DigiLocker approval is missing' >&2; exit 1; }
      LIVE_KYC_API_KEY="$(printf '%s' "$APP_JSON" | jq -r '.LIVE_KYC_API_KEY // empty')"
      LIVE_KYC_API_SECRET="$(printf '%s' "$APP_JSON" | jq -r '.LIVE_KYC_API_SECRET // empty')"
      KYC_SELECTED_KEY="$LIVE_KYC_API_KEY"
      KYC_SELECTED_SECRET="$LIVE_KYC_API_SECRET"
      ;;
    *) echo 'Invalid DigiLocker environment; expected sandbox or approved live' >&2; exit 1 ;;
  esac
  KYC_REDIRECT="$(printf '%s' "$APP_JSON" | jq -r '.KYC_REDIRECT_URL // empty')"
  [[ "$KYC_REDIRECT" == 'https://trackmyrmc.com/kyc/return' ]] || { echo 'Invalid registered KYC redirect URL' >&2; exit 1; }
  [[ -n "$KYC_SELECTED_KEY" && -n "$KYC_SELECTED_SECRET" ]] || { echo 'Missing environment-specific DigiLocker credentials' >&2; exit 1; }
  for value in "$KYC_SELECTED_KEY" "$KYC_SELECTED_SECRET"; do
    [[ "$value" =~ ^[A-Za-z0-9_./+=:@-]+$ ]] || { echo 'KYC credential has invalid encoding' >&2; exit 1; }
  done
fi


# Independent, fail-closed Meta provider release switches. Secrets Manager flags
# may be JSON booleans or literal "true"/"false"; nothing is enabled by default.
read_provider_flag() {
  local key="$1"
  printf '%s' "$APP_JSON" | jq -er --arg key "$key" '
    (.[$key] // false)
    | if type == "boolean" then tostring
      elif type == "string" and (. == "true" or . == "false") then .
      else error("Invalid provider activation flag") end
  '
}
DISPATCH_WHATSAPP_ENABLED="$(read_provider_flag DISPATCH_WHATSAPP_ENABLED)"
DISPATCH_WHATSAPP_MARKETING_ENABLED="$(read_provider_flag DISPATCH_WHATSAPP_MARKETING_ENABLED)"
ADMIN_MARKETING_SEND_ENABLED="$(read_provider_flag ADMIN_MARKETING_SEND_ENABLED)"
ADMIN_WHATSAPP_REPLIES_ENABLED="$(read_provider_flag ADMIN_WHATSAPP_REPLIES_ENABLED)"
META_SECONDARY_SENDER_ENABLED="$(read_provider_flag META_SECONDARY_SENDER_ENABLED)"
META_SECONDARY_WABA_ID="$(printf '%s' "$APP_JSON" | jq -er '(.META_SECONDARY_WABA_ID // "") | if type == "string" then . else error("Invalid secondary WABA ID") end')"
META_SECONDARY_PHONE_NUMBER_ID="$(printf '%s' "$APP_JSON" | jq -er '(.META_SECONDARY_PHONE_NUMBER_ID // "") | if type == "string" then . else error("Invalid secondary phone ID") end')"
for id in "$META_SECONDARY_WABA_ID" "$META_SECONDARY_PHONE_NUMBER_ID"; do
  [[ -z "$id" || "$id" =~ ^[0-9]{1,32}$ ]] || {
    echo "Invalid secondary Meta sender ID" >&2; exit 1;
  }
done
if [[ "$META_SECONDARY_SENDER_ENABLED" == "true" ]]; then
  [[ -n "$META_TOKEN" && "$META_PHONE" =~ ^[0-9]{1,32}$ && "$META_WABA" =~ ^[0-9]{1,32}$ && -n "$META_SECONDARY_WABA_ID" && -n "$META_SECONDARY_PHONE_NUMBER_ID" ]] || {
    echo "Both Meta sender pairs and shared token required" >&2; exit 1;
  }
  [[ "$(printf '%s\n' "$META_PHONE" "$META_WABA" "$META_SECONDARY_WABA_ID" "$META_SECONDARY_PHONE_NUMBER_ID" | sort -u | wc -l)" -eq 4 ]] || {
    echo "Meta WABA and phone IDs must be distinct" >&2; exit 1;
  }
fi
META_APP_SECRET="$(printf '%s' "$APP_JSON" | jq -r '.META_APP_SECRET // empty')"
META_WEBHOOK_VERIFY_TOKEN="$(printf '%s' "$APP_JSON" | jq -r '.META_WEBHOOK_VERIFY_TOKEN // empty')"
META_OTP_TEMPLATE_NAME="$(printf '%s' "$APP_JSON" | jq -er '(.META_OTP_TEMPLATE_NAME // "") | if type == "string" then . else error("Invalid OTP template name") end')"
META_DISPATCH_TEMPLATE_NAME="$(printf '%s' "$APP_JSON" | jq -r '.META_DISPATCH_TEMPLATE_NAME // empty')"
META_MARKETING_TEMPLATE_NAME="$(printf '%s' "$APP_JSON" | jq -r '.META_MARKETING_TEMPLATE_NAME // empty')"
META_DISPATCH_TEMPLATE_LOCALE="$(printf '%s' "$APP_JSON" | jq -r '.META_DISPATCH_TEMPLATE_LOCALE // "en_US"')"
META_MARKETING_TEMPLATE_LOCALE="$(printf '%s' "$APP_JSON" | jq -r '.META_MARKETING_TEMPLATE_LOCALE // "en_US"')"
META_ADMIN_MARKETING_LOCALE="$(printf '%s' "$APP_JSON" | jq -r '.META_ADMIN_MARKETING_LOCALE // "en_US"')"

# Reject unsafe EnvironmentFile values even while workers are disabled.
[[ -z "$META_APP_SECRET" || "$META_APP_SECRET" =~ ^[a-fA-F0-9]{32,128}$ ]] || {
  echo "Invalid Meta application secret encoding" >&2; exit 1;
}
[[ -z "$META_WEBHOOK_VERIFY_TOKEN" || "$META_WEBHOOK_VERIFY_TOKEN" =~ ^[A-Za-z0-9_.+=:-]{32,256}$ ]] || {
  echo "Invalid Meta webhook verification token encoding" >&2; exit 1;
}
for name in "$META_OTP_TEMPLATE_NAME" "$META_DISPATCH_TEMPLATE_NAME" "$META_MARKETING_TEMPLATE_NAME"; do
  [[ -z "$name" || "$name" =~ ^[a-z0-9_]{1,120}$ ]] || {
    echo "Invalid Meta template identifier" >&2; exit 1;
  }
done
for locale in "$META_DISPATCH_TEMPLATE_LOCALE" "$META_MARKETING_TEMPLATE_LOCALE" "$META_ADMIN_MARKETING_LOCALE"; do
  [[ "$locale" =~ ^[a-z]{2}(_[A-Z]{2})?$ ]] || {
    echo "Invalid Meta template locale" >&2; exit 1;
  }
done
if [[ "$DISPATCH_WHATSAPP_ENABLED" == "true" || "$ADMIN_MARKETING_SEND_ENABLED" == "true" || "$DISPATCH_WHATSAPP_MARKETING_ENABLED" == "true" || "$ADMIN_WHATSAPP_REPLIES_ENABLED" == "true" ]]; then
  # HMAC and status receipts must work before any production send is allowed.
  [[ -n "$META_APP_SECRET" && -n "$META_WEBHOOK_VERIFY_TOKEN" ]] || {
    echo "Meta webhook signing/verification configuration required" >&2; exit 1;
  }
  [[ -n "$META_TOKEN" && "$META_PHONE" =~ ^[0-9]+$ && "$META_WABA" =~ ^[0-9]+$ ]] || {
    echo "Meta sender credentials are not configured" >&2; exit 1;
  }
fi
if [[ "$DISPATCH_WHATSAPP_ENABLED" == "true" && -z "$META_DISPATCH_TEMPLATE_NAME" ]]; then
  echo "Approved dispatch Utility template name required" >&2; exit 1;
fi
if [[ "$DISPATCH_WHATSAPP_MARKETING_ENABLED" == "true" ]]; then
  [[ "$DISPATCH_WHATSAPP_ENABLED" == "true" && -n "$META_MARKETING_TEMPLATE_NAME" ]] || {
    echo "Dispatch promotional worker requires Utility worker and approved marketing template" >&2; exit 1;
  }
fi

# Central operator alerts: validate every explicit runtime key before writing systemd EnvironmentFile.
read_alert_field() {
  local key="$1" fallback="$2"
  printf '%s' "$APP_JSON" | jq -er --arg key "$key" --arg fallback "$fallback" '
    (.[$key] // $fallback) | if type == "string" then . else error("Invalid central alert configuration") end'
}
validate_central_alert() {
  local enabled="$1" recipient="$2" template="$3" locale="$4"
  [[ -z "$recipient" || "$recipient" =~ ^91[0-9]{10}$ ]] || { echo 'Invalid central alert recipient' >&2; exit 1; }
  [[ -z "$template" || "$template" =~ ^[a-z0-9_]{1,120}$ ]] || { echo 'Invalid central alert template' >&2; exit 1; }
  [[ "$locale" == "en_US" ]] || { echo 'Invalid central alert locale' >&2; exit 1; }
  if [[ "$enabled" == "true" ]]; then
    [[ -n "$recipient" && -n "$template" && -n "$META_APP_SECRET" && -n "$META_WEBHOOK_VERIFY_TOKEN" &&
       -n "$META_TOKEN" && "$META_PHONE" =~ ^[0-9]+$ && "$META_WABA" =~ ^[0-9]+$ ]] || {
      echo 'Central alert requires recipient, approved template, sender and signed webhook' >&2; exit 1;
    }
  fi
}
ADMIN_ORDER_ALERT_ENABLED="$(read_provider_flag ADMIN_ORDER_ALERT_ENABLED)"
ADMIN_ORDER_ALERT_TO="$(read_alert_field ADMIN_ORDER_ALERT_TO "")"
META_ADMIN_ORDER_TEMPLATE="$(read_alert_field META_ADMIN_ORDER_TEMPLATE "")"
META_ADMIN_ORDER_TEMPLATE_LOCALE="$(read_alert_field META_ADMIN_ORDER_TEMPLATE_LOCALE "en_US")"
validate_central_alert "$ADMIN_ORDER_ALERT_ENABLED" "$ADMIN_ORDER_ALERT_TO" "$META_ADMIN_ORDER_TEMPLATE" "$META_ADMIN_ORDER_TEMPLATE_LOCALE"
ADMIN_QUOTATION_ALERT_ENABLED="$(read_provider_flag ADMIN_QUOTATION_ALERT_ENABLED)"
ADMIN_QUOTATION_ALERT_TO="$(read_alert_field ADMIN_QUOTATION_ALERT_TO "")"
META_ADMIN_QUOTATION_TEMPLATE="$(read_alert_field META_ADMIN_QUOTATION_TEMPLATE "")"
META_ADMIN_QUOTATION_TEMPLATE_LOCALE="$(read_alert_field META_ADMIN_QUOTATION_TEMPLATE_LOCALE "en_US")"
validate_central_alert "$ADMIN_QUOTATION_ALERT_ENABLED" "$ADMIN_QUOTATION_ALERT_TO" "$META_ADMIN_QUOTATION_TEMPLATE" "$META_ADMIN_QUOTATION_TEMPLATE_LOCALE"
PLANT_OWNER_ALERT_WORKER_ENABLED="$(read_provider_flag PLANT_OWNER_ALERT_WORKER_ENABLED)"
PLANT_OWNER_ALERT_TO="$(read_alert_field PLANT_OWNER_ALERT_TO "")"
PLANT_OWNER_ALERT_TEMPLATE_NAME="$(read_alert_field PLANT_OWNER_ALERT_TEMPLATE_NAME "")"
PLANT_OWNER_ALERT_TEMPLATE_LOCALE="$(read_alert_field PLANT_OWNER_ALERT_TEMPLATE_LOCALE "en_US")"
validate_central_alert "$PLANT_OWNER_ALERT_WORKER_ENABLED" "$PLANT_OWNER_ALERT_TO" "$PLANT_OWNER_ALERT_TEMPLATE_NAME" "$PLANT_OWNER_ALERT_TEMPLATE_LOCALE"
ADMIN_EVENT_ALERT_ENABLED="$(read_provider_flag ADMIN_EVENT_ALERT_ENABLED)"
ADMIN_EVENT_ALERT_TO="$(read_alert_field ADMIN_EVENT_ALERT_TO "")"
META_ADMIN_UPDATE_TEMPLATE="$(read_alert_field META_ADMIN_UPDATE_TEMPLATE "")"
META_ADMIN_UPDATE_TEMPLATE_LOCALE="$(read_alert_field META_ADMIN_UPDATE_TEMPLATE_LOCALE "en_US")"
validate_central_alert "$ADMIN_EVENT_ALERT_ENABLED" "$ADMIN_EVENT_ALERT_TO" "$META_ADMIN_UPDATE_TEMPLATE" "$META_ADMIN_UPDATE_TEMPLATE_LOCALE"

aws s3 cp "s3://$BUCKET/backend-$RELEASE_SHA" "$RELEASE_STAGE/backend"
aws s3 cp "s3://$BUCKET/frontend-$RELEASE_SHA.tgz" "$RELEASE_STAGE/frontend.tgz"
aws s3 cp "s3://$BUCKET/source-$RELEASE_SHA.tgz" "$RELEASE_STAGE/source.tgz"
aws s3 cp "s3://$BUCKET/admin-web-$RELEASE_SHA.tgz" "$RELEASE_STAGE/admin-web.tgz"
chmod 0755 "$RELEASE_STAGE/backend"

install -d -m 0755 "$RELEASE_STAGE/frontend" "$RELEASE_STAGE/source" "$RELEASE_STAGE/admin-web"
tar --no-same-owner -xzf "$RELEASE_STAGE/frontend.tgz" -C "$RELEASE_STAGE/frontend" --strip-components=1
tar --no-same-owner -xzf "$RELEASE_STAGE/source.tgz" -C "$RELEASE_STAGE/source"
tar --no-same-owner -xzf "$RELEASE_STAGE/admin-web.tgz" -C "$RELEASE_STAGE/admin-web"
test -s "$RELEASE_STAGE/backend"
test -s "$RELEASE_STAGE/frontend/index.html"
test -s "$RELEASE_STAGE/admin-web/index.html"
test -f "$RELEASE_STAGE/source/backend/Cargo.toml"
test -f "$RELEASE_STAGE/source/frontend/package.json"
test -f "$RELEASE_STAGE/source/admin-web/package.json"

# Live DigiLocker activation must authenticate with the exact approved Live
# credentials before replacing any running binaries or systemd environment.
# This is NON-IDENTITY authentication only: the checker does not create a KYC
# session, send a customer OTP, or print tokens/credentials/provider bodies.
# A provider outage or rejected Live key must fail the deployment closed.
if [[ "$TRACKMYRMC_KYC_ENABLED" == "true" && "$TRACKMYRMC_KYC_ENV" == "live" ]]; then
  LIVE_KYC_PREFLIGHT="$RELEASE_STAGE/source/ops/release/verify-digilocker-credentials.py"
  test -f "$LIVE_KYC_PREFLIGHT" || { echo 'Live DigiLocker preflight script missing' >&2; exit 1; }
  TRACKMYRMC_KYC_ENV=live \
    TRACKMYRMC_KYC_LIVE_APPROVED=true \
    LIVE_KYC_API_KEY="$LIVE_KYC_API_KEY" \
    LIVE_KYC_API_SECRET="$LIVE_KYC_API_SECRET" \
    PYTHONDONTWRITEBYTECODE=1 python3 "$LIVE_KYC_PREFLIGHT" || {
      echo 'Live DigiLocker authentication rejected; preserving current deployment and KYC flags' >&2
      exit 1
    }
fi

# Install the lightweight, local-only RDS rotation health watch. No new AWS
# infrastructure is created. Secrets Manager is queried only if /health fails.
test -x "$(command -v psql)"
install -m 0755 "$RELEASE_STAGE/source/ops/release/recover-managed-rds-credential.py" \
    "$RELEASE_STAGE/recover-managed-rds-credential.py"
python3 -m py_compile "$RELEASE_STAGE/recover-managed-rds-credential.py"
mv -Tf -- "$RELEASE_STAGE/recover-managed-rds-credential.py" \
    /opt/trackmyrmc/release-tools/recover-managed-rds-credential.py
mv -Tf -- "$RELEASE_STAGE/backend" "/opt/trackmyrmc/releases/backend-$RELEASE_SHA"

cat > /etc/systemd/system/trackmyrmc-rds-recovery.service <<'ROTATION_SERVICE'
[Unit]
Description=TrackMyRMC RDS managed-secret rotation health recovery
After=network-online.target trackmyrmc-backend.service
Wants=network-online.target
ConditionPathExists=/etc/trackmyrmc/app.env

[Service]
Type=oneshot
User=root
UMask=0077
NoNewPrivileges=true
PrivateTmp=true
ProtectHome=true
ExecStart=/usr/bin/python3 /opt/trackmyrmc/release-tools/recover-managed-rds-credential.py
ROTATION_SERVICE

cat > /etc/systemd/system/trackmyrmc-rds-recovery.timer <<'ROTATION_TIMER'
[Unit]
Description=Local TrackMyRMC database health check and rotation recovery

[Timer]
OnBootSec=2min
OnUnitInactiveSec=1min
AccuracySec=15s
Persistent=false
Unit=trackmyrmc-rds-recovery.service

[Install]
WantedBy=timers.target
ROTATION_TIMER


for component in frontend source admin-web; do
  current="/opt/trackmyrmc/$component"
  if [[ -e "$current" || -L "$current" ]]; then
    rm -rf -- "$current.prev"
    mv -T -- "$current" "$current.prev"
  fi
  mv -T -- "$RELEASE_STAGE/$component" "$current"
done

# mktemp creates the root-only environment file in the destination directory.
APP_ENV_TMP="$(mktemp /etc/trackmyrmc/.app.env.XXXXXX)"
cat > "$APP_ENV_TMP" <<EOF
APP_ENV=production
PRIVILEGED_RECOVERY_ENABLED=false
DATABASE_URL=$DATABASE_URL
JWT_SECRET=$JWT_SECRET
OTP_PEPPER=$OTP_PEPPER
TOTP_ENCRYPTION_ACTIVE_KEY_ID=$TOTP_ENCRYPTION_ACTIVE_KEY_ID
TOTP_ENCRYPTION_KEYS=$TOTP_ENCRYPTION_KEYS
JWT_EXPIRATION_HOURS=72
PORT=8000
HOST=127.0.0.1
CORS_ORIGIN=https://trackmyrmc.com,https://www.trackmyrmc.com
RUST_LOG=info
OTP_EXPIRATION_MINUTES=5
OTP_COOLDOWN_SECONDS=60
OTP_MAX_ATTEMPTS=5
META_WHATSAPP_TOKEN=$META_TOKEN
META_PHONE_NUMBER_ID=$META_PHONE
META_WABA_ID=$META_WABA
META_SECONDARY_SENDER_ENABLED=$META_SECONDARY_SENDER_ENABLED
META_SECONDARY_WABA_ID=$META_SECONDARY_WABA_ID
META_SECONDARY_PHONE_NUMBER_ID=$META_SECONDARY_PHONE_NUMBER_ID
META_GRAPH_API_VERSION=$META_GRAPH_API_VERSION
META_OTP_TEMPLATE_NAME=$META_OTP_TEMPLATE_NAME
META_APP_SECRET=$META_APP_SECRET
META_WEBHOOK_VERIFY_TOKEN=$META_WEBHOOK_VERIFY_TOKEN
META_DISPATCH_TEMPLATE_NAME=$META_DISPATCH_TEMPLATE_NAME
META_DISPATCH_TEMPLATE_LOCALE=$META_DISPATCH_TEMPLATE_LOCALE
META_MARKETING_TEMPLATE_NAME=$META_MARKETING_TEMPLATE_NAME
META_MARKETING_TEMPLATE_LOCALE=$META_MARKETING_TEMPLATE_LOCALE
META_ADMIN_MARKETING_LOCALE=$META_ADMIN_MARKETING_LOCALE
DISPATCH_WHATSAPP_ENABLED=$DISPATCH_WHATSAPP_ENABLED
DISPATCH_WHATSAPP_MARKETING_ENABLED=$DISPATCH_WHATSAPP_MARKETING_ENABLED
ADMIN_MARKETING_SEND_ENABLED=$ADMIN_MARKETING_SEND_ENABLED
ADMIN_WHATSAPP_REPLIES_ENABLED=$ADMIN_WHATSAPP_REPLIES_ENABLED
ADMIN_ORDER_ALERT_ENABLED=$ADMIN_ORDER_ALERT_ENABLED
ADMIN_ORDER_ALERT_TO=$ADMIN_ORDER_ALERT_TO
META_ADMIN_ORDER_TEMPLATE=$META_ADMIN_ORDER_TEMPLATE
META_ADMIN_ORDER_TEMPLATE_LOCALE=$META_ADMIN_ORDER_TEMPLATE_LOCALE
ADMIN_QUOTATION_ALERT_ENABLED=$ADMIN_QUOTATION_ALERT_ENABLED
ADMIN_QUOTATION_ALERT_TO=$ADMIN_QUOTATION_ALERT_TO
META_ADMIN_QUOTATION_TEMPLATE=$META_ADMIN_QUOTATION_TEMPLATE
META_ADMIN_QUOTATION_TEMPLATE_LOCALE=$META_ADMIN_QUOTATION_TEMPLATE_LOCALE
PLANT_OWNER_ALERT_WORKER_ENABLED=$PLANT_OWNER_ALERT_WORKER_ENABLED
PLANT_OWNER_ALERT_TO=$PLANT_OWNER_ALERT_TO
PLANT_OWNER_ALERT_TEMPLATE_NAME=$PLANT_OWNER_ALERT_TEMPLATE_NAME
PLANT_OWNER_ALERT_TEMPLATE_LOCALE=$PLANT_OWNER_ALERT_TEMPLATE_LOCALE
ADMIN_EVENT_ALERT_ENABLED=$ADMIN_EVENT_ALERT_ENABLED
ADMIN_EVENT_ALERT_TO=$ADMIN_EVENT_ALERT_TO
META_ADMIN_UPDATE_TEMPLATE=$META_ADMIN_UPDATE_TEMPLATE
META_ADMIN_UPDATE_TEMPLATE_LOCALE=$META_ADMIN_UPDATE_TEMPLATE_LOCALE
PLAY_SIGNING_SHA256=$PLAY_SIGNING_SHA256
PLAY_REVIEW_ACCESS_CODE=$PLAY_REVIEW_ACCESS_CODE
GOOGLE_PLACES_API_KEY=$GOOGLE_PLACES_API_KEY
NATIVE_AUTOMATION_WORKER_ENABLED=$NATIVE_AUTOMATION_WORKER_ENABLED
NATIVE_SUPPORT_AUTOMATION_ENABLED=$NATIVE_SUPPORT_AUTOMATION_ENABLED
TRACKMYRMC_PROVISIONAL_TTL_HOURS=$TRACKMYRMC_PROVISIONAL_TTL_HOURS
TRACKMYRMC_PROVISIONAL_REMINDERS_ENABLED=$TRACKMYRMC_PROVISIONAL_REMINDERS_ENABLED
TRACKMYRMC_PROVISIONAL_REMINDER_HOURS=$TRACKMYRMC_PROVISIONAL_REMINDER_HOURS
TRACKMYRMC_KYC_ENABLED=$TRACKMYRMC_KYC_ENABLED
TRACKMYRMC_KYC_ENV=$TRACKMYRMC_KYC_ENV
TRACKMYRMC_KYC_LIVE_APPROVED=$TRACKMYRMC_KYC_LIVE_APPROVED
SANDBOX_KYC_API_KEY=$SANDBOX_KYC_API_KEY
SANDBOX_KYC_API_SECRET=$SANDBOX_KYC_API_SECRET
LIVE_KYC_API_KEY=$LIVE_KYC_API_KEY
LIVE_KYC_API_SECRET=$LIVE_KYC_API_SECRET
EMAIL_API_KEY=$EMAIL_KEY
EMAIL_FROM_ADDRESS=$EMAIL_FROM
EOF
# Commercial billing uses dedicated credentials and opt-in switches. Validate
# without logging secret values; quote systemd EnvironmentFile values safely.
TRACKMYRMC_COMMERCIAL_CONFIG="$APP_JSON" python3 - "$APP_ENV_TMP" <<'PY'
import json
import os
import sys

config = json.loads(os.environ["TRACKMYRMC_COMMERCIAL_CONFIG"])
flags = (
    "PUSH_NOTIFICATIONS_ENABLED",
    "PLANT_OWNER_WELCOME_EMAIL_ENABLED",
    "PLANT_OWNER_WELCOME_WHATSAPP_ENABLED",
    "INDUSTRIAL_READ_ONLY_PILOT_ENABLED",
    "COMMERCIAL_LIVE_CHECKOUT_ENABLED",
    "COMMERCIAL_REGISTRATION_CHECKOUT_ENABLED",
    "COMMERCIAL_LIVE_REQUIRE_ANNUAL",
    "COMMERCIAL_LIVE_MERCHANT_APPROVED",
    "COMMERCIAL_LIVE_RECONCILE_ENABLED",
    "COMMERCIAL_LIVE_REFUNDS_ENABLED",
    "COMMERCIAL_LIVE_EMAIL_ENABLED",
    "COMMERCIAL_LIVE_REMINDERS_ENABLED",
    "RAZORPAY_LIVE_ENABLED",
    "RAZORPAY_LIVE_RECONCILE_ENABLED",
    "RAZORPAY_LIVE_REFUNDS_ENABLED",
)
fields = (
    "COMMERCIAL_LIVE_CLIENT_ID",
    "COMMERCIAL_LIVE_CLIENT_SECRET",
    "COMMERCIAL_LIVE_TAX_MODE",
    "COMMERCIAL_LIVE_SELLER_NAME",
    "COMMERCIAL_LIVE_SELLER_ADDRESS",
    "COMMERCIAL_LIVE_TERMS_VERSION",
    "COMMERCIAL_LIVE_TERMS_URL",
    "COMMERCIAL_LIVE_REFUND_URL",
    "COMMERCIAL_PAYMENT_PROVIDER",
    "RAZORPAY_LIVE_KEY_ID",
    "RAZORPAY_LIVE_KEY_SECRET",
    "RAZORPAY_WEBHOOK_SECRET",
)
values = {}
for key in flags:
    value = config.get(key, False)
    if type(value) is bool:
        value = "true" if value else "false"
    if value not in ("true", "false"):
        sys.exit("Invalid commercial activation flag: " + key)
    values[key] = value
if values["PLANT_OWNER_WELCOME_WHATSAPP_ENABLED"] == "true":
    import re
    name = config.get("PLANT_OWNER_WELCOME_WHATSAPP_TEMPLATE", "")
    locale = config.get("PLANT_OWNER_WELCOME_WHATSAPP_LOCALE", "en_US")
    if not isinstance(name, str) or not re.fullmatch(r"[a-z0-9_]{1,120}", name):
        sys.exit("Missing or invalid owner welcome utility template")
    if not isinstance(locale, str) or not re.fullmatch(r"[a-z]{2,3}(_[A-Z]{2})?", locale):
        sys.exit("Invalid owner welcome template language")
    values["PLANT_OWNER_WELCOME_WHATSAPP_TEMPLATE"] = name
    values["PLANT_OWNER_WELCOME_WHATSAPP_LOCALE"] = locale

if values["PUSH_NOTIFICATIONS_ENABLED"] == "true":
    account = config.get("FCM_SERVICE_ACCOUNT_JSON")
    if isinstance(account, str):
        try:
            account = json.loads(account)
        except ValueError:
            sys.exit("Invalid Firebase account JSON")
    if not isinstance(account, dict) or account.get("type") != "service_account":
        sys.exit("Firebase service account required")
    keys = ("project_id", "client_email", "private_key")
    if not all(isinstance(account.get(k), str) and account[k] for k in keys):
        sys.exit("Incomplete Firebase credentials")
    project = account["project_id"]
    if (not project.isascii() or not project.replace("-", "").isalnum()
            or not account["client_email"].endswith(".gserviceaccount.com")
            or "PRIVATE KEY" not in account["private_key"]):
        sys.exit("Invalid Firebase service account fields")
    values["FCM_SERVICE_ACCOUNT_JSON"] = json.dumps({k:account[k] for k in keys}, separators=(",", ":"))

# Public policy pages are first-party Expo routes. Merchant approval and
# explicit collection flags remain required; these defaults are not consent.
policy_defaults = {
    "COMMERCIAL_PAYMENT_PROVIDER": "cashfree",
    "COMMERCIAL_LIVE_TERMS_VERSION": "1.0.0",
    "COMMERCIAL_LIVE_TERMS_URL": "https://trackmyrmc.com/commercial-terms",
    "COMMERCIAL_LIVE_REFUND_URL": "https://trackmyrmc.com/refund-policy",
}
for key in fields:
    value = config.get(key, policy_defaults.get(key, ""))
    if not isinstance(value, str) or (value and not value.isprintable()) or len(value) > 2048:
        sys.exit("Invalid commercial configuration field: " + key)
    values[key] = value

provider = values["COMMERCIAL_PAYMENT_PROVIDER"]
if provider not in ("cashfree", "razorpay"):
    sys.exit("Commercial payment provider must be cashfree or razorpay")
cashfree_credentials = bool(values["COMMERCIAL_LIVE_CLIENT_ID"].strip()) and len(values["COMMERCIAL_LIVE_CLIENT_SECRET"]) >= 16
razorpay_credentials = values["RAZORPAY_LIVE_KEY_ID"].startswith("rzp_live_") and len(values["RAZORPAY_LIVE_KEY_SECRET"]) >= 16
razorpay_reconcile = values["RAZORPAY_LIVE_RECONCILE_ENABLED"] == "true"
if razorpay_reconcile and not razorpay_credentials:
    sys.exit("Razorpay reconciliation requires live credentials")
if values["COMMERCIAL_LIVE_RECONCILE_ENABLED"] == "true" and not (cashfree_credentials or (razorpay_reconcile and razorpay_credentials)):
    sys.exit("At least one live commercial provider must be configured")
if values["RAZORPAY_LIVE_ENABLED"] == "true":
    if not razorpay_reconcile or not razorpay_credentials or len(values["RAZORPAY_WEBHOOK_SECRET"]) < 16:
        sys.exit("Razorpay checkout requires live credentials, reconciliation and webhook secret")
if values["RAZORPAY_LIVE_REFUNDS_ENABLED"] == "true":
    if not razorpay_reconcile or values["COMMERCIAL_LIVE_REFUNDS_ENABLED"] != "true":
        sys.exit("Razorpay refunds require commercial refund and reconciliation approval")

if values["COMMERCIAL_LIVE_REFUNDS_ENABLED"] == "true" and (values["COMMERCIAL_LIVE_MERCHANT_APPROVED"] != "true" or values["COMMERCIAL_LIVE_RECONCILE_ENABLED"] != "true"):
    sys.exit("Live refunds require approved merchant and reconciliation configuration")
if values["COMMERCIAL_LIVE_REQUIRE_ANNUAL"] == "true" and values["COMMERCIAL_LIVE_MERCHANT_APPROVED"] != "true":
    sys.exit("Annual-only launch requires approved commercial merchant configuration")
if values["COMMERCIAL_REGISTRATION_CHECKOUT_ENABLED"] == "true" and values["COMMERCIAL_LIVE_CHECKOUT_ENABLED"] != "true":
    sys.exit("Registration checkout requires approved live commercial checkout")
if values["COMMERCIAL_LIVE_CHECKOUT_ENABLED"] == "true":
    if provider == "cashfree" and not cashfree_credentials:
        sys.exit("Cashfree checkout requires dedicated Cashfree credentials")
    if provider == "razorpay" and values["RAZORPAY_LIVE_ENABLED"] != "true":
        sys.exit("Razorpay checkout requires explicit live activation")
    for key in ("COMMERCIAL_LIVE_MERCHANT_APPROVED", "COMMERCIAL_LIVE_RECONCILE_ENABLED", "COMMERCIAL_LIVE_EMAIL_ENABLED"):
        if values[key] != "true":
            sys.exit("Commercial checkout requires " + key)
    if values["COMMERCIAL_LIVE_TAX_MODE"] != "UNREGISTERED_APPROVED":
        sys.exit("Approved commercial tax mode required")
    for key, minimum, maximum in (
        ("COMMERCIAL_LIVE_SELLER_NAME", 2, 200),
        ("COMMERCIAL_LIVE_SELLER_ADDRESS", 5, 500),
        ("COMMERCIAL_LIVE_TERMS_VERSION", 3, 100),
        ("COMMERCIAL_LIVE_TERMS_URL", 25, 500),
        ("COMMERCIAL_LIVE_REFUND_URL", 25, 500),
    ):
        if not minimum <= len(values[key].strip()) <= maximum:
            sys.exit("Commercial checkout requires valid " + key)
    for key in ("COMMERCIAL_LIVE_TERMS_URL", "COMMERCIAL_LIVE_REFUND_URL"):
        value = values[key]
        if not value.startswith("https://trackmyrmc.com/") or any(c.isspace() for c in value) or "\\" in value:
            sys.exit("Commercial policy URL must use the approved website: " + key)
    if not config.get("EMAIL_API_KEY"):
        sys.exit("Commercial checkout requires configured email delivery")
# EnvironmentFile double-quoted values preserve spaces and punctuation. Escape
# backslashes and double quotes and reject line breaks/control characters above.
with open(sys.argv[1], "a", encoding="utf-8") as env:
    for key, value in values.items():
        escaped = value.replace("\\", "\\\\").replace('"', '\\"')
        env.write(key + '="' + escaped + '"\n')
PY
mv -Tf -- "$APP_ENV_TMP" /etc/trackmyrmc/app.env
APP_ENV_TMP=""

cat > /etc/systemd/system/trackmyrmc-backend.service <<'UNIT'
[Unit]
Description=TrackMyRMC Rust Backend
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=trackmyrmc
Group=trackmyrmc
WorkingDirectory=/opt/trackmyrmc
EnvironmentFile=/etc/trackmyrmc/app.env
ExecStart=/opt/trackmyrmc/releases/backend-PLACEHOLDER
Restart=always
RestartSec=5
NoNewPrivileges=true
PrivateTmp=true
ProtectHome=true
ProtectSystem=full

[Install]
WantedBy=multi-user.target
UNIT
sed -i "s/backend-PLACEHOLDER/backend-$RELEASE_SHA/" /etc/systemd/system/trackmyrmc-backend.service

systemctl daemon-reload
systemctl enable trackmyrmc-backend
systemctl restart trackmyrmc-backend
systemctl enable --now trackmyrmc-rds-recovery.timer
systemctl is-enabled --quiet trackmyrmc-rds-recovery.timer
systemctl is-active --quiet trackmyrmc-rds-recovery.timer
systemctl enable nginx
systemctl restart nginx
if systemctl list-unit-files certbot.timer --no-legend | grep -q certbot.timer; then
    systemctl enable --now certbot.timer
fi

# Allow the backend time to start, but fail clearly if it never becomes healthy.
health_ok=0
for attempt in $(seq 1 15); do
    if curl --resolve trackmyrmc.com:443:127.0.0.1 --fail --silent --show-error --max-time 10 https://trackmyrmc.com/health |
        jq -e '.status == "ok" and .database == "connected"' >/dev/null; then
        health_ok=1
        break
    fi
    if [ "$attempt" -lt 15 ]; then
        echo "Backend health check attempt $attempt/15 failed; retrying in 2 seconds..."
        sleep 2
    fi
done
if [ "$health_ok" -ne 1 ]; then
    echo "ERROR: TrackMyRMC backend did not become healthy after 15 attempts." >&2
    systemctl --no-pager --full status trackmyrmc-backend || true
    journalctl -u trackmyrmc-backend -n 100 --no-pager || true
    exit 1
fi
curl --resolve trackmyrmc.com:443:127.0.0.1 --fail --silent --show-error https://trackmyrmc.com/healthz
curl --resolve trackmyrmc.com:443:127.0.0.1 --fail --silent --show-error https://trackmyrmc.com/ | grep -F '_expo/static/' >/dev/null

# Verify the separate admin SPA and one real JavaScript asset before reporting
# a successful deployment; this catches Nginx alias/index regressions.
ADMIN_HTML="$(curl --resolve trackmyrmc.com:443:127.0.0.1 --fail --silent --show-error https://trackmyrmc.com/admin/)"
ADMIN_JS="$(printf '%s' "$ADMIN_HTML" | grep -Eo 'src="/admin/assets/[^"]+\.js"' | head -n 1 | cut -d '"' -f 2)"
test -n "$ADMIN_JS"
curl --resolve trackmyrmc.com:443:127.0.0.1 --fail --silent --show-error "https://trackmyrmc.com$ADMIN_JS" >/dev/null

# Reserve the primary email only after the migrated backend and web apps pass
# the origin checks. The preparation command installs no login credentials.
DATABASE_URL="$DATABASE_URL" "/opt/trackmyrmc/releases/backend-$RELEASE_SHA" \
    --prepare-primary-central-admin "$DB_NAME"

# Advance release identity only after the origin proves the installed services work.
printf '%s\n' "$RELEASE_SHA" > "$RELEASE_STAGE/DEPLOYED_RELEASE_SHA"
mv -Tf -- "$RELEASE_STAGE/DEPLOYED_RELEASE_SHA" /opt/trackmyrmc/DEPLOYED_RELEASE_SHA

echo "TrackMyRMC deployment successful: $RELEASE_SHA"
