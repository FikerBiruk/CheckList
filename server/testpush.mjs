// Test helper that plays the phone's side of Web Push (RFC 8291 / RFC 8292).
//   node testpush.mjs gen              -> a phone's keys as JSON
//   node testpush.mjs read LOG KEYS    -> decrypts each sent notification, checks its signature
import fs from 'node:fs';
const enc = new TextEncoder();
const b64u = b => Buffer.from(b).toString('base64url');
const unb64 = s => new Uint8Array(Buffer.from(s, 'base64url'));
const cat = (...a) => { const o = new Uint8Array(a.reduce((n, x) => n + x.length, 0)); let i = 0; for (const x of a) { o.set(x, i); i += x.length; } return o; };
async function hkdf(salt, ikm, info, n) { const k = await crypto.subtle.importKey('raw', ikm, 'HKDF', false, ['deriveBits']); return new Uint8Array(await crypto.subtle.deriveBits({name: 'HKDF', hash: 'SHA-256', salt, info}, k, n * 8)); }

if (process.argv[2] === 'gen') {
  const kp = await crypto.subtle.generateKey({name: 'ECDH', namedCurve: 'P-256'}, true, ['deriveBits']);
  const pub = new Uint8Array(await crypto.subtle.exportKey('raw', kp.publicKey));
  console.log(JSON.stringify({p256dh: b64u(pub), auth: b64u(crypto.getRandomValues(new Uint8Array(16))), jwk: await crypto.subtle.exportKey('jwk', kp.privateKey)}));
} else {
  const keys = JSON.parse(fs.readFileSync(process.argv[4], 'utf8')), out = [];
  const priv = await crypto.subtle.importKey('jwk', keys.jwk, {name: 'ECDH', namedCurve: 'P-256'}, false, ['deriveBits']);
  const ua = unb64(keys.p256dh), secret = unb64(keys.auth);
  for (const line of fs.readFileSync(process.argv[3], 'utf8').trim().split('\n').filter(Boolean)) {
    const {url, headers, body} = JSON.parse(line), b = new Uint8Array(Buffer.from(body, 'base64'));
    const salt = b.slice(0, 16), rs = new DataView(b.buffer, b.byteOffset + 16, 4).getUint32(0), idlen = b[20], asPub = b.slice(21, 21 + idlen), ct = b.slice(21 + idlen);
    const asKey = await crypto.subtle.importKey('raw', asPub, {name: 'ECDH', namedCurve: 'P-256'}, false, []);
    const shared = new Uint8Array(await crypto.subtle.deriveBits({name: 'ECDH', public: asKey}, priv, 256));
    const ikm = await hkdf(secret, shared, cat(enc.encode('WebPush: info\0'), ua, asPub), 32);
    const cek = await crypto.subtle.importKey('raw', await hkdf(salt, ikm, enc.encode('Content-Encoding: aes128gcm\0'), 16), 'AES-GCM', false, ['decrypt']);
    const nonce = await hkdf(salt, ikm, enc.encode('Content-Encoding: nonce\0'), 12);
    let pt = new Uint8Array(await crypto.subtle.decrypt({name: 'AES-GCM', iv: nonce}, cek, ct));
    let end = pt.length - 1; while (end >= 0 && pt[end] === 0) end--;
    if (pt[end] !== 2) throw new Error('missing last-record delimiter');
    const msg = JSON.parse(new TextDecoder().decode(pt.slice(0, end)));
    // VAPID: the JWT must be signed by the key in k=, for this push service, and not expired
    const m = headers.Authorization.match(/^vapid t=([^.]+)\.([^.]+)\.([^,]+), k=(.+)$/);
    const claims = JSON.parse(Buffer.from(m[2], 'base64url'));
    const vk = unb64(m[4]);
    const vkey = await crypto.subtle.importKey('raw', vk, {name: 'ECDSA', namedCurve: 'P-256'}, false, ['verify']);
    const ok = await crypto.subtle.verify({name: 'ECDSA', hash: 'SHA-256'}, vkey, unb64(m[3]), enc.encode(m[1] + '.' + m[2]));
    out.push({msg, sigOk: ok, aud: claims.aud, audOk: claims.aud === new URL(url).origin, expOk: claims.exp * 1000 > Date.now() && claims.exp * 1000 < Date.now() + 864e5 + 6e4, rs, encoding: headers['Content-Encoding'], ttl: headers.TTL});
  }
  console.log(JSON.stringify(out));
}
