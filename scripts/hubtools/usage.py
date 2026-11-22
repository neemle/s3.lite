import os
import json,os,re,sys,collections
BS=chr(92)
base=os.path.abspath(os.environ.get('HUBS_REPO','.'))
roots=[base+'/crates',base+'/tests',base+'/src']
group=sys.argv[2].split(',')   # path fragments of the hub group
sigs=json.load(open(sys.argv[1]))
names={s['name'] for s in sigs}
cnt=collections.Counter(); where=collections.defaultdict(set)
for root in roots:
    for r,d,fs in os.walk(root):
        for f in fs:
            if not f.endswith('.rs'): continue
            p=(r+'/'+f).replace(BS,'/')
            if any(g in p for g in group): continue
            t=open(p,encoding='utf8',errors='ignore').read()
            for m in re.finditer(r'[.:]([a-z_0-9]+)\s*(?:::<[^>]*>)?\(',t):
                n=m.group(1)
                if n in names:
                    cnt[n]+=1; where[n].add(p.split('/crates/')[-1].split('/')[0])
for n,c in cnt.most_common():
    s=[x for x in sigs if x['name']==n][0]
    print(c,s['vis'] or 'priv',n,sorted(where[n]))
