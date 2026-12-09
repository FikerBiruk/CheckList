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
const env = {DB: {prepare: sql => stmt(sql), batch: async list => Promise.all(list.map(s => s.run()))}, ENC_KEY: Buffer.from(crypto.getRandomValues(new Uint8Array(32))).toString('base64')};
globalThis.caches = {default: {match: async () => undefined, put: async () => {}}};

export const canvasLog = [];
const realFetch = globalThis.fetch;
globalThis.fetch = async (url, opts = {}) => {
  url = String(url);
  if (url.startsWith('https://raw.githubusercontent.com/FikerBiruk/CheckList/main/docs/')) {
    const f = new URL('../docs/' + url.split('/docs/')[1], import.meta.url);
    return fs.existsSync(f) ? new Response(fs.readFileSync(f)) : new Response('nope', {status: 404});
  }
  if (url.startsWith('https://mcpsmd.instructure.com/api/v1/')) {
    const method = opts.method || 'GET', canvasData = JSON.parse(fs.readFileSync(process.env.FAKE_CANVAS, 'utf8'));
    canvasLog.push([method, url.split('/api/v1')[1], opts.body || null]);
    fs.appendFileSync(process.env.FAKE_CANVAS + '.log', JSON.stringify([method, url.split('/api/v1')[1], opts.body || null, opts.headers?.Authorization]) + '\n');
    if (canvasData.fail) return new Response('{}', {status: canvasData.fail});
    if (method !== 'GET') return Response.json({id: 4242, marked_complete: true});
    const body = url.includes('/planner/items') ? canvasData.p : url.includes('/courses?') ? canvasData.c : canvasData.a;
    return Response.json(body);
  }
  return realFetch(url, opts);
};

http.createServer(async (req, res) => {
  const chunks = []; for await (const c of req) chunks.push(c);
  const body = chunks.length ? Buffer.concat(chunks) : undefined;
  const r = await worker.fetch(new Request('http://127.0.0.1:' + port + req.url, {method: req.method, headers: req.headers, body: ['GET', 'HEAD'].includes(req.method) ? undefined : body}), env, {waitUntil() {}});
  res.writeHead(r.status, Object.fromEntries(r.headers));
  res.end(Buffer.from(await r.arrayBuffer()));
}).listen(port, () => console.log('dev server on', port));
