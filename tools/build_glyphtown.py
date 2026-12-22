"""Glyphtown: a font whose text shapes itself into one rigid, rotating 3D street.
Real 3D faces: every wall/roof is a glyph under a variable affine; GPOS cursive anchors that vary with yaw keep neighbouring
characters joined in space; GSUB FeatureVariations picks the right paint order for each quarter turn."""
import math,sys,itertools,random,numpy as np
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.colorLib import builder as CB
from fontTools.ttLib import newTable
from fontTools.ttLib.tables import otTables as ot
from fontTools.varLib import builder as VB, featureVars
from fontTools.otlLib import builder as OB
from fontTools.feaLib.builder import addOpenTypeFeaturesFromString as fea
P=ot.PaintFormat; A=1000; K=5; FH=46
# ---------- variation space ----------
TH=[0]+[d for d in range(-180,181,15) if d]; TI=[32,20,60]; GR=[1,0]; TM=[0,.88,.882,1]; AX=['YAWW','TILT','GROW','TIME']
def tents(nodes,lo,df,hi):
    n=lambda v:(v-df)/(hi-df) if v>df else (v-df)/(df-lo) if v<df else 0.
    r={}
    for sgn in(1,-1):
        s=[0]+sorted((n(v) for v in nodes if n(v)*sgn>0),key=abs)
        for i in range(1,len(s)): r[s[i]]=(s[i-1],s[i],s[i+1] if i+1<len(s) else s[i])
    return [None]+[tuple(sorted(r[n(v)][::2]))[:1]+(n(v),)+tuple(sorted(r[n(v)][::2]))[1:] for v in nodes[1:]]
TN=[tents(TH,-180,0,180),tents(TI,20,32,60),tents(GR,0,1,1),tents(TM,0,0,1)]
R=lambda f:np.array([f(math.radians(t)) for t in TH]).reshape(-1,1,1,1)
c_,s_=R(math.cos),R(math.sin); S_=np.array([math.sin(math.radians(t)) for t in TI]).reshape(1,-1,1,1); C_=np.array([math.cos(math.radians(t)) for t in TI]).reshape(1,-1,1,1)
g_=np.array(GR,float).reshape(1,1,-1,1); t_=np.array(TM,float).reshape(1,1,1,-1); one=np.ones((len(TH),3,2,4)); gate=(t_>.881)*1.
def pos(x,y,z,m=0): X=x+m*t_; return [(X*c_-y*s_)*one,(S_*(X*s_+y*c_)+z*C_*g_)*one]
class Store:
    def __init__(s): s.reg=[]; s.ri={}; s.data={}; s.cache={}
    def add(s,fields,unit=1.):
        """fields: tensors over the node grid -> (defaults, VarIndexBase)"""
        rows=[]; masks=set()
        for F in fields:
            D=np.round(np.asarray(F*one*unit),6).copy()
            for a in range(4):
                d=np.take(D,[0],axis=a); sl=[slice(None)]*4; sl[a]=slice(1,None); D[tuple(sl)]-=d
            rows.append(D)
            for m in itertools.product((0,1),repeat=4):
                if any(m) and abs(D[tuple(slice(1,None) if q else 0 for q in m)]).max()>.4: masks.add(m)
        base=[r[0,0,0,0]/unit for r in rows]
        if not masks: return base,None
        mk=tuple(sorted(masks)); 
        if mk not in s.data:
            cols=[]
            for m in mk:
                for ix in itertools.product(*[range(1,D.shape[a]) if q else (0,) for a,q in enumerate(m)]):
                    r={AX[a]:TN[a][i] for a,i in enumerate(ix) if i}; k=tuple(sorted(r.items()))
                    if k not in s.ri: s.ri[k]=len(s.reg); s.reg.append({**{a:(0,0,0) for a in AX},**r})
                    cols.append((ix,s.ri[k]))
            s.data[mk]=(len(s.data),cols,[])
        o,cols,items=s.data[mk]; q=[[int(round(D[ix])) for ix,_ in cols] for D in rows]; key=(mk,str(q))
        if key not in s.cache: s.cache[key]=(o<<16)+len(items); items+=q
        return base,s.cache[key]
    def build(s): return VB.buildVarStore(VB.buildVarRegionList(s.reg,AX),[VB.buildVarData([r for _,r in cols],items,optimize=False) for o,cols,items in s.data.values()])
V=Store(); GV=Store()
# ---------- colours ----------
hx=lambda h:np.array([int(h[i:i+2],16)/255 for i in(0,2,4)])
COL=dict(grass='8fc26a',pave='e6dcc6',road='5b6272',line='f6f1df',soil='b58a5c',sand='f0d9a4',water='43a9d8',foam='c9ecf8',coral='f2735a',teal='2fa39a',cream='fbe6bd',blue='4f86d9',mustard='f2b33a',plum='9a62b0',white='f7f5ef',grey='a9b2bd',dark='3b4254',brown='8a5a3a',red='d8412f',pine='2f8f5b',leaf='5fb04c',pink='f59ab5',rock='8b8f9c',snow='ffffff',gold='ffc93c')
SH=dict(t=1.,f=.94,l=.84,r=.74,b=.66); pal=[];night=[];pi={}
def col(n,sh='t'):
    if (n,sh) not in pi:
        pi[n,sh]=len(pal)
        if n in SP: d,k=SP[n]
        else: b=hx(COL[n])*SH[sh]; d=tuple(b)+(1.,); k=tuple(np.clip(b*np.array([.26,.31,.5])+np.array([.02,.03,.08]),0,1))+(1.,)
        pal.append(tuple(map(float,d))); night.append(tuple(map(float,k)))
    return pi[n,sh]
o=lambda h,a=1.:tuple(hx(h))+(a,)
SP=dict(lit=(o('9fd6ee'),o('ffd873')),dim=(o('86c3e0'),o('27386b')),lamp=(o('fff3c4'),o('fff0b0')),glow=(o('ffd873',0.),o('ffc65a',.55)),glow0=(o('ffd873',0.),o('ffc65a',0.)),shadow=(o('1f2a44',.22),o('050a1e',.35)),sun=(o('ffd23f'),o('ffe27a')),sun2=(o('ff9f1c'),o('ffb53f')),halo=(o('ffe58a',.75),o('ffd25a',.6)),halo0=(o('ffe58a',0.),o('ffd25a',0.)),moon=(o('fffbe6'),o('fff6cf')),beacon=(o('e23b2e'),o('ff4b3a')),car1=(o('e8412f'),o('8c2a34')),head=(o('fff3c4'),o('fff7cf')))
# ---------- glyph shapes ----------
gl={'.notdef':TTGlyphPen(None).glyph()}; order=['.notdef']; shp={}
def shape(polys):
    k=tuple(tuple((int(round(x)),int(round(y))) for x,y in p) for p in polys)
    if k not in shp:
        pen=TTGlyphPen(None)
        for p in k: pen.moveTo(p[0]); [pen.lineTo(q) for q in p[1:]]; pen.closePath()
        n=f's{len(shp)}'; shp[k]=n; gl[n]=pen.glyph(); order.append(n)
    return shp[k]
rect=lambda a,b,c,d:[(a,b),(a,d),(c,d),(c,b)]
circ=lambda r,x=0,y=0,n=28:[(x+r*math.cos(-2*math.pi*i/n),y+r*math.sin(-2*math.pi*i/n)) for i in range(n)]
BAS={'xy':[c_,S_*s_,-s_,S_*c_],'xz':[c_,S_*s_,0*one,C_*g_],'yz':[-s_,S_*c_,0*one,C_*g_],'bb':[one,0*one,0*one,C_*g_],'gg':[one,0*one,0*one,S_],'uu':[g_*one,0*one,0*one,g_*one]}
def slope(dy,dz): return [c_,S_*s_,-s_*dy,S_*c_*dy+C_*g_*dz]
def solid(i): return dict(Format=P.PaintSolid,PaletteIndex=i,Alpha=1)
def fill(polys,paint): return dict(Format=P.PaintGlyph,Glyph=shape([[(x*K,y*K) for x,y in p] for p in polys]),Paint=paint if isinstance(paint,dict) else solid(paint))
def lay(L): return L[0] if len(L)==1 else dict(Format=P.PaintColrLayers,Layers=L)
def xf(b,L):
    d,i=V.add([f*one/K for f in(BAS[b] if isinstance(b,str) else b)]+[0*one,0*one],65536); T=dict(xx=d[0],yx=d[1],xy=d[2],yy=d[3],dx=0,dy=0)
    if i is None: return dict(Format=P.PaintTransform,Transform=T,Paint=lay(L))
    return dict(Format=P.PaintVarTransform,Transform={**T,'VarIndexBase':i},Paint=lay(L))
def at(x,y,z,L,m=0):
    d,i=V.add(pos(x,y,z,m)); L=lay(L)
    if i is None: return L if not any(d) else dict(Format=P.PaintTranslate,dx=round(d[0]),dy=round(d[1]),Paint=L)
    return dict(Format=P.PaintVarTranslate,dx=round(d[0]),dy=round(d[1]),VarIndexBase=i,Paint=L)
def spin(a,L):
    _,i=V.add([t_*a/180*one],16384); return dict(Format=P.PaintVarRotate,angle=0,VarIndexBase=i,Paint=lay(L))
def late(L):
    d,i=V.add([gate*one,gate*one],16384); return dict(Format=P.PaintVarScale,scaleX=0,scaleY=0,VarIndexBase=i,Paint=lay(L))
# quarter: (front/back visible, right/left visible, chain sign)
Q=[('f','r',1),('f','l',-1),('b','l',-1),('b','r',1)]
sg=lambda q:((1 if Q[q][1]=='l' else -1),(1 if Q[q][0]=='f' else -1))   # sign of sin, cos
def order_(q,items):   # items: (x,y,[paints]) far -> near
    a,b=sg(q); return [p for it in sorted(items,key=lambda i:-(i[0]*a+i[1]*b)) for p in it[2]]
def box(q,x,y,z,w,d,h,c,top=None,deco=None):
    fb,lr,_=Q[q]; o=[]
    o.append(at(x+(w/2 if lr=='r' else -w/2),y,z,[xf('yz',[fill([rect(-d/2,0,d/2,h)],col(c,lr))]+(deco(d,h) if deco else []))]))
    o.append(at(x,y+(-d/2 if fb=='f' else d/2),z,[xf('xz',[fill([rect(-w/2,0,w/2,h)],col(c,fb))]+(deco(w,h) if deco else []))]))
    o.append(at(x,y,z+h,[xf('xy',[fill([rect(-w/2,-d/2,w/2,d/2)],col(top or c))])])); return o
wc={}
def windows(cols,floors,seed=0):
    def f(w,h):
        k=(cols,floors,round(w),seed)
        if k not in wc:
            r=random.Random(cols*100+seed); a=[];b=[]; m=w*.09; p=(w-2*m)/cols
            for i in range(floors):
                for j in range(cols): (a if r.random()<.55 else b).append(rect(-w/2+m+j*p+p*.16,i*FH+13,-w/2+m+(j+1)*p-p*.16,i*FH+37))
            wc[k]=[fill(z,col(n)) for z,n in((a,'lit'),(b,'dim')) if z]
        return wc[k]
    return f
def ball(x,y,z,r,c1,c2,halo=None):
    o=[]
    if halo: R2=r*2.3; o.append(fill([circ(R2)],dict(Format=P.PaintRadialGradient,ColorLine=dict(Extend='pad',ColorStop=[(0,col(halo)),(1,col(halo+'0'))]),x0=0,y0=0,r0=int(r*K*.8),x1=0,y1=0,r1=int(R2*K))))
    o.append(fill([circ(r)],dict(Format=P.PaintRadialGradient,ColorLine=dict(Extend='pad',ColorStop=[(0,c1),(1,c2)]),x0=int(-r*K*.35),y0=int(r*K*.4),r0=0,x1=0,y1=0,r1=int(r*K*1.05)))); return at(x,y,z,[xf('uu',o)])
def cone(x,y,z,r,h,c,cap=None,r2=0):
    b=[fill([[(-r,0),(-r2,h),(r2,h),(r,0)]],col(c,'f')),fill([[(r*.12,0),(r2*.12,h),(r2,h),(r,0)]],col(c,'r'))]
    if cap: b+=[fill([[(-r*.36,h*.64),(0,h),(r*.36,h*.64),(r*.18,h*.7),(0,h*.6),(-r*.18,h*.69)]],col(cap)),fill([[(r*.04,h*.62),(0,h),(r*.36,h*.64),(r*.18,h*.7)]],col(cap,'l'))]
    return [at(x,y,z,[xf('gg',[fill([[p for p in circ(r)]],col(c,'f')),fill([[(r*math.sin(t),-r*math.cos(t)) for t in [math.pi*i/14+.12 for i in range(14)]][::-1]],col(c,'r'))]),xf('bb',b)])]+([at(x,y,z+h,[xf('gg',[fill([circ(r2)],col(c))])])] if r2>40 else [])
def drum(x,y,z,r,h,c,deco=()):
    return [at(x,y,z,[xf('gg',[fill([circ(r)],col(c,'l'))]),xf('bb',[fill([rect(-r,0,r,h)],col(c,'f')),fill([rect(r*.35,0,r,h)],col(c,'l')),fill([rect(r*.75,0,r,h)],col(c,'r'))]+list(deco))]),at(x,y,z+h,[xf('gg',[fill([circ(r)],col(c))])])]
flat=lambda x,y,z,L:at(x,y,z,[xf('xy',L)])
def tree(x,y,k=1,kind=0):
    if kind: return [at(x,y,0,[xf('bb',[fill([rect(-14*k,0,14*k,90*k)],col('brown','l'))])]),ball(x,y,150*k,85*k,col('leaf'),col('pine','l'))]
    return [at(x,y,0,[xf('bb',[fill([rect(-13*k,0,13*k,60*k)],col('brown','l'))])])]+cone(x,y,50*k,90*k,170*k,'pine')+cone(x,y,140*k,66*k,150*k,'pine')
def lamp(x,y): return [at(x,y,0,[xf('bb',[fill([rect(-6,0,6,170)],col('dark'))])]),at(x,y,176,[xf('uu',[fill([circ(110)],dict(Format=P.PaintRadialGradient,ColorLine=dict(Extend='pad',ColorStop=[(0,col('glow')),(1,col('glow0'))]),x0=0,y0=0,r0=0,x1=0,y1=0,r1=110*K)),fill([circ(18)],col('lamp'))])])]
shadow=lambda x,y,w,d,e=90:flat(x,y,0,[fill([[(-w/2,-d/2),(-w/2,d/2),(-w/2+e,d/2+e*.7),(w/2+e,d/2+e*.7),(w/2+e,-d/2+e*.7),(w/2,-d/2)]],col('shadow'))])
def car(q,c,face):
    fb,lr,_=Q[q]; o=box(q,0,0,16,190,92,46,c)+box(q,-12*face,0,62,104,80,38,'dark',c); return o
base={}; clip={}
def glyph(n,L,h=900): base[n]=(P.PaintColrLayers,L); order.append(n); gl[n]=TTGlyphPen(None).glyph(); clip[n]=(-830,-700,830,int(max(900,h*.96+720)))
ref=lambda n:dict(Format=P.PaintColrGlyph,Glyph=n)
Y0=-320; PL=140   # road centre, plot centre
for q in range(4):   # shared ground, traffic
    fb,lr,ch=Q[q]
    slab=lambda c:[at(500 if lr=='r' else -500,0,-70,[xf('yz',[fill([rect(-502,0,502,70)],col(c,lr))])]),at(0,-500 if fb=='f' else 500,-70,[xf('xz',[fill([rect(-502,0,502,70)],col(c,fb))])])]
    road=[fill([rect(-502,-500,502,-165)],col('pave')),fill([rect(-502,-465,502,-195)],col('road')),fill([rect(-430,-335,-250,-325),rect(-90,-335,90,-325),rect(250,-335,430,-325)],col('line'))]
    glyph(f'_land{q}',slab('soil')+[flat(0,0,0,[fill([rect(-502,-502,502,502)],col('grass'))]+road)])
    glyph(f'_town{q}',slab('soil')+[flat(0,0,0,[fill([rect(-502,-502,502,502)],col('pave'))]+road)])
    T=[]
    for y,c,f in((-392,'car1',1),(-262,'cream',-1)):
        b=lambda x0,L:at(x0,y,0,L,f*A); body=car(q,c,f) if c!='car1' else car(q,'red',f)
        T.append((0,y,[b(-500*f,body)]+[late([b(-500*f-ch*A,body)])]))
    glyph(f'_cars{q}',order_(q,T))
def water(q,prev,nxt,extra=()):
    ch=Q[q][2]; L=nxt if ch<0 else prev; Rr=prev if ch<0 else nxt   # world-left / world-right bank
    fb,lr,_=Q[q]; o=[at(500 if lr=='r' else -500,0,-70,[xf('yz',[fill([rect(-502,0,502,70)],col('water',lr))])]),at(0,-500 if fb=='f' else 500,-70,[xf('xz',[fill([rect(-502,0,502,70)],col('water',fb))])])]
    g=[fill([rect(-502,-502,502,502)],col('water'))]
    w=[rect(x,y,x+110,y+12) for x,y in((-330,300),(120,360),(-60,180),(230,60),(-280,20),(60,-60),(-120,440))]
    d,i=V.add([0*one,-t_*one*0+t_*0],1); g.append(fill(w,col('foam')))
    bank=[rect(-502,-502,-420,502)]*bool(L)+[rect(420,-502,502,502)]*bool(Rr)
    if bank: g.append(fill(bank,col('sand')))
    g+=[fill([rect(-502,-480,502,-180)],col('white','l')),fill([rect(-502,-462,502,-198)],col('road')),fill([rect(-430,-335,-250,-325),rect(-90,-335,90,-325),rect(250,-335,430,-325)],col('line'))]
    return o+[flat(0,0,0,g)]
def boat(q): return box(q,0,PL,6,200,84,40,'red','cream')+[at(0,PL,46,[xf('xz',[fill([rect(-5,0,5,260)],col('brown')),fill([[(12,30),(12,250),(120,30)]],col('white')),fill([[(-110,30),(-12,215),(-12,30)]],col('white','l'))])])]
def house(q,x,y,w,d,h,c,rc,rh=130):
    fb,lr,_=Q[q]; s=1 if fb=='f' else -1; ov=26
    def deco(W,H): return [fill([rect(-W*.34,H*.3,-W*.12,H*.75)],col('lit')),fill([rect(W*.12,H*.3,W*.34,H*.75)],col('lit')),fill([rect(-W*.07,0,W*.07,H*.62)],col('brown'))]
    b=box(q,x,y,0,w,d,h,c,deco=deco)[:2]
    b.append(at(x+(w/2 if lr=='r' else -w/2),y,h,[xf('yz',[fill([[(-d/2,0),(0,rh),(d/2,0)]],col(c,lr))])]))
    L=math.hypot(d/2,rh); e=1+ov/L*1.2
    for sd,f in((s,'b' if s>0 else 'f'),(-s,'f' if s>0 else 'b')): b.append(at(x,y,h+rh,[xf(slope(sd*d/2/L,-rh/L),[fill([rect(-w/2-ov,0,w/2+ov,L*e)[::1]],col(rc,'t' if f=='f' else 'l'))])]))
    return b
def tower(q,n,st):
    H=n*FH; c=['coral','cream','teal','blue','mustard','white','plum','pink'][st%8]; y=PL
    if st in(2,6):   # two tiers
        a=max(1,int(n*.6)); b=n-a; o=box(q,0,y,0,560,480,a*FH,c,deco=windows(5,a,st))
        if b: o+=box(q,0,y,a*FH,360,320,b*FH,c,deco=windows(3,b,st+1))
        w=560
    elif st==5:
        w=440; r=230; deco=[fill([rect(r*math.sin(t)-r*.085*math.cos(t),24,r*math.sin(t)+r*.085*math.cos(t),max(H-22,30))],col(['lit','dim'][i%2])) for i,t in enumerate(math.radians(a) for a in range(-66,67,22))]
        o=drum(0,y,0,r,H,'white',deco)
    else:
        w,d=[(520,460),(460,460),0,(400,400),(600,400),0,0,(440,500)][st]; o=box(q,0,y,0,w,d,H,c,deco=windows(4 if w>420 else 3,n,st))
    top=H; 
    if n>6: o+=box(q,-40,y+20,top,130,110,40,'grey')
    if n>=24: o+=[at(60,y,top,[xf('bb',[fill([rect(-6,0,6,200)],col('dark'))])]),at(60,y,top+200,[xf('uu',[fill([circ(16)],col('beacon'))])])]
    return shadow(0,y,w,440),o,H+260
def pagoda(q):
    o=[];z=0
    for i in range(6):
        w=430-i*50; o+=box(q,0,PL,z,w,w,95,'red',deco=lambda W,H:[fill([rect(-W*.3,18,-W*.08,72),rect(W*.08,18,W*.3,72)],col('lit'))]); z+=95; o+=box(q,0,PL,z,w+110,w+110,22,'teal'); z+=22
    return o+cone(0,PL,z,40,150,'gold'),z+200
def wheel(q):
    s=1 if Q[q][0]=='f' else -1; z=540; Rr=430
    ann=lambda a,b:[circ(a,n=48),circ(b,n=48)[::-1]]
    sp=[[(math.cos(t)*30-math.sin(t)*4,math.sin(t)*30+math.cos(t)*4),(math.cos(t)*Rr-math.sin(t)*4,math.sin(t)*Rr+math.cos(t)*4),(math.cos(t)*Rr+math.sin(t)*4,math.sin(t)*Rr-math.cos(t)*4),(math.cos(t)*30+math.sin(t)*4,math.sin(t)*30-math.cos(t)*4)] for t in [i*math.pi/4 for i in range(8)]]
    rim=lambda c:[fill(ann(Rr,Rr-18),col(c)),fill(sp,col('white','l'))]; cab=lambda sh:[fill([circ(46,Rr*math.cos(i*math.pi/4),Rr*math.sin(i*math.pi/4),18) for i in range(8)],sh)]
    leg=lambda y,sh:at(0,y,0,[xf('xz',[fill([[(-250,0),(-12,z),(12,z),(-215,0)],[(250,0),(215,0),(-12,z),(12,z)]],col('blue',sh))])])
    pl=lambda y,L:at(0,y,z,[xf('xz',[spin(45,L)])])
    o=[leg(PL+75*s,'r'),pl(PL+42*s,rim('coral')+cab(col('coral','r'))),pl(PL+14*s,cab(col('coral','l')) ),pl(PL-14*s,cab(col('mustard','l'))),pl(PL-42*s,rim('coral')+cab(col('mustard'))+[fill([circ(20,Rr*math.cos(i*math.pi/4),Rr*math.sin(i*math.pi/4),12) for i in range(8)]+[circ(34)],col('lit'))]),leg(PL-75*s,'f')]
    return o,1100
def mill(q):
    s=1 if Q[q][0]=='f' else -1; z=520; bl=[]
    for i in range(4):
        t=i*math.pi/2; r=lambda x,y:(x*math.cos(t)-y*math.sin(t),x*math.sin(t)+y*math.cos(t)); bl.append([r(*p) for p in((20,-10),(20,70),(360,70),(360,-10))][::-1])
    ar=[at(0,PL-150,z,[xf('xz',[spin(90,[fill(bl,col('cream')),fill([circ(30)],col('brown'))])])])]
    body=cone(0,PL,0,190,z,'white',None,115)+cone(0,PL,z,135,120,'red')+[]
    return (body+ar if s>0 else ar+body),1000
def garden(q,seed,n=5):
    r=random.Random(seed); it=[]
    fl=[(r.uniform(-440,440),r.uniform(-110,450)) for _ in range(34)]
    for x,y in [(-330,330),(300,360),(-60,250),(330,40),(-340,0),(40,0)][:n]: it.append((x,y,tree(x+r.uniform(-30,30),y,r.uniform(.8,1.25),r.random()<.5)))
    return [flat(0,0,0,[fill([circ(15,x,y,8) for x,y in fl[i::3]],col(c)) for i,c in enumerate(('pink','mustard','white'))])],order_(q,it)
tiles={}   # name -> builder(q) -> (paints, height)
def std(g,f): return lambda q:(lambda r:([ref(f'_{g}{q}')]+r[0]+[None]+r[1],r[2]))(f(q))
def T(n,g,f): tiles[n]=(g,f)
for n in range(1,100): T(f'lou{n}','town',lambda q,n=n:tower(q,n,[3,0,5,4,2,7,1,6][n%8]))
for st in range(8):
    for n in range(2,61,2): T(f'b{st}_{n}','town',lambda q,n=n,st=st:tower(q,n,st))
def landmark(q):
    o=box(q,0,PL,0,560,520,14*FH,'teal',deco=windows(5,14,3))+box(q,0,PL,14*FH,430,400,14*FH,'teal',deco=windows(4,14,4))+box(q,0,PL,28*FH,300,280,10*FH,'teal',deco=windows(3,10,5)); z=38*FH
    return shadow(0,PL,560,500),o+cone(0,PL,z,110,330,'gold')+[at(0,PL,z+330,[xf('uu',[fill([circ(18)],col('beacon'))])])],z+420
T('lou','town',landmark)
for i,ch in enumerate('ABCDEFGHIJKLMNOPQRSTUVWXYZ'): T(f'L{ch}','town',lambda q,i=i:tower(q,2*(i+1),[0,3,7,4,1,5,2,6][i%8]))
T('pagoda','land',lambda q:(shadow(0,PL,440,440),)+pagoda(q)); T('wheel','land',lambda q:(shadow(0,PL,520,160),)+wheel(q)); T('mill','land',lambda q:(shadow(0,PL,300,300),)+mill(q))
T('mountain','land',lambda q:(shadow(0,PL,700,400,60),order_(q,[(-120,190,cone(-110,170,0,320,820,'rock','snow')),(270,60,cone(265,40,0,210,460,'rock','snow')),(-330,-70,tree(-360,-70,.8)),(60,-100,tree(40,-105,.7))]),900))
def sun(c1,c2,z): return lambda q:(garden(q,4,2)[0][0],order_(q,[(-330,330,tree(-330,330)),(330,380,tree(330,380,.9,1)),(0,100,[ball(0,PL,z,215,col(c1),col(c2),'halo')])]),z+500)
T('sun','land',sun('sun','sun2',720)); T('moon','land',sun('moon','sun',760))
for i,(c,rc) in enumerate([('cream','coral'),('white','teal'),('pink','plum'),('mustard','brown'),('blue','dark'),('coral','brown')]):
    T(f'house{i}','land',lambda q,c=c,rc=rc,i=i:(shadow(-40,PL,430,330,60),order_(q,[(-40,PL,house(q,-40,PL+20,430,330,190+20*(i%3),c,rc)),(340,-60,tree(360,-70,.75,i%2)),(-400,430,tree(-400,430,.8,(i+1)%2))]),420))
T('shop','town',lambda q:(shadow(0,PL,600,400,60),box(q,0,PL,0,600,420,230,'cream','white',lambda W,H:[fill([rect(-W*.42,40,W*.42,130)],col('lit')),fill([rect(-W*.46,140,W*.46,200)],col('coral')),fill([rect(-W*.46+i*W*.92/8,140,-W*.46+(i+.5)*W*.92/8,200) for i in range(8)],col('white'))]),300))
for i in range(4): T(f'park{i}','land',lambda q,i=i:(lambda g:(g[0][0],g[1],500))(garden(q,i+9,[6,3,4,5][i])))
T('plaza','town',lambda q:(flat(0,PL,0,[fill([circ(230)],col('white','l')),fill([circ(190)],col('water'))]),drum(0,PL,0,60,70,'white')+[ball(0,PL,120,40,col('foam'),col('water'))]+order_(q,[(-380,-90,lamp(-380,-90)),(380,400,lamp(380,400))]),400))
NEW_TILES=1

W_=lambda n:col('white') if n=='w' else col('grey')
def pole(x,y,hh,c='dark',flag=None): return at(x,y,0,[xf('bb',[fill([rect(-5,0,5,hh)],col(c))]+([fill([rect(5,hh-70,90,hh)],col(flag))] if flag else []))])
T('church','land',lambda q:(shadow(-40,PL,480,300,60),order_(q,[(-70,PL,house(q,-70,PL+20,360,290,210,'white','dark',150)),(180,PL,box(q,180,PL+20,0,130,130,430,'white')+cone(180,PL+20,430,96,230,'dark')),(-380,-60,tree(-380,-60,.8,1))]),760))
T('castle','land',lambda q:(shadow(0,PL,520,520,70),order_(q,[(0,PL,box(q,0,PL,0,430,430,190,'rock','grey'))]+[(sx*215,PL+sy*215,drum(sx*215,PL+sy*215,0,78,300,'rock')+cone(sx*215,PL+sy*215,300,92,150,'red')) for sx in(-1,1) for sy in(-1,1)]+[(0,PL+1,box(q,0,PL,190,150,150,170,'rock','grey')+[pole(0,PL,560,'dark','red')])]),700))
T('lighthouse','land',lambda q:(shadow(0,PL,260,260,70),cone(0,PL,0,135,560,'white',None,78)+cone(0,PL,150,120,140,'red',None,106)+cone(0,PL,400,95,110,'red',None,84)+drum(0,PL,560,62,66,'dark')+[ball(0,PL,598,36,col('lamp'),col('gold'),'halo')]+cone(0,PL,630,74,90,'red'),900))
T('factory','town',lambda q:(shadow(-30,PL,540,400,60),order_(q,[(-30,PL,box(q,-30,PL,0,540,400,200,'grey','white',windows(4,3,9))),(170,PL+81,drum(170,PL+80,200,46,330,'coral')+[ball(190,PL+80,610,62,col('white'),col('grey')),ball(240,PL+80,700,84,col('white'),col('grey'))]),(40,PL+80,drum(40,PL+80,200,46,240,'coral'))]),820))
T('stadium','town',lambda q:(shadow(0,PL,600,600,50),drum(0,PL,0,300,120,'white',[fill([rect(-300+i*50+14,30,-300+i*50+36,95) for i in range(12)],col('dim'))])+[flat(0,PL,121,[fill([circ(250)],col('grey')),fill([rect(-170,-100,170,100)],col('leaf')),fill([rect(-3,-100,3,100)],col('white'))])],320))
T('tent','land',lambda q:(shadow(0,PL,480,480,50),drum(0,PL,0,240,90,'white',[fill([rect(-240+i*80,0,-240+i*80+40,90) for i in range(6)],col('red','f'))])+cone(0,PL,90,250,260,'red','white')+[pole(0,PL,460,'dark','gold')],600))
T('farm','land',lambda q:(flat(0,PL,0,[fill([rect(-470,-130+i*100,470,-80+i*100) for i in range(6)],col('mustard'))]),order_(q,[(-220,PL+130,house(q,-220,PL+130,280,230,170,'red','brown',110)),(250,PL+160,drum(250,PL+160,0,72,290,'white')+cone(250,PL+160,290,78,80,'grey')),(300,-80,tree(300,-80,.7,1))]),520))
T('school','town',lambda q:(shadow(0,PL+30,600,340,60),order_(q,[(0,PL+30,box(q,0,PL+30,0,600,340,190,'mustard','coral',windows(6,4,5))),(-360,-100,[pole(-360,-100,330,'dark','red')])]),420))
T('hospital','town',lambda q:(shadow(0,PL,500,420,70),box(q,0,PL,0,500,420,6*FH+100,'white',None,lambda W,H:windows(4,6,2)(W,H)+[fill([rect(-16,H-88,16,H-14),rect(-42,H-64,42,H-38)],col('beacon'))]),560))
T('museum','town',lambda q:(shadow(0,PL,600,440,50),box(q,0,PL,0,600,440,30,'white')+box(q,0,PL,30,520,360,190,'cream',None,lambda W,H:[fill([rect(-W/2+W*(i+.3)/7,0,-W/2+W*(i+.7)/7,H) for i in range(7)],col('white'))])+box(q,0,PL,220,570,410,36,'white'),360))
T('station','town',lambda q:(flat(0,PL-150,0,[fill([rect(-502,-50,502,-38),rect(-502,38,502,50)],col('dark'))]+[fill([rect(-480+i*80,-58,-470+i*80,58) for i in range(13)],col('brown'))]),order_(q,[(0,PL+150,box(q,0,PL+150,0,640,220,150,'cream','coral',windows(6,2,3)))]+[(-230+i*230,PL-150,box(q,-230+i*230,PL-150,12,210,84,84,'red' if i==2 else 'blue','white',lambda W,H:[fill([rect(-W*.38,34,W*.38,66)],col('lit'))])) for i in range(3)]),380))
T('monument','town',lambda q:(shadow(0,PL,240,240,60),box(q,0,PL,0,240,240,60,'white')+cone(0,PL,60,62,560,'cream',None,28)+cone(0,PL,620,30,64,'gold'),760))
T('beach','land',lambda q:(flat(0,0,0,[fill([rect(-502,-165,502,502)],col('sand')),fill([rect(-502,300,502,502)],col('water')),fill([rect(-502,288,502,302)],col('foam'))]),order_(q,[(x,y,[pole(x,y,110,'white')]+cone(x,y,95,92,60,c,'white')) for x,y,c in((-250,60,'red'),(120,150,'blue'),(330,-40,'mustard'))]+[(-400,210,tree(-400,210,.9,1))]),300))
T('volcano','land',lambda q:(shadow(0,PL,660,660,60),cone(0,PL,0,330,500,'rock',None,96)+[at(0,PL,500,[xf('gg',[fill([circ(96)],col('red')),fill([circ(56)],col('gold'))])]),ball(30,PL,640,70,col('white'),col('grey')),ball(100,PL,780,100,col('white'),col('grey'))],1000))
T('cloud','land',lambda q:(garden(q,7,3)[0][0],order_(q,[(-330,330,tree(-330,330,.9)),(300,360,tree(300,360,.9,1)),(0,PL,[ball(-120,PL,640,105,col('white'),col('foam')),ball(140,PL,630,95,col('white'),col('foam')),ball(10,PL,690,150,col('white'),col('foam'))])]),1000))

# ---------- community models: one JSON file per tile in models/ ----------
import json,glob,re
EXTRA_WORDS={}; EXTRA_CHARS={}
def _part(q,p):
    t=p['type']; a=p.get('at',[0,0,0]); x,y,z=(list(a)+[0,0,0])[:3]; y+=PL; c=p.get('color','white')
    if t=='box':
        w,d,hh=p['size']; win=p.get('windows'); return x,y,box(q,x,y,z,w,d,hh,c,p.get('top'),windows(win[0],win[1],int(x+y)) if win else None)
    if t=='cylinder': return x,y,drum(x,y,z,p['radius'],p['height'],c)
    if t=='cone': return x,y,cone(x,y,z,p['radius'],p['height'],c,p.get('cap'),p.get('top_radius',0))
    if t=='sphere': return x,y,[ball(x,y,z,p['radius'],col(c),col(p.get('shade',c),'r'),'halo' if p.get('glow') else None)]
    if t=='house': w,d,hh=p['size']; return x,y,house(q,x,y,w,d,hh,c,p.get('roof','coral'),p.get('roof_height',130))
    if t=='tree': return x,y,tree(x,y,p.get('scale',1),1 if p.get('kind')=='round' else 0)
    if t=='pole': return x,y,[pole(x,y,p['height'],c,p.get('flag'))]
    raise ValueError(f"unknown part type {t!r}")
for fn in sorted(glob.glob('models/*.json')):
    m=json.load(open(fn,encoding='utf8')); n='m_'+re.sub(r'[^a-z0-9]','',m['name'].lower())
    for k,v in m.get('colors',{}).items(): COL[k]=v.lstrip('#')
    for p in m['parts']: _part(0,p)   # validate early
    fp=m.get('footprint',[420,420]); top=max((p.get('at',[0,0,0])+[0])[2]+(p.get('size',[0,0,0])[2] if 'size' in p else p.get('height',2*p.get('radius',0))) for p in m['parts'])
    T(n,'town' if m.get('ground','land')=='town' else 'land',lambda q,m=m,fp=fp,top=top:(shadow(0,PL,fp[0],fp[1],60),order_(q,[_part(q,p) for p in m['parts']]),top+260))
    for w in m.get('words',[]): EXTRA_WORDS[w.lower()]=n
    for ch in m.get('chars',[]): EXTRA_CHARS[ch]=n
    print('model',fn,'->',m.get('words',[]),m.get('chars',[]))
names=[]
def emit(n,q,L,h): glyph(f'{n}.q{q}' if q else n,L,h); 
for n,(g,f) in tiles.items():
    names.append(n)
    for q in range(4):
        sh,ob,h=f(q); near=[lamp(430,-130)] if g=='town' else []
        body=[sh]+order_(q,[(0,PL,ob)]+[(420,-140,l) for l in near]); cars=[ref(f'_cars{q}')]
        emit(n,q,[ref(f'_{g}{q}')]+(body+cars if Q[q][0]=='f' else cars+body),h)
WAT=['river','sea','flow','bridge','island']
for n in WAT:
    for p,x in itertools.product((1,0),repeat=2):
        m=n+('' if p else '.p')+('' if x else '.n'); names.append(m)
        for q in range(4):
            ob=boat(q) if n=='sea' else []; 
            if n=='flow': ob=order_(q,[(-200,260,box(q,-200,260,-10,90,70,40,'rock')),(160,60,box(q,160,60,-10,120,80,50,'rock'))])
            
            if n=='bridge': ob=order_(q,[(0,PL-150,box(q,0,PL-150,-10,100,70,74,'rock')),(0,PL+200,box(q,0,PL+200,-10,100,70,74,'rock')),(0,PL+25,box(q,0,PL+25,64,170,690,26,'grey','road'))])
            if n=='island': ob=[flat(0,PL+40,2,[fill([circ(215)],col('sand')),fill([circ(150)],col('grass'))])]+tree(-30,PL+60,1.15,1)+tree(90,PL-10,.8,1)
            cars=[ref(f'_cars{q}')]; emit(m,q,water(q,p,x)+(ob+cars if Q[q][0]=='f' else cars+ob),500)
# ---------- characters ----------
cmap={}
for u in range(0x4e00,0xa000): cmap[u]=f'b{(u*7+u//13)%8}_{4+2*((u*2654435761>>7)%19)}'   # every other Han character: a fixed building, 4 to 40 floors
SPE={'church':'堂','castle':'城堡','lighthouse':'灯','factory':'厂','stadium':'场','tent':'帐','farm':'田农','school':'校学','hospital':'医','museum':'馆','station':'站','monument':'碑','beach':'沙滩','volcano':'火','cloud':'云','bridge':'桥','island':'岛','lou':'楼樓厦','pagoda':'塔寺庙阁宫','wheel':'轮','mill':'风風','mountain':'山峰岭岳','sun':'日阳陽','moon':'月','shop':'店市','house0':'家','house1':'房','house2':'屋','house3':'村','park0':'树林木森','park1':'花','park2':'草园春','park3':'叶秋','plaza':'路　 广','river':'河江','sea':'海湖','flow':'流水溪川'}
for g,s in SPE.items():
    for ch in s: cmap[ord(ch)]=g
for k,g in EXTRA_CHARS.items():
    if len(k)==1: cmap[ord(k)]=g
for i,ch in enumerate('ABCDEFGHIJKLMNOPQRSTUVWXYZ'): cmap[ord(ch)]=cmap[ord(ch.lower())]=f'L{ch}'
for i,ch in enumerate('，。、！？；：,.!?;:-—…“”‘’"\'()（）《》·~'): cmap[ord(ch)]=f'park{i%4}'
for d in range(10): order.append(f'd{d}'); 
for d in range(10): n=f'd{d}'; order.remove(n); emit(n,0,[dict(Format=P.PaintColrGlyph,Glyph=f'lou{max(1,d*2)}')],d*2*FH+260); [emit(n,q,[dict(Format=P.PaintColrGlyph,Glyph=f'lou{max(1,d*2)}.q{q}')],d*2*FH+260) for q in(1,2,3)]; names.append(n); cmap[48+d]=n
u=lambda s:' '.join({**{}}.get(c,cmap[ord(c)]) for c in s)
F='languagesystem DFLT dflt;languagesystem latn dflt;languagesystem hani dflt;\nfeature ccmp {\n'
for n in range(99,0,-1):
    for a in('楼',): F+=f'sub lou {" ".join("d"+c for c in str(n))} by lou{n};\n'
WORDS=dict(mountain='mountain',hill='mountain',river='river',canal='river',sea='sea',ocean='sea',lake='sea',harbor='sea',water='flow',stream='flow',sun='sun',moon='moon',pagoda='pagoda',temple='pagoda',wheel='wheel',windmill='mill',mill='mill',forest='park0',tree='park0',wood='park0',garden='park1',flower='park1',park='park2',grass='park2',field='park3',house='house0',home='house1',cottage='house2',village='house3',shop='shop',store='shop',market='shop',plaza='plaza',square='plaza',church='church',chapel='church',castle='castle',fort='castle',lighthouse='lighthouse',factory='factory',stadium='stadium',arena='stadium',circus='tent',tent='tent',farm='farm',barn='farm',school='school',hospital='hospital',museum='museum',library='museum',bank='museum',station='station',train='station',monument='monument',statue='monument',beach='beach',volcano='volcano',cloud='cloud',bridge='bridge',island='island')
CN=dict(摩天轮='wheel',风车='mill',太阳='sun',月亮='moon',灯塔='lighthouse',火山='volcano',教堂='church',城堡='castle',医院='hospital',学校='school',车站='station',工厂='factory',博物馆='museum',体育场='stadium',沙滩='beach',马戏='tent',农场='farm',森林='park0',花园='park1',公园='park2')
WORDS.update(EXTRA_WORDS); CN.update({k:g for k,g in EXTRA_CHARS.items() if len(k)>1})
for n in range(99,0,-1): F+=f'sub {u("tower")} {" ".join("d"+c for c in str(n))} by lou{n};\n'
F+=f'sub {u("tower")} by lou;\n'
for w,g in sorted(WORDS.items(),key=lambda x:-len(x[0])): F+=f'sub {u(w)} by {g};\n'
for w,g in sorted(CN.items(),key=lambda x:-len(x[0])): F+=f'sub {u(w)} by {g};\n'
TOKS='|'.join(sorted(CN,key=lambda x:-len(x)))+'|tower|'+'|'.join(sorted(WORDS,key=lambda x:-len(x)))
import re as _re
_p='docs/index.html'; _h=open(_p,encoding='utf8').read(); _h2=_re.sub(r'/\*TOK\*/.*?/\*END\*/',lambda m:'/*TOK*/'+TOKS+'/*END*/',_h); assert '/*TOK*/' in _h2; open(_p,'w',encoding='utf8').write(_h2)
allw=' '.join(n+s for n in WAT for s in('','.p','.n','.p.n'))
F+='} ccmp;\n@W=['+allw+'];\n@W0=['+' '.join(WAT)+'];@Wp=['+' '.join(w+'.p' for w in WAT)+'];@Wn=['+' '.join(w+'.n' for w in WAT)+'];@Wpn=['+' '.join(w+'.p.n' for w in WAT)+'];\n'
F+='lookup PV {sub @W0 by @Wp;} PV;\nlookup NX {sub @W0 by @Wn; sub @Wp by @Wpn;} NX;\nfeature calt {lookup A {sub @W @W0\' lookup PV;} A;\nlookup B {sub [@W0 @Wp]\' lookup NX @W;} B;} calt;\n'
# ---------- assemble ----------
adv={n:A if n in base and n[0]!='_' else 0 for n in order}; fb=FontBuilder(1000,isTTF=True); fb.setupGlyphOrder(order); fb.setupCharacterMap(cmap); fb.setupGlyf(gl)
fb.setupHorizontalMetrics({n:(adv[n],getattr(gl[n],'xMin',0) or 0) for n in order}); fb.setupHorizontalHeader(ascent=800,descent=-200)
fb.setupNameTable(dict(familyName='Glyphtown',styleName='Regular',uniqueFontIdentifier='Glyphtown 1.0',fullName='Glyphtown',psName='Glyphtown',version='Version 1.000',copyright='Copyright 2026 The Glyphtown Project Authors (https://github.com/QirongWu625/Glyphtown)',licenseDescription='This Font Software is licensed under the SIL Open Font License, Version 1.1. This license is available with a FAQ at: https://openfontlicense.org',licenseInfoURL='https://openfontlicense.org')); fb.setupOS2(sTypoAscender=800,sTypoDescender=-200,usWinAscent=800,usWinDescent=200); fb.setupPost(keepGlyphNames=False)
fb.setupFvar([('YAWW',-180,0,180,'Yaw'),('TILT',20,32,60,'Tilt'),('GROW',0,1,1,'Grow'),('TIME',0,0,1,'Time')],[]); f=fb.font
fea(f,F)
att={}
for n in names:
    for q in range(4):
        s=Q[q][2]; an=[]
        for e in(-1,1):   # entry, exit
            d,i=GV.add([x for x in pos(e*s*A/2,0,0)]); dev=lambda k:VB.buildVarDevTable(i+k); an.append(OB.buildAnchor(500+round(d[0]),round(d[1]),deviceX=dev(0),deviceY=dev(1)))
        att[f'{n}.q{q}' if q else n]=tuple(an)
gm=f.getReverseGlyphMap(); st=OB.buildCursivePosSubtable(att,gm); lk=OB.buildLookup([st],flags=0)
gp=newTable('GPOS'); t=gp.table=ot.GPOS(); t.Version=0x10000; fr=ot.FeatureRecord(); fr.FeatureTag='curs'; fr.Feature=ot.Feature(); fr.Feature.FeatureParams=None; fr.Feature.LookupListIndex=[0]; fr.Feature.LookupCount=1
t.FeatureList=ot.FeatureList(); t.FeatureList.FeatureRecord=[fr]; t.FeatureList.FeatureCount=1; t.LookupList=ot.LookupList(); t.LookupList.Lookup=[lk]; t.LookupList.LookupCount=1; t.ScriptList=ot.ScriptList(); t.ScriptList.ScriptRecord=[]
for tag in('DFLT','hani','latn'):
    r=ot.ScriptRecord(); r.ScriptTag=tag; r.Script=ot.Script(); d=r.Script.DefaultLangSys=ot.DefaultLangSys(); d.ReqFeatureIndex=0xFFFF; d.FeatureIndex=[0]; d.FeatureCount=1; d.LookupOrder=None; r.Script.LangSysRecord=[]; r.Script.LangSysCount=0; t.ScriptList.ScriptRecord.append(r)
t.ScriptList.ScriptCount=3; f['GPOS']=gp
gd=newTable('GDEF'); gd.table=ot.GDEF(); gd.table.Version=0x10003; 
for a in('GlyphClassDef','AttachList','LigCaretList','MarkAttachClassDef','MarkGlyphSetsDef'): setattr(gd.table,a,None)
gd.table.VarStore=GV.build(); f['GDEF']=gd
E=1/16384
featureVars.addFeatureVariations(f,[([{'YAWW':(E,.5)}],{n:n+'.q1' for n in names}),([{'YAWW':(.5+E,1)}],{n:n+'.q2' for n in names}),([{'YAWW':(-1,-.5-E)}],{n:n+'.q3' for n in names})],featureTag='rclt')
f['COLR']=CB.buildCOLR(base,version=1,glyphMap=gm,varStore=V.build(),clipBoxes=clip); f['CPAL']=CB.buildCPAL([pal,night],[CB.ColorPaletteType.USABLE_WITH_LIGHT_BACKGROUND,CB.ColorPaletteType.USABLE_WITH_DARK_BACKGROUND])
fb.save('fonts/Glyphtown.ttf'); f.flavor='woff2'; f.save('fonts/Glyphtown.woff2'); import shutil; shutil.copy('fonts/Glyphtown.woff2','docs/fonts/Glyphtown.woff2')
import os; print(len(order),'glyphs',len(cmap),'chars',{k:os.path.getsize('fonts/Glyphtown.'+k) for k in('ttf','woff2')},'regions',len(V.reg),'rows',[(len(c),len(i)) for _,c,i in V.data.values()])
