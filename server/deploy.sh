#!/usr/bin/env bash
# Deploys the CheckList sync server to Cloudflare. Run by GitHub Actions.
set -euo pipefail
cd "$(dirname "$0")"
W="npx --yes wrangler@4"
dbid() { $W d1 list --json | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const a=JSON.parse(s.slice(s.indexOf("[")));const x=a.find(d=>d.name==="checklist");console.log(x?x.uuid:"")})'; }
# A new Cloudflare account has no workers.dev address yet. Pick one if needed.
API="https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID/workers/subdomain"
SUB=$(curl -s -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$API" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{try{console.log(JSON.parse(s).result?.subdomain||"")}catch(e){console.log("")}})')
if [ -z "$SUB" ]; then
  for name in "checklist-${CLOUDFLARE_ACCOUNT_ID:0:6}" "checklist-${CLOUDFLARE_ACCOUNT_ID:0:10}" "cl-$CLOUDFLARE_ACCOUNT_ID"; do
    R=$(curl -s -X PUT -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" -H "Content-Type: application/json" --data "{\"subdomain\":\"$name\"}" "$API")
    echo "$R" | grep -Eq '"success": ?true' && { echo "Registered $name.workers.dev"; break; }
    echo "Couldn't use $name: $R"
  done
fi
DB=$(dbid)
if [ -z "$DB" ]; then $W d1 create checklist; DB=$(dbid); fi
sed "s/__DB_ID__/$DB/" wrangler.template.toml > wrangler.toml
$W d1 execute checklist --remote --file schema.sql
OUT=$($W deploy 2>&1 | tee /dev/stderr)
URL=$(echo "$OUT" | grep -oE 'https://[a-z0-9.-]+\.workers\.dev' | head -1)
if ! $W secret list 2>/dev/null | grep -q '"ENC_KEY"'; then
  openssl rand -base64 32 | tr -d '\n' | $W secret put ENC_KEY
fi
# The key that signs phone notifications. Made once; replacing it would turn off everyone's notifications.
if ! $W secret list 2>/dev/null | grep -q '"VAPID_KEY"'; then
  node -e 'crypto.subtle.generateKey({name:"ECDSA",namedCurve:"P-256"},true,["sign","verify"]).then(k=>crypto.subtle.exportKey("jwk",k.privateKey)).then(j=>process.stdout.write(JSON.stringify({kty:j.kty,crv:j.crv,x:j.x,y:j.y,d:j.d})))' | $W secret put VAPID_KEY
fi
[ -n "$URL" ] || { echo "Couldn't find the server address in the deploy output"; exit 1; }
printf '{"url": "%s"}\n' "$URL" > ../server.json
echo "Server is at $URL"
