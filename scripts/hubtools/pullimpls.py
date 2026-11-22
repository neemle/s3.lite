import os,re,subprocess,sys
src=sys.argv[1]; dest=sys.argv[2]; names=sys.argv[3:]
for root,dirs,files in os.walk(src):
    for f in files:
        if not f.endswith('.rs'): continue
        p=os.path.join(root,f)
        t=open(p,encoding='utf8',errors='ignore',newline='').read()
        todo=[n for n in names if re.search(r'^impl(?:<[^>]*>)?\s+(?:[\w:<>, ]+\s+for\s+)?%s(?:<[^>]*>)?\s*\{'%re.escape(n),t,re.M)]
        if todo:
            subprocess.check_call([sys.executable,os.path.join(os.path.dirname(os.path.abspath(__file__)), 'cutitem.py'),p,dest]+['impl:'+n for n in todo])
