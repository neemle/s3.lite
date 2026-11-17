import json,os,glob
own=json.load(open('vendor-owners.json'))
BS=chr(92)
def lines(p):
    try: return sum(1 for _ in open(p,encoding='utf8',errors='ignore'))
    except Exception: return 0
groups={}
for n,g in own.items():
    p='src/vendor/%s.rs'%n
    if lines(p)<=6: groups.setdefault(g,[]).append(p)
pk="policy env net sync time wildcard os console url workers ldap go_ldap certs mimedb etcd xtime trie quick words sys sftp set randreader ellipses".split()
groups['G5']=['src/pkg/%s.rs'%n for n in pk if lines('src/pkg/%s.rs'%n)<=6]
g6=[f for f in glob.glob('src/admin_types/*.rs') if not f.endswith('mod.rs') and lines(f)<=6]+[f for f in glob.glob('src/s3_client/pkg/*.rs') if not f.endswith('mod.rs') and lines(f)<=6]+[f for f in ['src/sio.rs','src/kms_go.rs'] if lines(f)<=6]+['src/internal/jwt_v4.rs']
groups['G6']=[f.replace(BS,'/') for f in g6]
for g,v in sorted(groups.items()): print(g,len(v),' '.join(os.path.basename(x)[:-3] for x in v))
json.dump(groups,open('shim-untouched.json','w'),indent=1)
