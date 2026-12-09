# CheckList: reads Canvas for your phone. Runs on GitHub on a schedule.
# Written by the CheckList app. It is replaced when CheckList updates.
# CHECKLIST-SCRIPT 1
import datetime, json, os, re, time, urllib.error, urllib.request

TOKEN = os.environ.get("CANVAS_TOKEN", "").strip()
try:
    state = json.load(open("state.json"))
except Exception:
    state = {}
base = str(state.get("base") or "https://mcpsmd.instructure.com").rstrip("/")
try:
    prev = json.load(open("canvas.json"))
except Exception:
    prev = {}


def save(data):
    data["at"] = int(time.time() * 1000)
    data["src"] = "action"
    with open("canvas.json", "w") as f:
        json.dump(data, f, separators=(",", ":"))


if not re.match(r"^https://[\w.-]+$", base) or not TOKEN:
    prev["error"] = "token" if not TOKEN else "address"
    save(prev)
    raise SystemExit(0)


def req(url, method="GET", body=None):
    r = urllib.request.Request(url, method=method, data=json.dumps(body).encode() if body is not None else None)
    r.add_header("Authorization", "Bearer " + TOKEN)
    r.add_header("User-Agent", "CheckList-sync")
    if body is not None:
        r.add_header("Content-Type", "application/json")
    with urllib.request.urlopen(r, timeout=30) as resp:
        link = resp.headers.get("Link") or ""
        return json.loads(resp.read().decode() or "null"), link


def get_all(url):
    out = []
    for _ in range(10):
        data, link = req(url)
        out += data if isinstance(data, list) else []
        m = re.search(r'<([^>]+)>;\s*rel="next"', link)
        if not m:
            break
        url = m.group(1)
    return out


today = datetime.date.today()
d = datetime.timedelta
try:
    planner = get_all(f"{base}/api/v1/planner/items?start_date={today - d(35)}&end_date={today + d(35)}&per_page=100")
    courses = get_all(f"{base}/api/v1/courses?enrollment_state=active&include%5B%5D=term&per_page=100")
except urllib.error.HTTPError as e:
    prev["error"] = "token" if e.code == 401 else "canvas"
    save(prev)
    raise SystemExit(0)

anns = []
ids = [c["id"] for c in courses if isinstance(c, dict) and c.get("id")]
if ids:
    qs = "&".join("context_codes%5B%5D=course_" + str(i) for i in ids)
    try:
        anns = get_all(f"{base}/api/v1/announcements?{qs}&start_date={today - d(8)}&end_date={today + d(1)}&per_page=50")
    except Exception:
        anns = prev.get("anns", [])

# Things checked off on the phone get marked done in Canvas too.
ui = state.get("ui") or {}
done = state.get("done") or {}
cut = (time.time() - 14 * 86400) * 1000
if ui.get("syncCanvas", True):
    for p in planner:
        key = f"{p.get('plannable_type')}:{p.get('plannable_id')}"
        ov = p.get("planner_override") or {}
        t = done.get(key)
        if not isinstance(t, (int, float)) or t < cut or ov.get("marked_complete"):
            continue
        try:
            if ov.get("id"):
                j, _ = req(f"{base}/api/v1/planner/overrides/{ov['id']}", "PUT", {"marked_complete": True})
            else:
                j, _ = req(f"{base}/api/v1/planner/overrides", "POST", {"plannable_type": p["plannable_type"], "plannable_id": p["plannable_id"], "marked_complete": True})
            if isinstance(j, dict):
                p["planner_override"] = j
        except Exception as e:
            print("could not mark", key, e)


def pick(o, keys):
    return {k: o.get(k) for k in keys if k in o}


save({
    "planner": [dict(pick(p, ["plannable_type", "plannable_id", "course_id", "context_name", "plannable_date", "html_url", "submissions"]),
                     plannable=pick(p.get("plannable") or {}, ["title", "name", "due_at"]),
                     planner_override=pick(p.get("planner_override") or {}, ["id", "marked_complete"]) or None) for p in planner],
    "courses": [pick(c, ["id", "name", "start_at", "end_at", "term"]) for c in courses if isinstance(c, dict)],
    "anns": [dict(pick(a, ["id", "title", "posted_at", "html_url", "context_code"]), message=str(a.get("message") or "")[:6000]) for a in anns],
})
print("Canvas updated:", len(planner), "items,", len(anns), "announcements")
