import json,sys,subprocess,os
BS=chr(92)
rnd=sys.argv[1]
p=subprocess.Popen(['cargo','check','--keep-going','--message-format','json'],stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,encoding='utf8',errors='ignore')
short=open('.check/round%s.txt'%rnd,'w',encoding='utf8'); full=open('.check/round%s.full.txt'%rnd,'w',encoding='utf8')
n=0
for line in p.stdout:
    try: m=json.loads(line)
    except Exception: continue
    if m.get('reason')!='compiler-message': continue
    d=m['message']
    if d.get('level')!='error': continue
    code=(d.get('code') or {}).get('code')
    sp=[s for s in d.get('spans',[]) if s.get('is_primary')]
    if not sp: continue
    s=sp[0]; f=s['file_name'].replace('/',BS)
    short.write('%s:%d:%d: error%s: %s\n'%(f,s['line_start'],s['column_start'],('[%s]'%code) if code else '',d['message'])); n+=1
    full.write(d.get('rendered','')+'\n')
p.wait(); print('errors',n)
