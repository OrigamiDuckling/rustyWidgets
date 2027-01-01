"""Collect notices from the exact locally resolved packages in Cargo.lock."""
from pathlib import Path
import tomllib
base=Path(__file__).resolve().parents[1]
src=Path.home()/'.cargo/registry/src'
parts=['rustyWidgets 0.1.9.2.1\nThird-party notices and licenses',
       'rf-glass | https://github.com/gelenmedya/rustyfiles\n'+(base/'crates/rf-glass/LICENSE').read_text(encoding="utf-8"),
       'Lua 5.4.8 | https://github.com/lua/lua\n'+(base/'vendor/lua/lua.h').read_text(encoding="utf-8").split('/******************************************************************************')[-1].split('****/')[0]]
texts={}
for pkg in tomllib.loads((base/'Cargo.lock').read_text(encoding='utf-8'))['package']:
 if not pkg.get('source','').startswith('registry'):continue
 name=pkg['name']+'-'+pkg['version']
 path=next(src.glob('*/'+name),None)
 if not path:continue
 manifest=tomllib.loads((path/'Cargo.toml').read_text(encoding='utf-8'))['package']
 license=manifest.get('license','See included notice')
 files=[p for p in path.iterdir() if p.is_file() and p.name.upper().startswith(('LICENSE','NOTICE','COPYING','COPYRIGHT','UNLICENSE'))]
 if not files:print('Missing',name)
 for f in files:
  text=f.read_text(encoding='utf-8',errors='replace').strip()
  texts.setdefault(text,[]).append(f"{name} | {license} | {f.name}")
for t,names in texts.items():parts.append('\n'.join(sorted(names))+'\n\n'+t)
(base/'THIRD_PARTY.txt').write_text('\n\n' .join(parts)+'\n',encoding='utf-8')
