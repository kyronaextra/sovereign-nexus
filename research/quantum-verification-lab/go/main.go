package main

import (
 "encoding/csv"
 "fmt"
 "math"
 "math/big"
 "math/bits"
 "math/cmplx"
 "os"
 "strconv"
 "strings"
)

func must(ok bool, msg string) { if !ok { panic(msg) } }
func number(s string) int64 { v,e:=strconv.ParseInt(s,10,64); if e!=nil {panic(e)};return v }
func real(s string) float64 { v,e:=strconv.ParseFloat(s,64);if e!=nil {panic(e)};return v }
func rows(name string) [][]string { f,e:=os.Open("../fixtures/"+name);if e!=nil {panic(e)};defer f.Close();r,e:=csv.NewReader(f).ReadAll();if e!=nil {panic(e)};return r[1:] }
func span(s string) map[uint64]bool {
 out:=map[uint64]bool{0:true}
 if s=="-" {return out}
 for _,g:=range strings.Split(s,";") {
  v:=number(g); must(v>=0,"negative generator")
  add:=make([]uint64,0,len(out));for x:=range out {add=append(add,x^uint64(v))};for _,x:=range add {out[x]=true}
 }
 return out
}
func term(p,q int64,n,w int) *big.Int {
 a:=new(big.Int).Exp(big.NewInt(p),big.NewInt(int64(n-w)),nil)
 b:=new(big.Int).Exp(big.NewInt(q),big.NewInt(int64(w)),nil)
 return a.Mul(a,b)
}
func css(r []string) {
 n:=int(number(r[1]));must(n>0&&n<=20&&n%2==1,"unsupported n")
 x,z:=span(r[2]),span(r[3]);mask:=uint64(1<<n)-1
 must(len(x)*len(z)==1<<(n-1),"rank")
 for _,c:=range []map[uint64]bool{x,z}{for a:=range c{must(a<=mask&&bits.OnesCount64(a)%2==0,"bad support")}}
 for a:=range x{for b:=range z{must(bits.OnesCount64(a&b)%2==0,"nonorthogonal")}}
 p,q:=number(r[4]),number(r[5]);must(p>=-1000&&p<=1000&&q>=-1000&&q<=1000,"input too large")
 P,Q,R:=new(big.Int),new(big.Int),new(big.Int);dx,dz:=n,n
 for a:=range x {w:=bits.OnesCount64(a);P.Add(P,term(p,q,n,w));Q.Add(Q,term(q,p,n,w));if n-w<dx{dx=n-w}}
 for a:=range z {w:=bits.OnesCount64(mask^a);R.Add(R,term(p+q,p-q,n,w));if w<dz{dz=w}}
 lhs:=new(big.Int).Sub(P,Q);lhs.Mul(lhs,big.NewInt(int64(len(z))))
 must(lhs.Cmp(R)==0,"MacWilliams")
 must(P.String()==r[6]&&Q.String()==r[7]&&dx==int(number(r[8]))&&dz==int(number(r[9])),r[0])
 fmt.Println(r[0],P,Q,dx,dz)
}
func phase(t float64)complex128{return cmplx.Exp(complex(0,t))}
func experiment(kind string,t float64)(float64,float64){
 switch kind {
 case "star_leaf":return cmplx.Abs(phase(3*t)-phase(-t)*complex(math.Cos(2*t),0))/4,.5
 case "star_center":return cmplx.Abs(1-phase(-t)*complex(math.Cos(2*t),0)),2
 case "regular_5":return cmplx.Abs(1-phase(-5*t))/5,.4
 case "product_d2":return -.5/(1+math.Sqrt((t+.5)/(t+1))),0
 default:panic("unknown experiment")
 }
}
func main(){
 for _,r:=range rows("css.csv"){css(r)}
 last:=-math.Inf(1)
 for _,r:=range rows("continuous.csv"){
  v,b:=experiment(r[0],real(r[1]))
  must(math.Abs(v-real(r[2]))<1e-9&&math.Abs(b-real(r[3]))<1e-9,r[0])
  if r[0]=="product_d2"{must(v>last,"nonmonotone");last=v}else{must(v<=b+1e-9,"bound")}
  fmt.Printf("%s %.9f\n",r[0],v)
 }
 fmt.Println("Go: all checks PASS")
}
