import re,sys,collections,os,json
rnd=sys.argv[1]; ngroups=int(sys.argv[2])
BS=chr(92)
byfile=collections.defaultdict(list)
pat=re.compile('^(src['+BS+BS+'/][^:]+):([0-9]+):([0-9]+): (error.*)$')
for l in open('.check/round%s.txt'%rnd,encoding='utf8',errors='ignore'):
    m=pat.match(l.rstrip('\n'))
    if m: byfile[m.group(1).replace(BS,'/')].append(l.rstrip('\n').replace(BS,'/'))
files=sorted(byfile,key=lambda f:-len(byfile[f]))
groups=[[] for _ in range(ngroups)]; sizes=[0]*ngroups
# keep files of the same directory together when cheap: simple greedy by size
for f in files:
    i=sizes.index(min(sizes)); groups[i].append(f); sizes[i]+=len(byfile[f])
os.makedirs('.check/r%s'%rnd,exist_ok=True)
for i,g in enumerate(groups):
    with open('.check/r%s/g%02d.txt'%(rnd,i+1),'w',encoding='utf8') as fh:
        for f in g:
            fh.write('\n'.join(byfile[f])+'\n')
    print('g%02d'%(i+1),sizes[i],'errors',len(g),'files')
json.dump({('g%02d'%(i+1)):g for i,g in enumerate(groups)},open('.check/r%s/groups.json'%rnd,'w'),indent=1)
print('total files',len(files),'errors',sum(sizes))
