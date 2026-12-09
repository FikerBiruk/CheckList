# Builds the phone version (docs/) from ui/index.html. GitHub Pages serves it.
import json, os, sys
v = sys.argv[1]
os.makedirs('docs', exist_ok=True)
s = open('ui/index.html').read()
head = f'''<link rel="manifest" href="manifest.webmanifest">
<link rel="apple-touch-icon" href="icon-192.png">
<meta name="apple-mobile-web-app-capable" content="yes">
<meta name="mobile-web-app-capable" content="yes">
<meta name="apple-mobile-web-app-title" content="CheckList">
<meta name="theme-color" content="#202020">
<script>window.CL_VERSION = {json.dumps(v)};</script>
'''
assert '</head>' in s
open('docs/index.html', 'w').write(s.replace('</head>', head + '</head>', 1))
json.dump({'name': 'CheckList', 'short_name': 'CheckList', 'display': 'standalone', 'background_color': '#202020', 'theme_color': '#202020',
           'icons': [{'src': 'icon-192.png', 'sizes': '192x192', 'type': 'image/png'}, {'src': 'icon-512.png', 'sizes': '512x512', 'type': 'image/png'}]},
          open('docs/manifest.webmanifest', 'w'), indent=1)
open('docs/.nojekyll', 'w').close()
# The phone's notification helper. It shows notifications the sync server sends,
# and opens CheckList when you tap one.
open('docs/sw.js', 'w').write('''// CheckList phone notifications
self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', e => e.waitUntil(self.clients.claim()));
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
''')
print('docs built', v)
