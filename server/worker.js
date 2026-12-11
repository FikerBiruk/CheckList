// CheckList sync server. Runs on Cloudflare Workers with a D1 database.
// Keeps each person's CheckList the same on all their devices, reads Canvas
// for their phone, and serves the phone version of the app.

const FILES = new Set(['state', 'pc-canvas', 'canvas', 'grades']); // 'modules' is kept for the server only
const WRITABLE = new Set(['state', 'pc-canvas']);
const PUSH_HOSTS = /^https:\/\/([a-z0-9-]+\.)*(push\.apple\.com|fcm\.googleapis\.com|push\.services\.mozilla\.com|notify\.windows\.com)\//;
const MAX = 1_900_000;
const APP_SRC = 'https://raw.githubusercontent.com/FikerBiruk/CheckList/main/docs/';
const APP_FILES = {'': 'index.html', 'index.html': 'index.html', 'sw.js': 'sw.js', 'manifest.webmanifest': 'manifest.webmanifest', 'icon.png': 'icon.png', 'icon-192.png': 'icon-192.png', 'icon-512.png': 'icon-512.png'};
const TYPES = {js: 'application/javascript; charset=utf-8', html: 'text/html; charset=utf-8', webmanifest: 'application/manifest+json', png: 'image/png'};
const CORS = {'Access-Control-Allow-Origin': '*', 'Access-Control-Allow-Methods': 'GET, PUT, POST, DELETE, OPTIONS', 'Access-Control-Allow-Headers': 'Authorization, Content-Type', 'Access-Control-Max-Age': '86400'};

const json = (body, status = 200) => new Response(body === null ? null : JSON.stringify(body), {status, headers: {...CORS, 'Content-Type': 'application/json', 'Cache-Control': 'no-store'}});
const enc = new TextEncoder();
const b64u = buf => btoa(String.fromCharCode(...new Uint8Array(buf))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
const unb64 = s => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/')), c => c.charCodeAt(0));
const sha = async s => b64u(await crypto.subtle.digest('SHA-256', enc.encode(s)));
const now = () => Date.now();

async function account(req, env) {
  const m = (req.headers.get('Authorization') || '').match(/^Bearer ([a-z0-9]{10,20})\.([A-Za-z0-9_-]{20,80})$/);
  if (!m) return null;
  const row = await env.DB.prepare('SELECT id, key_hash FROM accounts WHERE id = ?').bind(m[1]).first();
  if (!row || row.key_hash !== await sha(m[2])) return null;
  return row.id;
}

async function aesKey(env) {
  if (!env.ENC_KEY) throw new Error('server key missing');
  return crypto.subtle.importKey('raw', unb64(env.ENC_KEY), 'AES-GCM', false, ['encrypt', 'decrypt']);
}
async function seal(env, text) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ct = await crypto.subtle.encrypt({name: 'AES-GCM', iv}, await aesKey(env), enc.encode(text));
  return b64u(iv) + '.' + b64u(ct);
}
async function open(env, sealed) {
  const [iv, ct] = sealed.split('.');
  return new TextDecoder().decode(await crypto.subtle.decrypt({name: 'AES-GCM', iv: unb64(iv)}, await aesKey(env), unb64(ct)));
}

async function getFile(env, id, name) {
  return env.DB.prepare('SELECT ver, data FROM files WHERE acct = ? AND name = ?').bind(id, name).first();
}
async function putFile(env, id, name, ver, data) {
  if (ver) {
    const r = await env.DB.prepare('UPDATE files SET data = ?, ver = ver + 1, at = ? WHERE acct = ? AND name = ? AND ver = ?').bind(data, now(), id, name, ver).run();
    return r.meta.changes ? ver + 1 : null;
  }
  const r = await env.DB.prepare('INSERT OR IGNORE INTO files (acct, name, ver, data, at) VALUES (?, ?, 1, ?, ?)').bind(id, name, data, now()).run();
  return r.meta.changes ? 1 : null;
}

const okBase = b => /^https:\/\/[a-z0-9-]+(\.[a-z0-9-]+)+$/i.test(b) && !/^https:\/\/[\d.]+$/.test(b) && !/(^|\.)(localhost|local|internal)$/i.test(b.slice(8));
const ymd = d => d.toISOString().slice(0, 10);
const pick = (o, ks) => Object.fromEntries(ks.filter(k => o && k in o).map(k => [k, o[k]]));

function canvasClient(base, token, limit) {
  let calls = 0;
  const call = async (url, method = 'GET', body) => {
    if (++calls > limit) throw new Error('too many');
    const r = await fetch(url, {method, headers: {Authorization: 'Bearer ' + token, 'User-Agent': 'CheckList-sync', ...(body ? {'Content-Type': 'application/json'} : {})}, body: body ? JSON.stringify(body) : undefined});
    if (!r.ok) { const e = new Error('canvas ' + r.status); e.status = r.status; throw e; }
    return {data: await r.json(), next: ((r.headers.get('Link') || '').match(/<([^>]+)>;\s*rel="next"/) || [])[1]};
  };
  const all = async (url, pages = 8) => { const out = []; for (let i = 0; url && i < pages; i++) { const r = await call(url); if (Array.isArray(r.data)) out.push(...r.data); url = r.next && r.next.startsWith(base + '/') ? r.next : null; } return out; };
  return {call, all, used: () => calls};
}
const liveCourses = cs => cs.filter(c => c && c.id && !(c.term?.end_at && Date.parse(c.term.end_at) < now() - 864e5) && !(c.end_at && Date.parse(c.end_at) < now() - 864e5)).slice(0, 12);
async function fetchGrades(cv, base, courses, since) {
  const out = [];
  for (const c of liveCourses(courses)) {
    try {
      const list = await cv.all(`${base}/api/v1/courses/${c.id}/students/submissions?student_ids%5B%5D=self&include%5B%5D=assignment&include%5B%5D=submission_comments&graded_since=${encodeURIComponent(new Date(since).toISOString())}&per_page=100`, 2);
      for (const x of list) if (x && x.graded_at && x.assignment && (x.score != null || x.excused)) out.push({...pick(x, ['id', 'assignment_id', 'score', 'grade', 'graded_at', 'excused', 'late', 'missing']), course_id: c.id,
        assignment: pick(x.assignment, ['name', 'points_possible', 'html_url', 'grading_type', 'due_at']),
        submission_comments: (x.submission_comments || []).map(m => pick(m, ['author_name', 'comment', 'created_at']))});
    } catch (e) { if (e.message === 'too many') break; }
  }
  return out;
}
async function fetchModules(cv, base, courses) {
  const out = {};
  for (const c of liveCourses(courses)) {
    try {
      const mods = await cv.all(`${base}/api/v1/courses/${c.id}/modules?include%5B%5D=items&include%5B%5D=content_details&per_page=50`, 2);
      out[c.id] = mods.map(m => ({id: m.id, name: m.name, items: (m.items || []).map(x => ({...pick(x, ['id', 'title', 'type', 'content_id', 'html_url']), ...(x.content_details?.due_at ? {content_details: {due_at: x.content_details.due_at}} : {})}))}));
    } catch (e) { if (e.message === 'too many') break; }
  }
  return out;
}
// Keeps the last two months of grades; tells you which ones weren't there before.
async function saveGrades(env, id, fresh) {
  const cur = await getFile(env, id, 'grades'), prev = cur ? JSON.parse(cur.data) : null;
  const byId = new Map((prev?.list || []).map(g => [g.id, g])), known = new Set((prev?.list || []).map(g => g.id + '@' + g.graded_at));
  const added = fresh.filter(g => !known.has(g.id + '@' + g.graded_at)).map(g => { const o = byId.get(g.id); return o && scoreText(o) !== scoreText(g) ? {...g, was: scoreText(o)} : g; });
  for (const g of fresh) byId.set(g.id, g);
  const list = [...byId.values()].filter(g => Date.parse(g.graded_at) > now() - 62 * 864e5).sort((a, b) => Date.parse(b.graded_at) - Date.parse(a.graded_at)).slice(0, 300);
  const data = JSON.stringify({at: now(), list});
  for (let i = 0; i < 3; i++) { const f = i ? await getFile(env, id, 'grades') : cur; if (await putFile(env, id, 'grades', f ? f.ver : 0, data)) break; }
  return {added, first: !prev};
}
const fileAge = async (env, id, name) => { const r = await env.DB.prepare('SELECT at FROM files WHERE acct = ? AND name = ?').bind(id, name).first(); return r ? now() - r.at : Infinity; };

// Reads Canvas for a phone, and marks things checked off on the phone done in Canvas.
async function refreshCanvas(env, id) {
  const row = await env.DB.prepare('SELECT canvas FROM accounts WHERE id = ?').bind(id).first();
  if (!row?.canvas) return json({error: 'no-key'}, 400);
  const {base, token} = JSON.parse(await open(env, row.canvas));
  if (!okBase(base)) return json({error: 'address'}, 400);
  const {call, all} = canvasClient(base, token, 45);
  const t = new Date(), day = 864e5;
  let planner, courses, anns = [];
  try {
    planner = await all(`${base}/api/v1/planner/items?start_date=${ymd(new Date(t - 35 * day))}&end_date=${ymd(new Date(+t + 35 * day))}&per_page=100`);
    courses = await all(`${base}/api/v1/courses?enrollment_state=active&include%5B%5D=term&per_page=100`);
  } catch (e) { return json({error: e.status === 401 ? 'token' : 'canvas', status: e.status || 0}, 502); }
  const ids = courses.filter(c => c && c.id).map(c => c.id);
  if (ids.length) { try { anns = await all(`${base}/api/v1/announcements?${ids.map(i => 'context_codes%5B%5D=course_' + i).join('&')}&start_date=${ymd(new Date(t - 8 * day))}&end_date=${ymd(new Date(+t + day))}&per_page=50`); } catch (e) { /* keep going without announcements */ } }
  const st = await getFile(env, id, 'state');
  const state = st ? JSON.parse(st.data) : {};
  if ((state.ui || {}).syncCanvas !== false) {
    const done = state.done || {}, cut = now() - 14 * day;
    let n = 0;
    for (const p of planner) {
      const key = `${p.plannable_type}:${p.plannable_id}`, ov = p.planner_override || {};
      if (typeof done[key] !== 'number' || done[key] < cut || ov.marked_complete || n >= 8) continue;
      n++;
      try {
        const r = ov.id ? await call(`${base}/api/v1/planner/overrides/${ov.id}`, 'PUT', {marked_complete: true})
                        : await call(`${base}/api/v1/planner/overrides`, 'POST', {plannable_type: p.plannable_type, plannable_id: p.plannable_id, marked_complete: true});
        if (r.data && r.data.id) p.planner_override = r.data;
      } catch (e) { /* try again next time */ }
    }
  }
  // A computer that synced recently already covers modules and grades; only do them when it hasn't.
  const pcAge = await fileAge(env, id, 'pc-canvas'), cv = {call, all};
  let modules = null;
  if (pcAge > 12 * 36e5) {
    const m = await getFile(env, id, 'modules');
    if (m && now() - JSON.parse(m.data).at < 6 * 36e5) modules = JSON.parse(m.data).byCourse;
    else { modules = await fetchModules(cv, base, courses); const d = JSON.stringify({at: now(), byCourse: modules}); await putFile(env, id, 'modules', m ? m.ver : 0, d); }
  }
  if (pcAge > 10 * 6e4 && await fileAge(env, id, 'grades') > 10 * 6e4) await saveGrades(env, id, await fetchGrades(cv, base, courses, now() - 60 * day));
  const out = JSON.stringify({
    at: now(), src: 'server', ...(modules ? {modules} : {}),
    planner: planner.map(p => ({...pick(p, ['plannable_type', 'plannable_id', 'course_id', 'context_name', 'plannable_date', 'html_url', 'submissions']), plannable: pick(p.plannable, ['title', 'name', 'due_at']), planner_override: p.planner_override ? pick(p.planner_override, ['id', 'marked_complete']) : null})),
    courses: courses.map(c => pick(c, ['id', 'name', 'start_at', 'end_at', 'term'])),
    anns: anns.map(a => ({...pick(a, ['id', 'title', 'posted_at', 'html_url', 'context_code']), message: String(a.message || '').slice(0, 6000)})),
  });
  for (let i = 0; i < 3; i++) {
    const cur = await getFile(env, id, 'canvas');
    const v = await putFile(env, id, 'canvas', cur ? cur.ver : 0, out);
    if (v) return json({ver: v, data: out});
  }
  return json({error: 'busy'}, 503);
}

/* ---------- Ask: questions about your own list, answered by Cloudflare's free AI ---------- */
const AI_SMART = '@cf/meta/llama-3.3-70b-instruct-fp8-fast', AI_LIGHT = '@cf/meta/llama-3.1-8b-instruct-fp8-fast';
// Neurons per million tokens [input, output], from Cloudflare's price list. The free plan gives 10,000 a day.
const AI_RATE = {[AI_SMART]: [26668, 204805], [AI_LIGHT]: [4119, 34868]};
const AI_DAY = 9500, AI_SMART_UNTIL = 7000, AI_PER_PERSON = 40;
const ASK_RULES = `You are Checky, the friendly helper inside CheckList, a to-do app for a high school student. You answer questions about the student's own schoolwork using ONLY the information below.
Sources, most reliable first:
1. "HOMEWORK THE APP FOUND": when present, the app has already gone through the teacher's schedule doc for this question. It is the complete answer for a homework check. List EVERY item in it, in the same order, and do not add or drop any.
2. "TEACHER SCHEDULE DOCS": the teacher's day-by-day plan. Each day lists what happened in class; a "HW:" line is homework assigned that day, due at the start of the next class. Homework belongs to the lesson taught that day (HW on a "6.1 Notes" or "Finish 6.3 Notes" day is chapter 6 homework).
3. "ASSIGNMENTS AND TESTS IN CHECKLIST": the student's list, with due dates and whether each is done.
Rules:
- Never make up assignments, dates, page numbers or grades. If nothing matches, say so plainly and suggest checking with the teacher.
- A "Chapter N HW check" covers all homework assigned with chapter N lessons (N.1, N.2, N.3...) plus chapter N review work. "Study for test" is not checked homework.
- For homework from a schedule doc, write each one as: lesson and date, then the homework with page numbers and problems exactly as written, wrapped in double square brackets without the "HW:" part. Example: - 6.1 Notes (Wed 12/2): [[pp. 327-328 (1-13 odd, 35-40)]]
- For other assignments, wrap the exact title in double square brackets, like [[Lesson 6.2 Homework WS]].
- Don't call homework overdue or past due when the student is asking what to have ready for an upcoming check; just list it. You can mention which ones CheckList shows as done.
- Today's date is given; use it for words like tomorrow, tonight and this week.
- Be direct. Use a short bullet list, one item per line, then at most one short sentence after it.
Actions: you CAN change CheckList, but only when the student asks you to. Write each action on its own line, exactly in one of these forms:
{{add | title | class from CLASSES, or Personal | YYYY-MM-DD HH:MM | homework or test}}
{{done | exact title}}   (check off; use for "cross off", "mark done", "I finished")
{{undone | exact title}}
{{timer | minutes | exact title, or leave empty}}
{{alarm | exact title | YYYY-MM-DD HH:MM}}   (a reminder notification)
{{hide | exact title}}
- "exact title" is the title exactly as it appears in the list or schedule doc, like p. 338 (25-43 odd, 53, 55).
- The app does each action and shows the student a card with an Undo button, so after the action lines confirm in one short sentence. Don't also list those items with [[ ]].
- If a due time isn't given, use 23:59. Work out dates like "friday" or "tomorrow" from Now.
- If several items match and it's unclear which one they mean, ask instead of guessing.
- You can't submit work on Canvas, message teachers, or delete Canvas assignments; say so if asked.
- The student can also check items off themselves by tapping the circle next to any [[item]] you list.`;
async function aiBudget(env, id) {
  const day = new Date(now()).toISOString().slice(0, 10);
  const all = await env.DB.prepare('SELECT COALESCE(SUM(neurons), 0) AS n FROM ai_use WHERE day = ?').bind(day).first();
  const me = await env.DB.prepare('SELECT asks FROM ai_use WHERE day = ? AND acct = ?').bind(day, id).first();
  return {day, used: all.n, mine: me?.asks || 0};
}
async function ask(req, env, id) {
  if (!env.AI) return json({error: 'Ask isn\'t set up on this server yet.'}, 503);
  const b = await req.json().catch(() => ({}));
  const q = String(b.question || '').trim().slice(0, 600), list = String(b.context || '').slice(0, 26000);
  if (!q) return json({error: 'Ask something first.'}, 400);
  const {day, used, mine} = await aiBudget(env, id);
  if (mine >= AI_PER_PERSON) return json({error: `You've asked ${AI_PER_PERSON} questions today. Ask resets at 7 PM Eastern.`}, 429);
  if (used >= AI_DAY) return json({error: 'Ask has hit today\'s free limit for everyone. It resets at 7 PM Eastern.'}, 429);
  const history = (Array.isArray(b.history) ? b.history : []).slice(-6).filter(m => m && (m.role === 'user' || m.role === 'assistant')).map(m => ({role: m.role, content: String(m.content || '').slice(0, 1500)}));
  const messages = [{role: 'system', content: ASK_RULES + '\n\n' + list}, ...history, {role: 'user', content: q}];
  let model = used < AI_SMART_UNTIL ? AI_SMART : AI_LIGHT, r;
  try { r = await env.AI.run(model, {messages, max_tokens: 900, temperature: .1}); }
  catch (e) {
    if (model === AI_LIGHT) return json({error: 'The AI is busy. Try again in a minute.'}, 503);
    model = AI_LIGHT;
    try { r = await env.AI.run(model, {messages, max_tokens: 900, temperature: .1}); } catch (e2) { return json({error: 'The AI is busy. Try again in a minute.'}, 503); }
  }
  const text = String(r?.response ?? r?.result?.response ?? '').trim();
  const u = r?.usage || {}, inTok = u.prompt_tokens || Math.ceil((ASK_RULES.length + list.length + q.length) / 4), outTok = u.completion_tokens || Math.ceil(text.length / 4);
  const neurons = Math.ceil((inTok * AI_RATE[model][0] + outTok * AI_RATE[model][1]) / 1e6);
  await env.DB.prepare('INSERT INTO ai_use (day, acct, asks, neurons) VALUES (?, ?, 1, ?) ON CONFLICT (day, acct) DO UPDATE SET asks = asks + 1, neurons = neurons + excluded.neurons').bind(day, id, neurons).run();
  return json({answer: text || 'I couldn\'t come up with an answer. Try asking a different way.', model: model === AI_SMART ? 'smart' : 'light', left: Math.max(0, AI_PER_PERSON - mine - 1)});
}

/* ---------- phone notifications (Web Push, RFC 8291 + VAPID RFC 8292) ---------- */
const cat = (...a) => { const o = new Uint8Array(a.reduce((n, x) => n + x.length, 0)); let i = 0; for (const x of a) { o.set(x, i); i += x.length; } return o; };
const vapidJwk = env => { const j = JSON.parse(env.VAPID_KEY); return {kty: 'EC', crv: 'P-256', x: j.x, y: j.y, d: j.d}; };
const vapidPublic = env => { const j = vapidJwk(env); return b64u(cat(new Uint8Array([4]), unb64(j.x), unb64(j.y))); };
async function vapidAuth(env, endpoint) {
  const key = await crypto.subtle.importKey('jwk', vapidJwk(env), {name: 'ECDSA', namedCurve: 'P-256'}, false, ['sign']);
  const h = b64u(enc.encode(JSON.stringify({typ: 'JWT', alg: 'ES256'})));
  const c = b64u(enc.encode(JSON.stringify({aud: new URL(endpoint).origin, exp: Math.floor(now() / 1000) + 12 * 3600, sub: 'https://github.com/FikerBiruk/CheckList'})));
  const sig = await crypto.subtle.sign({name: 'ECDSA', hash: 'SHA-256'}, key, enc.encode(h + '.' + c));
  return `vapid t=${h}.${c}.${b64u(sig)}, k=${vapidPublic(env)}`;
}
async function hkdf(salt, ikm, info, bytes) {
  const k = await crypto.subtle.importKey('raw', ikm, 'HKDF', false, ['deriveBits']);
  return new Uint8Array(await crypto.subtle.deriveBits({name: 'HKDF', hash: 'SHA-256', salt, info}, k, bytes * 8));
}
async function encryptPush(sub, text) {
  const ua = unb64(sub.p256dh), secret = unb64(sub.auth);
  const kp = await crypto.subtle.generateKey({name: 'ECDH', namedCurve: 'P-256'}, true, ['deriveBits']);
  const asPub = new Uint8Array(await crypto.subtle.exportKey('raw', kp.publicKey));
  const uaKey = await crypto.subtle.importKey('raw', ua, {name: 'ECDH', namedCurve: 'P-256'}, false, []);
  const shared = new Uint8Array(await crypto.subtle.deriveBits({name: 'ECDH', public: uaKey}, kp.privateKey, 256));
  const ikm = await hkdf(secret, shared, cat(enc.encode('WebPush: info\0'), ua, asPub), 32);
  const salt = crypto.getRandomValues(new Uint8Array(16));
  const cek = await crypto.subtle.importKey('raw', await hkdf(salt, ikm, enc.encode('Content-Encoding: aes128gcm\0'), 16), 'AES-GCM', false, ['encrypt']);
  const nonce = await hkdf(salt, ikm, enc.encode('Content-Encoding: nonce\0'), 12);
  const ct = new Uint8Array(await crypto.subtle.encrypt({name: 'AES-GCM', iv: nonce}, cek, cat(enc.encode(text), new Uint8Array([2]))));
  return cat(salt, new Uint8Array([0, 0, 16, 0, 65]), asPub, ct);
}
async function pushTo(env, acct, msg) {
  const {results} = await env.DB.prepare('SELECT endpoint, p256dh, auth FROM subs WHERE acct = ?').bind(acct).all();
  let sent = 0;
  for (const s of results) {
    try {
      const r = await fetch(s.endpoint, {method: 'POST', body: await encryptPush(s, JSON.stringify(msg)), headers: {Authorization: await vapidAuth(env, s.endpoint), 'Content-Encoding': 'aes128gcm', 'Content-Type': 'application/octet-stream', TTL: '86400', Urgency: 'high'}});
      if (r.status === 404 || r.status === 410) await env.DB.prepare('DELETE FROM subs WHERE endpoint = ?').bind(s.endpoint).run();
      else if (r.ok) sent++;
    } catch (e) { console.error('push', e); }
  }
  return sent;
}
const scoreText = g => g.excused ? 'Excused' : g.assignment.grading_type === 'pass_fail' ? (g.grade === 'complete' ? 'Complete' : 'Incomplete')
  : ['letter_grade', 'gpa_scale'].includes(g.assignment.grading_type) ? `${g.grade} (${+(+g.score).toFixed(2)}/${g.assignment.points_possible})`
  : g.assignment.points_possible ? `${+(+g.score).toFixed(2)}/${g.assignment.points_possible}` : `${g.score} pts`;
const shortCourse = n => String(n || '').replace(/\s+-\s+[^-]+$/, '').trim();

// When state is saved, remember its alarms and notification settings for the background job.
async function syncAlarms(env, id, text) {
  let st; try { st = JSON.parse(text); } catch (e) { return; }
  const alarms = st.alarms && typeof st.alarms === 'object' ? st.alarms : {};
  const {results} = await env.DB.prepare('SELECT id, at, sent FROM alarms WHERE acct = ?').bind(id).all();
  const have = new Map(results.map(r => [r.id, r])), ops = [];
  for (const [aid, a] of Object.entries(alarms).slice(0, 100)) {
    const at = Date.parse(a.at); if (!at || at < now() - 36e5) continue;
    const old = have.get(aid); have.delete(aid);
    if (old && old.at === at) continue;
    ops.push(env.DB.prepare('INSERT INTO alarms (acct, id, at, title, body, sent) VALUES (?, ?, ?, ?, ?, 0) ON CONFLICT (acct, id) DO UPDATE SET at = excluded.at, title = excluded.title, body = excluded.body, sent = 0')
      .bind(id, aid, at, String(a.title || 'Alarm').slice(0, 120), String(a.course || '').slice(0, 120)));
  }
  for (const aid of have.keys()) ops.push(env.DB.prepare('DELETE FROM alarms WHERE acct = ? AND id = ?').bind(id, aid));
  ops.push(env.DB.prepare('INSERT INTO checks (acct, at, grades) VALUES (?, 0, ?) ON CONFLICT (acct) DO UPDATE SET grades = excluded.grades').bind(id, st.ui?.notifyGrades === false ? 0 : 1));
  await env.DB.batch(ops);
}

async function api(req, env, path) {
  if (req.method === 'GET' && path === 'vapid') return env.VAPID_KEY ? json({key: vapidPublic(env)}) : json({error: 'not set up'}, 503);
  if (req.method === 'POST' && path === 'account') {
    const ip = req.headers.get('CF-Connecting-IP') || 'x', today = ymd(new Date());
    const rl = await env.DB.prepare('INSERT INTO limits (ip, day, n) VALUES (?, ?, 1) ON CONFLICT (ip, day) DO UPDATE SET n = n + 1 RETURNING n').bind(ip, today).first();
    if (rl && rl.n > 30) return json({error: 'Too many new accounts today. Try again tomorrow.'}, 429);
    const id = [...crypto.getRandomValues(new Uint8Array(12))].map(b => 'abcdefghijkmnpqrstuvwxyz23456789'[b % 32]).join('');
    const key = b64u(crypto.getRandomValues(new Uint8Array(32)));
    await env.DB.prepare('INSERT INTO accounts (id, key_hash, created) VALUES (?, ?, ?)').bind(id, await sha(key), now()).run();
    return json({id, key});
  }
  const id = await account(req, env);
  if (!id) return json({error: 'This sync code doesn\'t work anymore.'}, 401);
  let m;
  if ((m = path.match(/^file\/([a-z-]+)$/)) && FILES.has(m[1])) {
    if (req.method === 'GET') { const f = await getFile(env, id, m[1]); return f ? json({ver: f.ver, data: f.data}) : json({error: 'none'}, 404); }
    if (req.method === 'PUT') {
      const text = await req.text();
      if (text.length > MAX + 100) return json({error: 'too big'}, 413);
      const b = JSON.parse(text);
      if (typeof b.data !== 'string' || b.data.length > MAX) return json({error: 'too big'}, 413);
      if (!WRITABLE.has(m[1])) return json({error: 'read only'}, 403);
      const v = await putFile(env, id, m[1], +b.ver || 0, b.data);
      if (v && m[1] === 'state') await syncAlarms(env, id, b.data);
      if (!v) { const f = await getFile(env, id, m[1]); return json({ver: f ? f.ver : 0}, 409); }
      return json({ver: v});
    }
  }
  if (path === 'canvas-key' && req.method === 'PUT') {
    const b = await req.json();
    const base = String(b.base || '').replace(/\/+$/, ''), token = String(b.token || '').trim();
    if (!okBase(base) || token.length < 20 || token.length > 200) return json({error: 'bad'}, 400);
    await env.DB.prepare('UPDATE accounts SET canvas = ? WHERE id = ?').bind(await seal(env, JSON.stringify({base, token})), id).run();
    return json(null, 204);
  }
  if (path === 'canvas-key' && req.method === 'GET') {
    const r = await env.DB.prepare('SELECT canvas IS NOT NULL AS has FROM accounts WHERE id = ?').bind(id).first();
    return json({set: !!r.has});
  }
  if (path === 'refresh' && req.method === 'POST') return refreshCanvas(env, id);
  if (path === 'ask' && req.method === 'POST') return ask(req, env, id);
  if (path === 'push' && req.method === 'PUT') {
    const b = await req.json();
    if (!PUSH_HOSTS.test(String(b.endpoint || '')) || !b.keys?.p256dh || !b.keys?.auth) return json({error: 'bad subscription'}, 400);
    await env.DB.prepare('INSERT INTO subs (acct, endpoint, p256dh, auth, created) VALUES (?, ?, ?, ?, ?) ON CONFLICT (endpoint) DO UPDATE SET acct = excluded.acct, p256dh = excluded.p256dh, auth = excluded.auth').bind(id, b.endpoint, b.keys.p256dh, b.keys.auth, now()).run();
    return json(null, 204);
  }
  if (path === 'push' && req.method === 'DELETE') { const b = await req.json(); await env.DB.prepare('DELETE FROM subs WHERE acct = ? AND endpoint = ?').bind(id, String(b.endpoint || '')).run(); return json(null, 204); }
  if (path === 'push-test' && req.method === 'POST') return json({sent: await pushTo(env, id, {title: 'Notifications are on', body: 'You\'ll hear about new grades and alarms here.', tag: 'test', view: 'today'})});
  if (path === 'account' && req.method === 'DELETE') {
    await env.DB.batch(['files', 'subs', 'alarms', 'checks', 'ai_use'].map(t => env.DB.prepare(`DELETE FROM ${t} WHERE acct = ?`).bind(id)).concat(env.DB.prepare('DELETE FROM accounts WHERE id = ?').bind(id)));
    return json(null, 204);
  }
  return json({error: 'not found'}, 404);
}

// The phone app is the same page as the Windows app, served from here.
async function app(req, path, ctx) {
  const f = APP_FILES[path];
  if (!f) return new Response('Not found', {status: 404});
  const cache = caches.default, key = new Request('https://app.cache/' + f);
  let r = await cache.match(key);
  if (!r) {
    const up = await fetch(APP_SRC + f, {cf: {cacheTtl: 300}});
    if (!up.ok) return new Response('CheckList is updating. Try again in a minute.', {status: 503});
    r = new Response(up.body, {headers: {'Content-Type': TYPES[f.split('.').pop()], 'Cache-Control': 'public, max-age=300', 'X-Content-Type-Options': 'nosniff', 'Referrer-Policy': 'no-referrer'}});
    ctx.waitUntil(cache.put(key, r.clone()));
  }
  return r;
}

/* ---------- background: alarms every minute, grade checks every five ---------- */
async function runAlarms(env) {
  const {results} = await env.DB.prepare('SELECT acct, id, title, body FROM alarms WHERE sent = 0 AND at <= ? AND at > ? LIMIT 20').bind(now(), now() - 30 * 6e4).all();
  for (const a of results) {
    await env.DB.prepare('UPDATE alarms SET sent = 1 WHERE acct = ? AND id = ?').bind(a.acct, a.id).run();
    await pushTo(env, a.acct, {title: '⏰ ' + a.title, body: a.body || 'Alarm', tag: 'alarm-' + a.id, view: 'today', alarm: a.id});
  }
}
async function checkGrades(env, acct) {
  const row = await env.DB.prepare('SELECT canvas FROM accounts WHERE id = ?').bind(acct).first();
  if (!row?.canvas) return;
  const {base, token} = JSON.parse(await open(env, row.canvas));
  if (!okBase(base)) return;
  const cv = canvasClient(base, token, 20), g = await getFile(env, acct, 'grades');
  const since = g ? JSON.parse(g.data).at - 36e5 : now() - 60 * 864e5;
  let courses;
  try { courses = await cv.all(`${base}/api/v1/courses?enrollment_state=active&include%5B%5D=term&per_page=100`, 1); } catch (e) { return; }
  const {added, first} = await saveGrades(env, acct, await fetchGrades(cv, base, courses, since));
  if (first || !added.length) return;
  const name = id => shortCourse(courses.find(c => String(c.id) === String(id))?.name);
  if (added.length > 2) await pushTo(env, acct, {title: `${added.length} new grades`, body: added.map(x => x.assignment.name).join(', ').slice(0, 180), tag: 'grades', view: 'grades'});
  else for (const x of added) await pushTo(env, acct, {title: x.was ? `Grade changed: ${x.was} → ${scoreText(x)}` : `New grade: ${scoreText(x)}`, body: `${x.assignment.name} · ${name(x.course_id)}`, tag: 'grade-' + x.id, view: 'grades'});
}
async function runGrades(env) {
  const {results} = await env.DB.prepare(`SELECT a.id FROM accounts a LEFT JOIN checks c ON c.acct = a.id
    WHERE a.canvas IS NOT NULL AND COALESCE(c.grades, 1) = 1 AND EXISTS (SELECT 1 FROM subs s WHERE s.acct = a.id)
    ORDER BY COALESCE(c.at, 0) LIMIT 2`).all();
  for (const {id} of results) {
    await env.DB.prepare('INSERT INTO checks (acct, at, grades) VALUES (?, ?, 1) ON CONFLICT (acct) DO UPDATE SET at = excluded.at').bind(id, now()).run();
    try { await checkGrades(env, id); } catch (e) { console.error('grades', id, e); }
  }
}

export default {
  async scheduled(event, env, ctx) {
    if (!env.VAPID_KEY) return;
    ctx.waitUntil(event.cron === '*/5 * * * *' ? runGrades(env) : runAlarms(env));
  },
  async fetch(req, env, ctx) {
    const url = new URL(req.url), path = url.pathname.replace(/^\/+/, '');
    if (req.method === 'OPTIONS') return new Response(null, {status: 204, headers: CORS});
    try {
      if (path.startsWith('api/')) return await api(req, env, path.slice(4));
      if (req.method === 'GET') return await app(req, path, ctx);
      return new Response('Not found', {status: 404});
    } catch (e) {
      console.error(e);
      return json({error: 'Server problem. Try again in a minute.'}, 500);
    }
  },
};
