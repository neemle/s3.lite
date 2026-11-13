import re,sys,collections,os,json
rnd=sys.argv[1]; n=int(sys.argv[2])
BS=chr(92)
pat=re.compile('^(src['+BS+BS+'/][^:]+):([0-9]+):([0-9]+): (error.*)$')
byfile=collections.defaultdict(list)
for l in open('.check/round%s.txt'%rnd,encoding='utf8',errors='ignore'):
    m=pat.match(l.rstrip('\n'))
    if m: byfile[m.group(1).replace(BS,'/')].append(l.rstrip('\n').replace(BS,'/'))
files=sorted(byfile)
total=sum(len(v) for v in byfile.values()); target=total/n
groups=[];cur=[];sz=0
for f in files:
    cur.append(f); sz+=len(byfile[f])
    if sz>=target and len(groups)<n-1:
        groups.append((cur,sz)); cur=[]; sz=0
if cur: groups.append((cur,sz))
os.makedirs('.check/r%s'%rnd,exist_ok=True)
for i,(g,s) in enumerate(groups):
    with open('.check/r%s/g%02d.txt'%(rnd,i+1),'w',encoding='utf8') as fh:
        for f in g: fh.write('\n'.join(byfile[f])+'\n')
    print('g%02d'%(i+1),s,'errors',len(g),'files',g[0].split('/',1)[1][:40])
print('total',total,'files',len(files),'groups',len(groups))
