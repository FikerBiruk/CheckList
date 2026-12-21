// CheckList phone app helper, version 2.10.0
// 1) Keeps a copy of the app so it opens instantly and works with no signal.
// 2) Shows notifications the sync server sends.
const SHELL = 'cl-shell-1', FILES = ['./', 'manifest.webmanifest', 'icon-192.png', 'icon-512.png'];
self.addEventListener('install', e => { self.skipWaiting(); e.waitUntil(caches.open(SHELL).then(c => c.addAll(FILES)).catch(() => {})); });
self.addEventListener('activate', e => e.waitUntil(self.clients.claim()));
self.addEventListener('fetch', e => {
  const r = e.request, u = new URL(r.url);
  if (r.method !== 'GET' || u.origin !== location.origin || u.pathname.startsWith('/api/')) return;
  const page = r.mode === 'navigate' || u.pathname === '/' || u.pathname.endsWith('/index.html');
  const key = page ? './' : r;
  e.respondWith(caches.open(SHELL).then(async c => {
    const have = await c.match(key, {ignoreSearch: true});
    const fresh = fetch(page ? './' : r, {cache: 'no-cache'}).then(async res => {
      if (!res.ok) return res;
      if (page && have) {
        const [a, b] = await Promise.all([have.clone().text(), res.clone().text()]);
        if (a !== b) { await c.put(key, res.clone()); (await self.clients.matchAll({type: 'window'})).forEach(w => w.postMessage({updated: true})); return res; }
      }
      await c.put(key, res.clone()); return res;
    });
    if (have) { e.waitUntil(fresh.catch(() => {})); return have; }
    return fresh.catch(() => new Response('<!doctype html><meta name=viewport content="width=device-width"><body style="font:16px system-ui;padding:40px;text-align:center;color:#888">You\'re offline. Open CheckList again when you\'re connected.</body>', {headers: {'Content-Type': 'text/html'}}));
  }));
});
self.addEventListener('push', e => {
  let d = {};
  try { d = e.data ? e.data.json() : {}; } catch (er) { d = {title: 'CheckList', body: e.data ? e.data.text() : ''}; }
  e.waitUntil(self.registration.showNotification(d.title || 'CheckList', {body: d.body || '', tag: d.tag || undefined, icon: 'icon-192.png', badge: 'icon-192.png', data: {view: d.view || 'today'}}));
});
self.addEventListener('notificationclick', e => {
  e.notification.close();
  const view = (e.notification.data && e.notification.data.view) || 'today';
  e.waitUntil(self.clients.matchAll({type: 'window', includeUncontrolled: true}).then(list => {
    for (const c of list) { c.postMessage({go: view}); return c.focus(); }
    return self.clients.openWindow('./?v=' + encodeURIComponent(view));
  }));
});
