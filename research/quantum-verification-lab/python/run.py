"""Independent exact CSS checks and numerical graph/design experiments."""
from pathlib import Path
import csv
import math
from fractions import Fraction
import numpy as np

ROOT = Path(__file__).resolve().parents[1]

def span(gs):
    s={0}
    for g in gs:
        s |= {x^g for x in s}
    return s

def parse(s):
    return [] if s=='-' else list(map(int,s.split(';')))

def css(n, gx, gz, p, q):
    x,z=span(gx),span(gz)
    mask=(1<<n)-1
    assert n%2 and all(0<=v<=mask and v.bit_count()%2==0 for v in x|z)
    assert len(x)*len(z)==1<<(n-1)
    assert all((a&b).bit_count()%2==0 for a in x for b in z)
    def weights(c): return [(mask^a).bit_count() for a in c]
    P=sum(p**(n-a.bit_count())*q**a.bit_count() for a in x)
    Q=sum(q**(n-a.bit_count())*p**a.bit_count() for a in x)
    # Exact dual-coset / MacWilliams identity at arbitrary integer p,q.
    assert len(z)*(P-Q)==sum((p+q)**(n-w)*(p-q)**w for w in weights(z))
    return P,Q,min(weights(x)),min(weights(z))

def walk(a,t):
    lam,v=np.linalg.eigh(a)
    return (v*np.exp(1j*t*lam))@v.T

def cyclic_projector(a):
    n=len(a)
    # Group numerically equal eigenvalues before projecting the all-ones vector.
    lam,v=np.linalg.eigh(a)
    cols=[]; i=0
    while i<n:
        j=i+1
        while j<n and abs(lam[j]-lam[i])<1e-9:
            j+=1
        g=v[:,i:j]@(v[:,i:j].T@np.ones(n))
        if np.linalg.norm(g)>1e-9: cols.append(g/np.linalg.norm(g))
        i=j
    b=np.column_stack(cols)
    return b@b.T

def graph(a,t):
    n=len(a); b=np.ones((n,n))-np.eye(n)-a; p=cyclic_projector(a)
    assert np.allclose(p,cyclic_projector(b),atol=1e-8)
    delta=walk(b,t)-np.exp(-1j*t)*walk(a,-t)
    assert np.allclose(delta,p@delta@p,atol=1e-8)
    bound=2*np.sqrt(np.outer(np.diag(p),np.diag(p)))
    assert np.all(np.abs(delta)<=bound+1e-8)
    return np.abs(delta),bound,p

def witness(k,d=2):
    # Stable algebraic form: sqrt(a*b)-a = -(a-b)/(1+sqrt(b/a)).
    a=k+1; b=k+1/d
    return -(1-1/d)/(1+math.sqrt(b/a))

def realign(r,d):
    return r.reshape(d,d,d,d).transpose(0,2,1,3).reshape(d*d,d*d)

def design_test():
    d=2; I=np.eye(d,dtype=complex)
    S=[np.array([[0,1],[1,0]]),np.array([[0,-1j],[1j,0]]),np.diag([1,-1])]
    E=[(I+s*M)/2 for M in S for s in [-1,1]]
    F=np.eye(d*d).reshape(d,d,d,d).transpose(0,1,3,2).reshape(d*d,d*d)
    phi=I.reshape(-1)/math.sqrt(d); proj=np.outer(phi,phi.conj())
    rng=np.random.default_rng(402)
    rho0=np.kron(np.diag([1,0]),I/2)
    states=[rho0,proj]
    for _ in range(24):
        R=rng.normal(size=(4,4))+1j*rng.normal(size=(4,4))
        rho=R@R.conj().T; states.append(rho/np.trace(rho))
    prev=None
    for k in [1,2,4,10,100]:
        es=E+([math.sqrt(k-1)*I] if k>1 else [])
        assert np.allclose(sum(np.kron(x,x) for x in es),k*np.eye(4)+F)
        V=np.column_stack([x.reshape(-1) for x in es])
        assert np.allclose(V@V.conj().T,np.eye(4)+2*k*proj)
        D=np.eye(4)+(math.sqrt(1+2*k)-1)*proj
        vals=[]
        for rho in states:
            direct=np.array([[np.trace(rho@np.kron(x,y)) for y in es] for x in es])
            fact=D@realign(rho,2)@F@D
            v=np.linalg.svd(direct,compute_uv=False).sum()-k-1
            w=np.linalg.svd(fact,compute_uv=False).sum()-k-1
            assert abs(v-w)<1e-9
            vals.append(w)
        assert abs(vals[0]-witness(k))<1e-9
        assert abs(vals[1]-1)<1e-9
        if prev is not None: assert all(a>=b-1e-9 for a,b in zip(vals,prev))
        prev=vals
        print(f'design k={k:3}: product={vals[0]: .9f}, Bell={vals[1]: .9f}')


def exact_error_orders():
    for n,gx,gz in [(7,[15,51,85],[15,51,85]),(3,[3,6],[]),(3,[],[3,6])]:
        def f(z):
            P,Q,dx,dz=css(n,gx,gz,z.numerator,z.denominator)
            return Fraction(P,Q)
        _,_,dx,dz=css(n,gx,gz,1,10)
        a,b=Fraction(1,100),Fraction(1,1000)
        for name,local,expected in [
            ("zero",lambda e:f(e),dx),
            ("infinity",lambda e:1/f(1/e),dx),
            ("plus",lambda e:f(1+e)-1,dz),
            ("minus",lambda e:f(-1+e)+1,dz),
        ]:
            slope=math.log10(float(abs(local(a)/local(b))))
            assert abs(slope-expected)<.03,(name,slope,expected)
            print(f"CSS n={n} dx={dx} dz={dz} {name}: slope={slope:.6f}, expected={expected}")

def fault_model():
    # Hypothetical independent false-accept events, not an adversarial guarantee.
    p=Fraction(1,100); q=Fraction(1,1000)
    unanimous=p**3
    majority=3*p*p*(1-p)+p**3
    common_mode=q+(1-q)*unanimous
    assert unanimous==Fraction(1,1_000_000)
    assert majority==Fraction(298,1_000_000)
    assert common_mode==Fraction(1_000_999,1_000_000_000)
    print(f"Hypothetical false accept p={float(p):.3g}: unanimous={float(unanimous):.9g}, majority={float(majority):.9g}, shared failure={float(common_mode):.9g}")

def main():
    for r in csv.DictReader((ROOT/'fixtures/css.csv').open()):
        got=css(int(r['n']),parse(r['xgens']),parse(r['zgens']),int(r['p']),int(r['q']))
        assert got==tuple(int(r[k]) for k in ('P','Q','dx','dz')), (r,got)
        print(r['case'],got)
    star=np.zeros((5,5));star[0,1:]=star[1:,0]=1
    reg=np.ones((5,5))-np.eye(5)
    for r in csv.DictReader((ROOT/'fixtures/continuous.csv').open()):
        kind=r['case']; t=float(r['t_or_k']); expected=float(r['observed'])
        if kind=='product_d2': got=witness(t)
        else:
            a=reg if kind=='regular_5' else star
            u,v=(1,2) if kind=='star_leaf' else (0,0)
            obs,b,p=graph(a,t); got=obs[u,v]
            assert abs(b[u,v]-float(r['bound']))<1e-8
        assert abs(got-expected)<1e-8,(kind,t,got,expected)
    # Exact-attainment example in the paper: K5 union K8 union K12.
    cliques=np.zeros((25,25)); start=0
    for s in (5,8,12):
        cliques[start:start+s,start:start+s]=np.ones((s,s))-np.eye(s);start+=s
    obs,b,p=graph(cliques,math.pi)
    assert abs(obs[0,1]-b[0,1])<1e-8
    assert obs[5,6]<b[5,6]-1e-8 and obs[13,14]<b[13,14]-1e-8
    print('K5 union K8 union K12: equality at pi within K5, not K8 or K12')
    empty=np.zeros((4,4)); _,_,p=graph(empty,math.pi/4)
    assert np.allclose(p,np.ones((4,4))/4)
    exact_error_orders()
    design_test()
    fault_model()
    print('Python: all checks PASS')

if __name__=='__main__': main()
