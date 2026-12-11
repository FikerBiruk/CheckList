// Runs the sync server locally for tests: an in-memory stand-in for Cloudflare's
// D1 database, a fake Canvas, and the phone page from ../docs.
import http from 'node:http';
import fs from 'node:fs';
import {DatabaseSync} from 'node:sqlite';
import worker from './worker.js';

const port = +process.env.PORT || 8787;
const db = new DatabaseSync(':memory:');
db.exec(fs.readFileSync(new URL('./schema.sql', import.meta.url), 'utf8'));

const stmt = (sql, args = []) => ({
  bind: (...a) => stmt(sql, a),
  first: async () => db.prepare(sql).get(...args) ?? null,
  all: async () => ({results: db.prepare(sql).all(...args)}),
  run: async () => { const r = db.prepare(sql).run(...args); return {meta: {changes: r.changes}}; },
});
const vk = await crypto.subtle.exportKey('jwk', (await crypto.subtle.generateKey({name: 'ECDSA', namedCurve: 'P-256'}, true, ['sign', 'verify'])).privateKey);
const fakeAI = {run: async (model, inp) => {
  fs.appendFileSync((process.env.FAKE_CANVAS || '/tmp/fc') + '.ai', JSON.stringify({model, inp}) + '\n');
  if (process.env.FAKE_AI_FAIL === model) throw new Error('capacity');
  const ctx = inp.messages[0].content, q = inp.messages.at(-1).content.toLowerCase();
  if (/cross off/.test(q)) return {response: '{{done | Lesson 6.1 Homework WS}}\nChecked it off!', usage: {prompt_tokens: 50, completion_tokens: 20}};
  if (/^add /.test(q)) return {response: '{{add | Read chapter 7 | AP Stat | 2026-12-15 08:00 | test}}\n{{timer | 25 | }}\n{{alarm | Lesson 6.2 Homework WS | 2099-01-01 18:00}}\n{{done | Nonexistent thing}}\nDone, added it and started a timer.', usage: {prompt_tokens: 50, completion_tokens: 40}};
  const found = ctx.split("HOMEWORK THE APP FOUND IN THE TEACHER'S SCHEDULE DOC (")[1];
  if (found) { const ls = found.split('\n\n')[0].split('\n').filter(l => l.startsWith('- ')).map(l => { const [, when, les, hw] = l.match(/^- ([^,]+, [\d/]+), (.*): HW: (.*)$/); return `- ${les} (${when}): [[${hw}]]`; }); return {response: 'For the chapter 6 HW check:\n' + ls.join('\n'), usage: {prompt_tokens: 100, completion_tokens: 60}}; }
  const m = q.match(/chapter (\d+)/), hits = m ? ctx.split('\n').filter(l => l.startsWith('- ') && l.split(' | ').length >= 4 && new RegExp('\\b' + m[1] + '\\.\\d').test(l.split(' | ')[0])).map(l => l.slice(2).split(' | ')) : [];
  const response = hits.length ? `For chapter ${m[1]} you have:\n` + hits.map(h => `- [[${h[0]}]] (${h[1]}), ${h[2]}${h[4] === 'done' ? ' **done**' : ''}`).join('\n') : 'I don\'t see anything matching that in your list.';
  return {response, usage: {prompt_tokens: Math.ceil(ctx.length / 4), completion_tokens: 60}};
}};
const env = {AI: fakeAI, DB: {prepare: sql => stmt(sql), batch: async list => { for (const s of list) await s.run(); }}, ENC_KEY: Buffer.from(crypto.getRandomValues(new Uint8Array(32))).toString('base64'), VAPID_KEY: JSON.stringify({kty: vk.kty, crv: vk.crv, x: vk.x, y: vk.y, d: vk.d})};
globalThis.caches = {default: {match: async () => undefined, put: async () => {}}};

export const canvasLog = [];
const realFetch = globalThis.fetch;
globalThis.fetch = async (url, opts = {}) => {
  url = String(url);
  if (url.startsWith('https://raw.githubusercontent.com/FikerBiruk/CheckList/main/docs/')) {
    const f = new URL('../docs/' + url.split('/docs/')[1], import.meta.url);
    return fs.existsSync(f) ? new Response(fs.readFileSync(f)) : new Response('nope', {status: 404});
  }
  if (/^https:\/\/(web\.push\.apple\.com|fcm\.googleapis\.com)\//.test(url)) {
    const body = Buffer.from(await new Response(opts.body).arrayBuffer());
    fs.appendFileSync(process.env.FAKE_CANVAS + '.push', JSON.stringify({url, headers: opts.headers, body: body.toString('base64')}) + '\n');
    return new Response(null, {status: url.includes('/gone') ? 410 : 201});
  }
  if (url.startsWith('https://mcpsmd.instructure.com/api/v1/')) {
    const method = opts.method || 'GET', canvasData = JSON.parse(fs.readFileSync(process.env.FAKE_CANVAS, 'utf8'));
    canvasLog.push([method, url.split('/api/v1')[1], opts.body || null]);
    fs.appendFileSync(process.env.FAKE_CANVAS + '.log', JSON.stringify([method, url.split('/api/v1')[1], opts.body || null, opts.headers?.Authorization]) + '\n');
    if (canvasData.fail) return new Response('{}', {status: canvasData.fail});
    if (method !== 'GET') return Response.json({id: 4242, marked_complete: true});
    const cid = (url.match(/courses\/(\d+)\//) || [])[1];
    const body = url.includes('/modules?') ? (canvasData.m || {})[cid] || [] : url.includes('/students/submissions') ? (canvasData.g || {})[cid] || [] : url.includes('/planner/items') ? canvasData.p : url.includes('/courses?') ? canvasData.c : canvasData.a;
    return Response.json(body);
  }
  return realFetch(url, opts);
};

let clock = 0;  // tests can move the server's clock forward
const realNow = Date.now; Date.now = () => realNow() + clock;
http.createServer(async (req, res) => {
  if (req.url.startsWith('/__cron')) {
    const u = new URL('http://x' + req.url); clock += +(u.searchParams.get('advance') || 0);
    const waits = []; await worker.scheduled({cron: u.searchParams.get('c')}, env, {waitUntil: p => waits.push(p)}); await Promise.all(waits);
    res.end('ok'); return;
  }
  const chunks = []; for await (const c of req) chunks.push(c);
  const body = chunks.length ? Buffer.concat(chunks) : undefined;
  const r = await worker.fetch(new Request('http://127.0.0.1:' + port + req.url, {method: req.method, headers: req.headers, body: ['GET', 'HEAD'].includes(req.method) ? undefined : body}), env, {waitUntil() {}});
  res.writeHead(r.status, Object.fromEntries(r.headers));
  res.end(Buffer.from(await r.arrayBuffer()));
}).listen(port, () => console.log('dev server on', port));
