// Dependency-free fixture runner. Integer bounds below keep i128 arithmetic exact.
use std::collections::BTreeSet;

fn span(s: &str) -> BTreeSet<u64> {
    let mut out = BTreeSet::from([0]);
    if s != "-" {
        for g in s.split(';') {
            let v: u64 = g.parse().unwrap();
            let more: Vec<_> = out.iter().map(|x| *x ^ v).collect();
            out.extend(more);
        }
    }
    out
}
fn term(p: i128, q: i128, n: u32, w: u32) -> i128 {
    p.pow(n - w) * q.pow(w)
}
fn css(r: &[&str]) {
    let n: u32 = r[1].parse().unwrap();
    assert!(n > 0 && n <= 12 && n % 2 == 1);
    let x = span(r[2]); let z = span(r[3]);
    let mask = (1u64 << n) - 1;
    assert_eq!(x.len() * z.len(), 1usize << (n - 1));
    for a in x.iter().chain(z.iter()) {
        assert!(*a <= mask && a.count_ones() % 2 == 0);
    }
    for a in &x { for b in &z { assert_eq!((*a & *b).count_ones() % 2, 0); } }
    let p: i128 = r[4].parse().unwrap();
    let q: i128 = r[5].parse().unwrap();
    assert!((-10..=10).contains(&p) && (-10..=10).contains(&q));
    let pn: i128 = x.iter().map(|a| term(p,q,n,a.count_ones())).sum();
    let qn: i128 = x.iter().map(|a| term(q,p,n,a.count_ones())).sum();
    let rhs: i128 = z.iter().map(|a| term(p+q,p-q,n,(*a^mask).count_ones())).sum();
    let dx = x.iter().map(|a| (*a^mask).count_ones()).min().unwrap();
    let dz = z.iter().map(|a| (*a^mask).count_ones()).min().unwrap();
    assert_eq!((z.len() as i128)*(pn-qn),rhs);
    assert_eq!(pn,r[6].parse::<i128>().unwrap());
    assert_eq!(qn,r[7].parse::<i128>().unwrap());
    assert_eq!(dx,r[8].parse::<u32>().unwrap());
    assert_eq!(dz,r[9].parse::<u32>().unwrap());
    println!("{} {} {} {} {}", r[0],pn,qn,dx,dz);
}
// |e^(ia) - c e^(ib)|, for real c.
fn phase_diff(a: f64, b: f64, c: f64) -> f64 {
    (a.cos()-c*b.cos()).hypot(a.sin()-c*b.sin())
}
fn experiment(kind: &str,t: f64) -> (f64,f64) {
    match kind {
        "star_leaf" => (phase_diff(3.*t,-t,(2.*t).cos())/4.,0.5),
        "star_center" => (phase_diff(0.,-t,(2.*t).cos()),2.),
        "regular_5" => (phase_diff(0.,-5.*t,1.)/5.,0.4),
        "product_d2" => (-0.5/(1.+((t+0.5)/(t+1.)).sqrt()),0.),
        _ => panic!("unknown experiment")
    }
}
fn main(){
    for line in include_str!("../../fixtures/css.csv").lines().skip(1) {
        let r: Vec<_> = line.split(',').collect(); css(&r);
    }
    let mut last = f64::NEG_INFINITY;
    for line in include_str!("../../fixtures/continuous.csv").lines().skip(1) {
        let r: Vec<_> = line.split(',').collect();
        let (v,b) = experiment(r[0],r[1].parse().unwrap());
        assert!((v-r[2].parse::<f64>().unwrap()).abs()<1e-9);
        assert!((b-r[3].parse::<f64>().unwrap()).abs()<1e-9);
        if r[0]=="product_d2" { assert!(v>last);last=v; } else { assert!(v<=b+1e-9); }
        println!("{} {:.9}",r[0],v);
    }
    println!("Rust: all checks PASS");
}
