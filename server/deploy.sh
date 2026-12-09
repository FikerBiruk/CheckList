#!/usr/bin/env bash
# Deploys the CheckList sync server to Cloudflare. Run by GitHub Actions.
set -euo pipefail
cd "$(dirname "$0")"
W="npx --yes wrangler@4"
dbid() { $W d1 list --json | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const a=JSON.parse(s.slice(s.indexOf("[")));const x=a.find(d=>d.name==="checklist");console.log(x?x.uuid:"")})'; }
DB=$(dbid)
if [ -z "$DB" ]; then $W d1 create checklist; DB=$(dbid); fi
sed "s/__DB_ID__/$DB/" wrangler.template.toml > wrangler.toml
$W d1 execute checklist --remote --file schema.sql
OUT=$($W deploy 2>&1 | tee /dev/stderr)
URL=$(echo "$OUT" | grep -oE 'https://[a-z0-9.-]+\.workers\.dev' | head -1)
if ! $W secret list 2>/dev/null | grep -q '"ENC_KEY"'; then
  openssl rand -base64 32 | tr -d '\n' | $W secret put ENC_KEY
fi
[ -n "$URL" ] || { echo "Couldn't find the server address in the deploy output"; exit 1; }
printf '{"url": "%s"}\n' "$URL" > ../server.json
echo "Server is at $URL"
