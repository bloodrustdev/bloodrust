add x3, x10, x25
add w3, w10, w25
sub x3, x10, x25
sub w3, w10, w25
adds x3, x10, x25
adds w3, w10, w25
subs x3, x10, x25
subs w3, w10, w25
and x3, x10, x25
and w3, w10, w25
orr x3, x10, x25
orr w3, w10, w25
eor x3, x10, x25
eor w3, w10, w25
mul x3, x10, x25
mul w3, w10, w25
sdiv x3, x10, x25
sdiv w3, w10, w25
udiv x3, x10, x25
udiv w3, w10, w25
lslv x3, x10, x25
lslv w3, w10, w25
lsrv x3, x10, x25
lsrv w3, w10, w25
asrv x3, x10, x25
asrv w3, w10, w25
add x5, x6, #4095, lsl #12
add w5, w6, #123
adds x5, x6, #4095, lsl #12
adds w5, w6, #123
sub x5, x6, #4095, lsl #12
sub w5, w6, #123
subs x5, x6, #4095, lsl #12
subs w5, w6, #123
movz x22, #43981, lsl #48
movz w0, #1234, lsl #16
movk x22, #43981, lsl #48
movk w0, #1234, lsl #16
movn x22, #43981, lsl #48
movn w0, #1234, lsl #16
sxtb x5, w19
sxth x5, w19
sxtw x5, w19
uxtb w5, w19
uxth w5, w19
ldr x20, [sp, #48]
str x20, [sp, #48]
ldr w20, [sp, #48]
str w20, [sp, #48]
ldrb w20, [sp, #48]
strb w20, [sp, #48]
ldrh w20, [sp, #48]
strh w20, [sp, #48]
ldrsw x20, [sp, #48]
stp x29, x30, [sp, #-16]!
stp x29, x30, [sp, #-512]
stp x29, x30, [sp], #16
ldp x29, x30, [sp, #-16]!
ldp x29, x30, [sp, #-512]
ldp x29, x30, [sp], #16
b.eq #-20
b.ne #-20
b.hs #-20
b.lo #-20
b.mi #-20
b.pl #-20
b.vs #-20
b.vc #-20
b.hi #-20
b.ls #-20
b.ge #-20
b.lt #-20
b.gt #-20
b.le #-20
cmp x4, x6
cmp w8, #321
mov x12, x8
msub x4, x6, x8, x10
cset w2, le
csel x2, x9, x21, gt
blr x16
ret
adrp x14, #-20480
add x14, x14, #2748
stp x29, x30, [sp, #-16]!
mov x29, sp
adrp x0, #0
add x0, x0, #0
bl #0
ldp x29, x30, [sp], #16
ret
b #20
bl #16
b.ne #12
cbz x7, #8
cbnz w10, #4
ret
