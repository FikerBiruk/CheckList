# Packs sync/canvas.py and sync/canvas.yml into ui/index.html so the app can
# put them in the user's sync repo.
import json, re, sys
root = sys.argv[1] if len(sys.argv) > 1 else '.'
files = {
    '.github/canvas.py': open(f'{root}/sync/canvas.py').read(),
    '.github/workflows/canvas.yml': open(f'{root}/sync/canvas.yml').read(),
    'README.md': '# CheckList sync\n\nThis private repo keeps CheckList the same on your phone and computers. CheckList writes these files itself.\nKeep this repo private.\n',
}
p = f'{root}/ui/index.html'
s = open(p).read()
blob = json.dumps(files).replace('</', '<\\/')
s, n = re.subn(r'/\*SYNC_FILES\*/.*?/\*END\*/', lambda m: '/*SYNC_FILES*/' + blob + '/*END*/', s, flags=re.S)
assert n == 1, n
open(p, 'w').write(s)
print('packed', len(blob))
