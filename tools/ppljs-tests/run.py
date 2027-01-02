"""Runs pplc's own test programs through ppljs and node, and compares what
they print with what pplc's tests want.

  python3 tools/ppljs-tests/run.py <ppljs> [names…]

`na`: ppljs refuses the program, for threads, C or another thing that a browser
does not have. `system`: it needs files or other programs when it runs.
Exit code 1 when anything else differs."""
import glob, os, re, shutil, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor

if len(sys.argv) < 2:
    sys.exit(__doc__)
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../..")) + "/crates/"
B = os.path.abspath(sys.argv[1])
NAMES = sys.argv[2:]
W = tempfile.mkdtemp(prefix="ppljs-tests-")
env = dict(os.environ)
# Programs that need files, other programs or a folder for temporary files.
SYSTEM = {"files", "fs_notify", "echo_errors", "process_wait", "std_basics", "std_csv", "std_files", "std_files_safe", "std_fs_find", "std_json", "std_time", "std_time_range", "tests_pass", "log", "process"}

fs=sorted(glob.glob(ROOT+'ppl_codegen_c/tests/run/*.ppl'))+[ROOT+'ppl_sema/tests/check/ok_basics.ppl',ROOT+'ppl_sema/tests/check/ok_unions.ppl']
if NAMES: fs=[f for f in fs if any(a==os.path.basename(f)[:-4] for a in NAMES)]
def one_run(f):
    n=os.path.basename(f)[:-4]; js=f'{W}/c_{n}.js'
    try: c=subprocess.run([B,'build',os.path.basename(f),'-o',js],env=env,cwd=os.path.dirname(f),capture_output=True,text=True,timeout=60)
    except Exception as e: return n,'build',str(e)
    if c.returncode: return n,'na' if 'ppljs' in c.stderr or 'browser' in c.stderr else 'build',(c.stdout+c.stderr)[:1500]
    want=0; werr=[]
    for l in open(f):
        if not l.startswith('//!'): break
        l=l[3:].strip()
        if l.startswith('exit:'): want=int(l[5:])
        if l.startswith('stderr:'): werr.append(l[7:].strip())
    try: r=subprocess.run(['node','--stack-size=3900',js],capture_output=True,timeout=30)
    except Exception as e: return n,'run',str(e)[:300]
    o=r.stdout.decode('utf8','replace'); e=r.stderr.decode('utf8','replace')
    p=ROOT+'ppl_codegen_c/tests/run/'+n+'.out'
    w=open(p,newline='').read() if os.path.exists(p) else ''
    if o==w and r.returncode==want and all(x in e for x in werr): return n,'ok',''
    m=''
    if o!=w:
        a,b=w.split('\n'),o.split('\n')
        d=[(i+1,x,y) for i,(x,y) in enumerate(zip(a,b)) if x!=y][:4]
        m+=f'{len(a)} lines want, {len(b)} got; '+'; '.join(f'L{i}: want {x!r} got {y!r}' for i,x,y in d)
    return n,'bad',m+f' exit {r.returncode}/{want} '+e[:700]

P=[('p',d) for d in sorted(glob.glob(ROOT+'pplc/tests/'+'projects/*')) if os.path.isdir(d)]+[('r',f) for f in sorted(glob.glob(ROOT+'pplc/tests/'+'run_ppl/*.ppl'))]
if NAMES: P=[x for x in P if os.path.basename(x[1]).replace('.ppl','') in NAMES]
def one_project(j):
    k,d=j; n=os.path.basename(d).replace('.ppl',''); js=f'{W}/{k}_{n}.js'
    want=0; werr=[]; cwd=d
    if k=='p':
        cmd=open(d+'/cmd',newline='').read().split() if os.path.exists(d+'/cmd') else ['-c','main.ppl','.']
        if cmd[0]=='run': cmd=['build',*cmd[1:]]
        if cmd[0]=='test':
            r=subprocess.run([B,*cmd],cwd=cwd,env=env,capture_output=True,text=True,timeout=60)
            if os.path.exists(d+'/errors.txt'): return (n,'ok','') if r.stderr==open(d+'/errors.txt',newline='').read() else (n,'errdiff',r.stderr[:600])
            f,_,w=open(d+'/expected.txt',newline='').read().partition('\n'); 
            return (n,'ok','') if r.stdout==w else (n,'bad',(r.stdout+r.stderr)[:900])
        args=[B,*cmd,'-o',js]
        if os.path.exists(d+'/errors.txt'):
            r=subprocess.run(args,cwd=cwd,env=env,capture_output=True,text=True,timeout=60)
            return (n,'ok','') if r.stderr==open(d+'/errors.txt',newline='').read() else (n,'errdiff',r.stderr[:600])
        f,_,w=open(d+'/expected.txt',newline='').read().partition('\n'); want=int(f[6:])
        if os.path.exists(d+'/stderr.txt'): werr=[open(d+'/stderr.txt',newline='').read().rstrip()]
    else:
        cwd=ROOT+'pplc/tests/'+'run_ppl'; args=[B,'build',n+'.ppl','-o',js]; w=open(d[:-4]+'.out',newline='').read() if os.path.exists(d[:-4]+'.out') else ''
        for l in open(d):
            if not l.startswith('//!'): break
            l=l[3:].strip()
            if l.startswith('exit:'): want=int(l[5:])
            if l.startswith('stderr:'): werr.append(l[7:].strip())
    c=subprocess.run(args,cwd=cwd,env=env,capture_output=True,text=True,timeout=60)
    if c.returncode: return n,'na' if 'browser' in c.stderr else 'build',(c.stdout+c.stderr)[:1200]
    try: r=subprocess.run(['node','--stack-size=3900',js],cwd=cwd,capture_output=True,timeout=30)
    except Exception as e: return n,'run',str(e)[:200]
    o=r.stdout.decode('utf8','replace'); e=r.stderr.decode('utf8','replace')
    if o==w and r.returncode==want and all(x in e for x in werr): return n,'ok',''
    m=''
    if o!=w:
        a,b=w.split('\n'),o.split('\n')
        dd=[(i+1,x,y) for i,(x,y) in enumerate(zip(a,b)) if x!=y][:4]
        m+=f'{len(a)} lines want, {len(b)} got; '+'; '.join(f'L{i}: want {x[:200]!r} got {y[:200]!r}' for i,x,y in dd)
    return n,'bad',m+f' exit {r.returncode}/{want} '+e[:500]

def total(title, all_of_them, one):
    with ThreadPoolExecutor(4) as pool:
        results = list(pool.map(one, all_of_them))
    count, wrong = {}, False
    for name, state, text in results:
        state = "system" if state == "bad" and name in SYSTEM else state
        count[state] = count.get(state, 0) + 1
        if state in ("ok", "system") or state == "na" and not NAMES:
            continue
        wrong = wrong or state != "na"
        print("==", state, name, text)
    print(title + ":", ", ".join(f"{n} {s}" for s, n in sorted(count.items())))
    return wrong

try:
    first = total("run tests", fs, one_run)
    second = total("projects and programs", P, one_project)
finally:
    shutil.rmtree(W, ignore_errors=True)
sys.exit(1 if first or second else 0)
