#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p .blood
work=$(mktemp -d "$PWD/.blood/m2.XXXXXX")
trap 'rm -rf "$work"' EXIT
blood build -o "$work/blood-llvm"
cd "$work"
cat > factorial.c <<'C'
long kernel(long n) { return n<2 ? 1 : n*kernel(n-1); }
C
cat > array.c <<'C'
long kernel(long n) {
    int a[16], sum=0;
    for(int i=0;i<16;i++) a[i]=i*n-7;
    for(int i=15;i>=0;i--) sum+=a[i];
    return sum;
}
C
cat > hash.c <<'C'
const unsigned char bytes[]="Blood IR!";
long kernel(long n) {
    unsigned h=2166136261u;
    for(int i=0;i<n;i++) h=(h^bytes[i])*16777619u;
    return h^(h>>13);
}
C
cat > dispatch.c <<'C'
long kernel(long n) {
    switch((int)n) {
    case 0: return 80;
    case 2: return -5;
    case 4: return n*3;
    case 8: return 11;
    default: return n-71;
    }
}
C
cat > fields.c <<'C'
struct Pair { signed char tag; long value; short count; };
long kernel(long n) {
    struct Pair p;
    p.tag=n-6; p.value=n<<10; p.count=n-100;
    p.value+=p.tag*p.count;
    return p.value;
}
C
cat > chain.c <<'C'
extern long combine(long,long,long,long,long,long);
long counter=12;
long next(long n) { counter+=n; return combine(n,2,3,4,counter,-7); }
long kernel(long n) { long v=next(n); return v+counter; }
C
cat > widths.c <<'C'
long kernel(long n) {
    int a=(int)n-6;
    unsigned b=4000000000u+n;
    return (a/3+a%3+(a>>1))+(long)(b/7|b%7);
}
C
cat > main.c <<'C'
#include <stdio.h>
extern long kernel(long);
long combine(long a,long b,long c,long d,long e,long f) {
    return a+2*b+3*c+4*d+5*e+6*f;
}
int main(void) {
    for(long i=0;i<=10;i++) printf("%ld\n",kernel(i));
}
C
for name in factorial array hash dispatch fields chain widths; do
    clang-18 -O0 -Xclang -disable-O0-optnone -S -emit-llvm "$name.c" -o "$name.ll"
    ./blood-llvm "$name.ll" -o blood.o
    llc-18 -O0 -filetype=obj "$name.ll" -o ref.o
    for target in ref blood; do
        clang-18 -no-pie main.c "$target.o" -o "$target"
        status=0
        "./$target" > "$target.out" || status=$?
        echo "$status" > "$target.status"
    done
    diff -u ref.status blood.status
    test "$(cat ref.status)" = 0
    diff -u ref.out blood.out
    echo "$name: stdout and exit match"
done
echo "7/7 kernels (100% parity)"
python3 - <<'PY'
from statistics import median
from subprocess import run
from time import perf_counter_ns

with open('bench.ll','w') as out:
    for i in range(500):
        print(f'define i64 @bench{i}(i64 %x0) {{',file=out)
        for j in range(20):
            op = ('add','xor','mul','sub')[j%4]
            print(f'  %x{j+1} = {op} i64 %x{j}, {i+j+1}',file=out)
        print('  ret i64 %x20\n}',file=out)

commands = [['./blood-llvm'], ['llc-18','-O0','-filetype=obj']]
samples = [[],[]]
for trial in range(5):
    for k in (0,1) if trial%2 == 0 else (1,0):
        start = perf_counter_ns()
        run(commands[k]+['bench.ll','-o',f'bench{k}.o'],check=True)
        samples[k].append((perf_counter_ns()-start)/1e6)
blood, llc = map(median,samples)
print(f'500 functions, 10500 instructions, median of 5: blood {blood:.3f} ms, llc {llc:.3f} ms, {llc/blood:.2f}x')
PY
