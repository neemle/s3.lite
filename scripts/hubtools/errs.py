import json,sys,collections,re
BS=chr(92)
seen=set();out=[]
for line in open(sys.argv[1],encoding='utf8',errors='ignore'):
    if not line.startswith('{'): continue
    try: m=json.loads(line)
    except Exception: continue
    if m.get('reason')!='compiler-message': continue
    d=m['message']
    if d.get('level')!='error': continue
    code=(d.get('code') or {}).get('code') or ''
    sp=[s for s in d.get('spans',[]) if s.get('is_primary')]
    if not sp: continue
    s=sp[0]
    key=(s['file_name'],s['line_start'],s['column_start'],d['message'])
    if key in seen: continue
    seen.add(key)
    out.append('%s:%d:%d [%s] %s'%(s['file_name'],s['line_start'],s['column_start'],code,d['message'].split('\n')[0]))
lim=int(sys.argv[2]) if len(sys.argv)>2 else 80
c=collections.Counter(re.sub(r'`[^`]*`','`_`',o.split('] ',1)[1])[:70] for o in out)
print(len(out),'errors')
for k,v in c.most_common(15): print(v,k)
for o in out[:lim]: print(o)
