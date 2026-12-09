// CheckList sync server. Runs on Cloudflare Workers with a D1 database.
// Keeps each person's CheckList the same on all their devices, reads Canvas
// for their phone, and serves the phone version of the app.

const FILES = new Set(['state', 'pc-canvas', 'canvas']);
const MAX = 1_900_000;
const APP_SRC = 'https://raw.githubusercontent.com/FikerBiruk/CheckList/main/docs/';
const APP_FILES = {'': 'index.html', 'index.html': 'index.html', 'manifest.webmanifest': 'manifest.webmanifest', 'icon.png': 'icon.png', 'icon-192.png': 'icon-192.png', 'icon-512.png': 'icon-512.png'};
const TYPES = {html: 'text/html; charset=utf-8', webmanifest: 'application/manifest+json', png: 'image/png'};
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

// Reads Canvas for a phone, and marks things checked off on the phone done in Canvas.
async function refreshCanvas(env, id) {
  const row = await env.DB.prepare('SELECT canvas FROM accounts WHERE id = ?').bind(id).first();
  if (!row?.canvas) return json({error: 'no-key'}, 400);
  const {base, token} = JSON.parse(await open(env, row.canvas));
  if (!okBase(base)) return json({error: 'address'}, 400);
  let calls = 0;
  const call = async (url, method = 'GET', body) => {
    if (++calls > 40) throw new Error('too many');
    const r = await fetch(url, {method, headers: {Authorization: 'Bearer ' + token, 'User-Agent': 'CheckList-sync', ...(body ? {'Content-Type': 'application/json'} : {})}, body: body ? JSON.stringify(body) : undefined});
    if (!r.ok) { const e = new Error('canvas ' + r.status); e.status = r.status; throw e; }
    return {data: await r.json(), next: ((r.headers.get('Link') || '').match(/<([^>]+)>;\s*rel="next"/) || [])[1]};
  };
  const all = async url => { const out = []; for (let i = 0; url && i < 8; i++) { const r = await call(url); if (Array.isArray(r.data)) out.push(...r.data); url = r.next && r.next.startsWith(base + '/') ? r.next : null; } return out; };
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
      if (typeof done[key] !== 'number' || done[key] < cut || ov.marked_complete || n >= 15) continue;
      n++;
      try {
        const r = ov.id ? await call(`${base}/api/v1/planner/overrides/${ov.id}`, 'PUT', {marked_complete: true})
                        : await call(`${base}/api/v1/planner/overrides`, 'POST', {plannable_type: p.plannable_type, plannable_id: p.plannable_id, marked_complete: true});
        if (r.data && r.data.id) p.planner_override = r.data;
      } catch (e) { /* try again next time */ }
    }
  }
  const out = JSON.stringify({
    at: now(), src: 'server',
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

async function api(req, env, path) {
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
      const v = await putFile(env, id, m[1], +b.ver || 0, b.data);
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
  if (path === 'account' && req.method === 'DELETE') {
    await env.DB.batch([env.DB.prepare('DELETE FROM files WHERE acct = ?').bind(id), env.DB.prepare('DELETE FROM accounts WHERE id = ?').bind(id)]);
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

export default {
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
