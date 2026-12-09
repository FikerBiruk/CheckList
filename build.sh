#!/usr/bin/env bash
# Build CheckList.exe and latest.json.  Usage: ./build.sh 1.0.1 "What changed"
set -euo pipefail
V="${1:?version}"; NOTES="${2:-}"
REPO="FikerBiruk/CheckList"
export GOPROXY=direct GOSUMDB=off GOFLAGS=-mod=mod
python3 tools/syncfiles/main.py .
go run tools/genres/main.go icon.ico "$V" rsrc_windows_amd64.syso
GOOS=windows GOARCH=amd64 go build -trimpath -ldflags="-H windowsgui -s -w -X main.Version=$V -X main.UpdateRepo=$REPO" -o CheckList.exe .
SUM=$(sha256sum CheckList.exe | cut -d' ' -f1)
python3 - "$V" "$NOTES" "$SUM" "$REPO" <<'P'
import json, sys
v, notes, s, repo = sys.argv[1:]
json.dump({"version": v, "url": f"https://github.com/{repo}/raw/main/CheckList.exe", "sha256": s, "notes": notes}, open("latest.json", "w"), indent=2)
P
python3 tools/webpage/main.py "$V"
echo "Built CheckList $V ($SUM)"
