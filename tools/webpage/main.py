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
print('docs built', v)
