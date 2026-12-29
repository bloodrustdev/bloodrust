struct Pair { signed char tag; long value; short count; };
const unsigned char g_bytes[] = "Blood IR!";
long fn_0(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 1;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_1(long n) {
    unsigned h = 2166136262u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_2(long n) {
    switch ((int)n) {
    case 0: return 82;
    case 2: return -7;
    case 4: return n * 3 + 2;
    case 8: return 13;
    default: return n - 73;
    }
}
long fn_3(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 103;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_4(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000004u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_5(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 6;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_6(long n) {
    unsigned h = 2166136267u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_7(long n) {
    switch ((int)n) {
    case 0: return 87;
    case 2: return -12;
    case 4: return n * 3 + 7;
    case 8: return 18;
    default: return n - 78;
    }
}
long fn_8(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 108;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_9(long n) {
    int a = (int)n - 6;
    unsigned b = 4000000009u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_10(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 11;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_11(long n) {
    unsigned h = 2166136272u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_12(long n) {
    switch ((int)n) {
    case 0: return 92;
    case 2: return -17;
    case 4: return n * 3 + 12;
    case 8: return 23;
    default: return n - 83;
    }
}
long fn_13(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 113;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_14(long n) {
    int a = (int)n - 11;
    unsigned b = 4000000014u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_15(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 3;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_16(long n) {
    unsigned h = 2166136277u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_17(long n) {
    switch ((int)n) {
    case 0: return 97;
    case 2: return -22;
    case 4: return n * 3 + 17;
    case 8: return 28;
    default: return n - 88;
    }
}
long fn_18(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 101;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_19(long n) {
    int a = (int)n - 7;
    unsigned b = 4000000019u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_20(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 8;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_21(long n) {
    unsigned h = 2166136282u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_22(long n) {
    switch ((int)n) {
    case 0: return 102;
    case 2: return -27;
    case 4: return n * 3 + 22;
    case 8: return 33;
    default: return n - 93;
    }
}
long fn_23(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 106;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_24(long n) {
    int a = (int)n - 12;
    unsigned b = 4000000024u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_25(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 13;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_26(long n) {
    unsigned h = 2166136287u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_27(long n) {
    switch ((int)n) {
    case 0: return 107;
    case 2: return -32;
    case 4: return n * 3 + 27;
    case 8: return 38;
    default: return n - 98;
    }
}
long fn_28(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 111;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_29(long n) {
    int a = (int)n - 8;
    unsigned b = 4000000029u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_30(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 5;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_31(long n) {
    unsigned h = 2166136292u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_32(long n) {
    switch ((int)n) {
    case 0: return 112;
    case 2: return -37;
    case 4: return n * 3 + 32;
    case 8: return 43;
    default: return n - 103;
    }
}
long fn_33(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 116;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_34(long n) {
    int a = (int)n - 13;
    unsigned b = 4000000034u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_35(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 10;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_36(long n) {
    unsigned h = 2166136297u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_37(long n) {
    switch ((int)n) {
    case 0: return 117;
    case 2: return -42;
    case 4: return n * 3 + 37;
    case 8: return 48;
    default: return n - 108;
    }
}
long fn_38(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 104;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_39(long n) {
    int a = (int)n - 9;
    unsigned b = 4000000039u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_40(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 2;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_41(long n) {
    unsigned h = 2166136302u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_42(long n) {
    switch ((int)n) {
    case 0: return 122;
    case 2: return -47;
    case 4: return n * 3 + 42;
    case 8: return 53;
    default: return n - 113;
    }
}
long fn_43(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 109;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_44(long n) {
    int a = (int)n - 14;
    unsigned b = 4000000044u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_45(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 7;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_46(long n) {
    unsigned h = 2166136307u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_47(long n) {
    switch ((int)n) {
    case 0: return 127;
    case 2: return -52;
    case 4: return n * 3 + 47;
    case 8: return 58;
    default: return n - 118;
    }
}
long fn_48(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 114;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_49(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000049u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_50(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 12;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_51(long n) {
    unsigned h = 2166136312u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_52(long n) {
    switch ((int)n) {
    case 0: return 132;
    case 2: return -57;
    case 4: return n * 3 + 52;
    case 8: return 63;
    default: return n - 123;
    }
}
long fn_53(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 102;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_54(long n) {
    int a = (int)n - 6;
    unsigned b = 4000000054u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_55(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 4;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_56(long n) {
    unsigned h = 2166136317u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_57(long n) {
    switch ((int)n) {
    case 0: return 137;
    case 2: return -62;
    case 4: return n * 3 + 57;
    case 8: return 68;
    default: return n - 128;
    }
}
long fn_58(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 107;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_59(long n) {
    int a = (int)n - 11;
    unsigned b = 4000000059u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_60(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 9;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_61(long n) {
    unsigned h = 2166136322u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_62(long n) {
    switch ((int)n) {
    case 0: return 142;
    case 2: return -67;
    case 4: return n * 3 + 62;
    case 8: return 73;
    default: return n - 133;
    }
}
long fn_63(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 112;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_64(long n) {
    int a = (int)n - 7;
    unsigned b = 4000000064u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_65(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 1;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_66(long n) {
    unsigned h = 2166136327u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_67(long n) {
    switch ((int)n) {
    case 0: return 147;
    case 2: return -72;
    case 4: return n * 3 + 67;
    case 8: return 78;
    default: return n - 138;
    }
}
long fn_68(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 100;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_69(long n) {
    int a = (int)n - 12;
    unsigned b = 4000000069u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_70(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 6;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_71(long n) {
    unsigned h = 2166136332u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_72(long n) {
    switch ((int)n) {
    case 0: return 152;
    case 2: return -77;
    case 4: return n * 3 + 72;
    case 8: return 83;
    default: return n - 143;
    }
}
long fn_73(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 105;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_74(long n) {
    int a = (int)n - 8;
    unsigned b = 4000000074u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_75(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 11;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_76(long n) {
    unsigned h = 2166136337u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_77(long n) {
    switch ((int)n) {
    case 0: return 157;
    case 2: return -82;
    case 4: return n * 3 + 77;
    case 8: return 88;
    default: return n - 148;
    }
}
long fn_78(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 110;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_79(long n) {
    int a = (int)n - 13;
    unsigned b = 4000000079u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_80(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 3;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_81(long n) {
    unsigned h = 2166136342u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_82(long n) {
    switch ((int)n) {
    case 0: return 162;
    case 2: return -87;
    case 4: return n * 3 + 82;
    case 8: return 93;
    default: return n - 153;
    }
}
long fn_83(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 115;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_84(long n) {
    int a = (int)n - 9;
    unsigned b = 4000000084u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_85(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 8;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_86(long n) {
    unsigned h = 2166136347u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_87(long n) {
    switch ((int)n) {
    case 0: return 167;
    case 2: return -92;
    case 4: return n * 3 + 87;
    case 8: return 98;
    default: return n - 158;
    }
}
long fn_88(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 103;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_89(long n) {
    int a = (int)n - 14;
    unsigned b = 4000000089u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_90(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 13;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_91(long n) {
    unsigned h = 2166136352u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_92(long n) {
    switch ((int)n) {
    case 0: return 172;
    case 2: return -97;
    case 4: return n * 3 + 92;
    case 8: return 103;
    default: return n - 163;
    }
}
long fn_93(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 108;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_94(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000094u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_95(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 5;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_96(long n) {
    unsigned h = 2166136357u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_97(long n) {
    switch ((int)n) {
    case 0: return 177;
    case 2: return -102;
    case 4: return n * 3 + 97;
    case 8: return 108;
    default: return n - 168;
    }
}
long fn_98(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 113;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_99(long n) {
    int a = (int)n - 6;
    unsigned b = 4000000099u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_100(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 10;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_101(long n) {
    unsigned h = 2166136362u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_102(long n) {
    switch ((int)n) {
    case 0: return 182;
    case 2: return -107;
    case 4: return n * 3 + 102;
    case 8: return 113;
    default: return n - 173;
    }
}
long fn_103(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 101;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_104(long n) {
    int a = (int)n - 11;
    unsigned b = 4000000104u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_105(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 2;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_106(long n) {
    unsigned h = 2166136367u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_107(long n) {
    switch ((int)n) {
    case 0: return 187;
    case 2: return -112;
    case 4: return n * 3 + 107;
    case 8: return 118;
    default: return n - 178;
    }
}
long fn_108(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 106;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_109(long n) {
    int a = (int)n - 7;
    unsigned b = 4000000109u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_110(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 7;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_111(long n) {
    unsigned h = 2166136372u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_112(long n) {
    switch ((int)n) {
    case 0: return 192;
    case 2: return -117;
    case 4: return n * 3 + 112;
    case 8: return 123;
    default: return n - 183;
    }
}
long fn_113(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 111;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_114(long n) {
    int a = (int)n - 12;
    unsigned b = 4000000114u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_115(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 12;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_116(long n) {
    unsigned h = 2166136377u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_117(long n) {
    switch ((int)n) {
    case 0: return 197;
    case 2: return -122;
    case 4: return n * 3 + 117;
    case 8: return 128;
    default: return n - 188;
    }
}
long fn_118(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 116;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_119(long n) {
    int a = (int)n - 8;
    unsigned b = 4000000119u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_120(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 4;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_121(long n) {
    unsigned h = 2166136382u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_122(long n) {
    switch ((int)n) {
    case 0: return 202;
    case 2: return -127;
    case 4: return n * 3 + 122;
    case 8: return 133;
    default: return n - 193;
    }
}
long fn_123(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 104;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_124(long n) {
    int a = (int)n - 13;
    unsigned b = 4000000124u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_125(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 9;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_126(long n) {
    unsigned h = 2166136387u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_127(long n) {
    switch ((int)n) {
    case 0: return 207;
    case 2: return -132;
    case 4: return n * 3 + 127;
    case 8: return 138;
    default: return n - 198;
    }
}
long fn_128(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 109;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_129(long n) {
    int a = (int)n - 9;
    unsigned b = 4000000129u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_130(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 1;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_131(long n) {
    unsigned h = 2166136392u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_132(long n) {
    switch ((int)n) {
    case 0: return 212;
    case 2: return -137;
    case 4: return n * 3 + 132;
    case 8: return 143;
    default: return n - 203;
    }
}
long fn_133(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 114;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_134(long n) {
    int a = (int)n - 14;
    unsigned b = 4000000134u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_135(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 6;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_136(long n) {
    unsigned h = 2166136397u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_137(long n) {
    switch ((int)n) {
    case 0: return 217;
    case 2: return -142;
    case 4: return n * 3 + 137;
    case 8: return 148;
    default: return n - 208;
    }
}
long fn_138(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 102;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_139(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000139u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_140(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 11;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_141(long n) {
    unsigned h = 2166136402u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_142(long n) {
    switch ((int)n) {
    case 0: return 222;
    case 2: return -147;
    case 4: return n * 3 + 142;
    case 8: return 153;
    default: return n - 213;
    }
}
long fn_143(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 107;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_144(long n) {
    int a = (int)n - 6;
    unsigned b = 4000000144u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_145(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 3;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_146(long n) {
    unsigned h = 2166136407u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_147(long n) {
    switch ((int)n) {
    case 0: return 227;
    case 2: return -152;
    case 4: return n * 3 + 147;
    case 8: return 158;
    default: return n - 218;
    }
}
long fn_148(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 112;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_149(long n) {
    int a = (int)n - 11;
    unsigned b = 4000000149u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_150(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 8;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_151(long n) {
    unsigned h = 2166136412u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_152(long n) {
    switch ((int)n) {
    case 0: return 232;
    case 2: return -157;
    case 4: return n * 3 + 152;
    case 8: return 163;
    default: return n - 223;
    }
}
long fn_153(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 100;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_154(long n) {
    int a = (int)n - 7;
    unsigned b = 4000000154u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_155(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 13;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_156(long n) {
    unsigned h = 2166136417u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_157(long n) {
    switch ((int)n) {
    case 0: return 237;
    case 2: return -162;
    case 4: return n * 3 + 157;
    case 8: return 168;
    default: return n - 228;
    }
}
long fn_158(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 105;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_159(long n) {
    int a = (int)n - 12;
    unsigned b = 4000000159u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_160(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 5;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_161(long n) {
    unsigned h = 2166136422u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_162(long n) {
    switch ((int)n) {
    case 0: return 242;
    case 2: return -167;
    case 4: return n * 3 + 162;
    case 8: return 173;
    default: return n - 233;
    }
}
long fn_163(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 110;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_164(long n) {
    int a = (int)n - 8;
    unsigned b = 4000000164u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_165(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 10;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_166(long n) {
    unsigned h = 2166136427u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_167(long n) {
    switch ((int)n) {
    case 0: return 247;
    case 2: return -172;
    case 4: return n * 3 + 167;
    case 8: return 178;
    default: return n - 238;
    }
}
long fn_168(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 115;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_169(long n) {
    int a = (int)n - 13;
    unsigned b = 4000000169u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_170(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 2;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_171(long n) {
    unsigned h = 2166136432u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_172(long n) {
    switch ((int)n) {
    case 0: return 252;
    case 2: return -177;
    case 4: return n * 3 + 172;
    case 8: return 183;
    default: return n - 243;
    }
}
long fn_173(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 103;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_174(long n) {
    int a = (int)n - 9;
    unsigned b = 4000000174u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_175(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 7;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_176(long n) {
    unsigned h = 2166136437u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_177(long n) {
    switch ((int)n) {
    case 0: return 257;
    case 2: return -182;
    case 4: return n * 3 + 177;
    case 8: return 188;
    default: return n - 248;
    }
}
long fn_178(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 108;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_179(long n) {
    int a = (int)n - 14;
    unsigned b = 4000000179u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_180(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 12;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_181(long n) {
    unsigned h = 2166136442u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_182(long n) {
    switch ((int)n) {
    case 0: return 262;
    case 2: return -187;
    case 4: return n * 3 + 182;
    case 8: return 193;
    default: return n - 253;
    }
}
long fn_183(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 113;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_184(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000184u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_185(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 4;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_186(long n) {
    unsigned h = 2166136447u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_187(long n) {
    switch ((int)n) {
    case 0: return 267;
    case 2: return -192;
    case 4: return n * 3 + 187;
    case 8: return 198;
    default: return n - 258;
    }
}
long fn_188(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 101;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_189(long n) {
    int a = (int)n - 6;
    unsigned b = 4000000189u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_190(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 9;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_191(long n) {
    unsigned h = 2166136452u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_192(long n) {
    switch ((int)n) {
    case 0: return 272;
    case 2: return -197;
    case 4: return n * 3 + 192;
    case 8: return 203;
    default: return n - 263;
    }
}
long fn_193(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 106;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_194(long n) {
    int a = (int)n - 11;
    unsigned b = 4000000194u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_195(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 1;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_196(long n) {
    unsigned h = 2166136457u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_197(long n) {
    switch ((int)n) {
    case 0: return 277;
    case 2: return -202;
    case 4: return n * 3 + 197;
    case 8: return 208;
    default: return n - 268;
    }
}
long fn_198(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 111;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_199(long n) {
    int a = (int)n - 7;
    unsigned b = 4000000199u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_200(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 6;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_201(long n) {
    unsigned h = 2166136462u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_202(long n) {
    switch ((int)n) {
    case 0: return 282;
    case 2: return -207;
    case 4: return n * 3 + 202;
    case 8: return 213;
    default: return n - 273;
    }
}
long fn_203(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 116;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_204(long n) {
    int a = (int)n - 12;
    unsigned b = 4000000204u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_205(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 11;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_206(long n) {
    unsigned h = 2166136467u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_207(long n) {
    switch ((int)n) {
    case 0: return 287;
    case 2: return -212;
    case 4: return n * 3 + 207;
    case 8: return 218;
    default: return n - 278;
    }
}
long fn_208(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 104;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_209(long n) {
    int a = (int)n - 8;
    unsigned b = 4000000209u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_210(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 3;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_211(long n) {
    unsigned h = 2166136472u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_212(long n) {
    switch ((int)n) {
    case 0: return 292;
    case 2: return -217;
    case 4: return n * 3 + 212;
    case 8: return 223;
    default: return n - 283;
    }
}
long fn_213(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 109;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_214(long n) {
    int a = (int)n - 13;
    unsigned b = 4000000214u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_215(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 8;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_216(long n) {
    unsigned h = 2166136477u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_217(long n) {
    switch ((int)n) {
    case 0: return 297;
    case 2: return -222;
    case 4: return n * 3 + 217;
    case 8: return 228;
    default: return n - 288;
    }
}
long fn_218(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 114;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_219(long n) {
    int a = (int)n - 9;
    unsigned b = 4000000219u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_220(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 13;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_221(long n) {
    unsigned h = 2166136482u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_222(long n) {
    switch ((int)n) {
    case 0: return 302;
    case 2: return -227;
    case 4: return n * 3 + 222;
    case 8: return 233;
    default: return n - 293;
    }
}
long fn_223(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 102;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_224(long n) {
    int a = (int)n - 14;
    unsigned b = 4000000224u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_225(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 5;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_226(long n) {
    unsigned h = 2166136487u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_227(long n) {
    switch ((int)n) {
    case 0: return 307;
    case 2: return -232;
    case 4: return n * 3 + 227;
    case 8: return 238;
    default: return n - 298;
    }
}
long fn_228(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 107;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_229(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000229u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_230(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 10;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_231(long n) {
    unsigned h = 2166136492u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_232(long n) {
    switch ((int)n) {
    case 0: return 312;
    case 2: return -237;
    case 4: return n * 3 + 232;
    case 8: return 243;
    default: return n - 303;
    }
}
long fn_233(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 112;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_234(long n) {
    int a = (int)n - 6;
    unsigned b = 4000000234u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_235(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 2;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_236(long n) {
    unsigned h = 2166136497u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_237(long n) {
    switch ((int)n) {
    case 0: return 317;
    case 2: return -242;
    case 4: return n * 3 + 237;
    case 8: return 248;
    default: return n - 308;
    }
}
long fn_238(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 100;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_239(long n) {
    int a = (int)n - 11;
    unsigned b = 4000000239u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_240(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 7;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_241(long n) {
    unsigned h = 2166136502u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_242(long n) {
    switch ((int)n) {
    case 0: return 322;
    case 2: return -247;
    case 4: return n * 3 + 242;
    case 8: return 253;
    default: return n - 313;
    }
}
long fn_243(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 105;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_244(long n) {
    int a = (int)n - 7;
    unsigned b = 4000000244u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_245(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 12;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_246(long n) {
    unsigned h = 2166136507u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_247(long n) {
    switch ((int)n) {
    case 0: return 327;
    case 2: return -252;
    case 4: return n * 3 + 247;
    case 8: return 258;
    default: return n - 318;
    }
}
long fn_248(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 110;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_249(long n) {
    int a = (int)n - 12;
    unsigned b = 4000000249u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_250(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 4;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_251(long n) {
    unsigned h = 2166136512u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_252(long n) {
    switch ((int)n) {
    case 0: return 332;
    case 2: return -257;
    case 4: return n * 3 + 252;
    case 8: return 263;
    default: return n - 323;
    }
}
long fn_253(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 115;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_254(long n) {
    int a = (int)n - 8;
    unsigned b = 4000000254u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_255(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 9;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_256(long n) {
    unsigned h = 2166136517u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_257(long n) {
    switch ((int)n) {
    case 0: return 337;
    case 2: return -262;
    case 4: return n * 3 + 257;
    case 8: return 268;
    default: return n - 328;
    }
}
long fn_258(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 103;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_259(long n) {
    int a = (int)n - 13;
    unsigned b = 4000000259u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_260(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 1;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_261(long n) {
    unsigned h = 2166136522u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_262(long n) {
    switch ((int)n) {
    case 0: return 342;
    case 2: return -267;
    case 4: return n * 3 + 262;
    case 8: return 273;
    default: return n - 333;
    }
}
long fn_263(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 108;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_264(long n) {
    int a = (int)n - 9;
    unsigned b = 4000000264u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_265(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 6;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_266(long n) {
    unsigned h = 2166136527u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_267(long n) {
    switch ((int)n) {
    case 0: return 347;
    case 2: return -272;
    case 4: return n * 3 + 267;
    case 8: return 278;
    default: return n - 338;
    }
}
long fn_268(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 113;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_269(long n) {
    int a = (int)n - 14;
    unsigned b = 4000000269u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_270(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 11;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_271(long n) {
    unsigned h = 2166136532u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_272(long n) {
    switch ((int)n) {
    case 0: return 352;
    case 2: return -277;
    case 4: return n * 3 + 272;
    case 8: return 283;
    default: return n - 343;
    }
}
long fn_273(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 101;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_274(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000274u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_275(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 3;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_276(long n) {
    unsigned h = 2166136537u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_277(long n) {
    switch ((int)n) {
    case 0: return 357;
    case 2: return -282;
    case 4: return n * 3 + 277;
    case 8: return 288;
    default: return n - 348;
    }
}
long fn_278(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 106;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_279(long n) {
    int a = (int)n - 6;
    unsigned b = 4000000279u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_280(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 8;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_281(long n) {
    unsigned h = 2166136542u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_282(long n) {
    switch ((int)n) {
    case 0: return 362;
    case 2: return -287;
    case 4: return n * 3 + 282;
    case 8: return 293;
    default: return n - 353;
    }
}
long fn_283(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 111;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_284(long n) {
    int a = (int)n - 11;
    unsigned b = 4000000284u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_285(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 13;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_286(long n) {
    unsigned h = 2166136547u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_287(long n) {
    switch ((int)n) {
    case 0: return 367;
    case 2: return -292;
    case 4: return n * 3 + 287;
    case 8: return 298;
    default: return n - 358;
    }
}
long fn_288(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 116;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_289(long n) {
    int a = (int)n - 7;
    unsigned b = 4000000289u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_290(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 5;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_291(long n) {
    unsigned h = 2166136552u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_292(long n) {
    switch ((int)n) {
    case 0: return 372;
    case 2: return -297;
    case 4: return n * 3 + 292;
    case 8: return 303;
    default: return n - 363;
    }
}
long fn_293(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 104;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_294(long n) {
    int a = (int)n - 12;
    unsigned b = 4000000294u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_295(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 10;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_296(long n) {
    unsigned h = 2166136557u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_297(long n) {
    switch ((int)n) {
    case 0: return 377;
    case 2: return -302;
    case 4: return n * 3 + 297;
    case 8: return 308;
    default: return n - 368;
    }
}
long fn_298(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 109;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_299(long n) {
    int a = (int)n - 8;
    unsigned b = 4000000299u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_300(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 2;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_301(long n) {
    unsigned h = 2166136562u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_302(long n) {
    switch ((int)n) {
    case 0: return 382;
    case 2: return -307;
    case 4: return n * 3 + 302;
    case 8: return 313;
    default: return n - 373;
    }
}
long fn_303(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 114;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_304(long n) {
    int a = (int)n - 13;
    unsigned b = 4000000304u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_305(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 7;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_306(long n) {
    unsigned h = 2166136567u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_307(long n) {
    switch ((int)n) {
    case 0: return 387;
    case 2: return -312;
    case 4: return n * 3 + 307;
    case 8: return 318;
    default: return n - 378;
    }
}
long fn_308(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 102;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_309(long n) {
    int a = (int)n - 9;
    unsigned b = 4000000309u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_310(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 12;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_311(long n) {
    unsigned h = 2166136572u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_312(long n) {
    switch ((int)n) {
    case 0: return 392;
    case 2: return -317;
    case 4: return n * 3 + 312;
    case 8: return 323;
    default: return n - 383;
    }
}
long fn_313(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 107;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_314(long n) {
    int a = (int)n - 14;
    unsigned b = 4000000314u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_315(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 4;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_316(long n) {
    unsigned h = 2166136577u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_317(long n) {
    switch ((int)n) {
    case 0: return 397;
    case 2: return -322;
    case 4: return n * 3 + 317;
    case 8: return 328;
    default: return n - 388;
    }
}
long fn_318(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 112;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_319(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000319u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_320(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 9;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_321(long n) {
    unsigned h = 2166136582u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_322(long n) {
    switch ((int)n) {
    case 0: return 402;
    case 2: return -327;
    case 4: return n * 3 + 322;
    case 8: return 333;
    default: return n - 393;
    }
}
long fn_323(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 100;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_324(long n) {
    int a = (int)n - 6;
    unsigned b = 4000000324u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_325(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 1;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_326(long n) {
    unsigned h = 2166136587u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_327(long n) {
    switch ((int)n) {
    case 0: return 407;
    case 2: return -332;
    case 4: return n * 3 + 327;
    case 8: return 338;
    default: return n - 398;
    }
}
long fn_328(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 105;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_329(long n) {
    int a = (int)n - 11;
    unsigned b = 4000000329u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_330(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 6;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_331(long n) {
    unsigned h = 2166136592u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_332(long n) {
    switch ((int)n) {
    case 0: return 412;
    case 2: return -337;
    case 4: return n * 3 + 332;
    case 8: return 343;
    default: return n - 403;
    }
}
long fn_333(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 110;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_334(long n) {
    int a = (int)n - 7;
    unsigned b = 4000000334u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_335(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 11;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_336(long n) {
    unsigned h = 2166136597u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_337(long n) {
    switch ((int)n) {
    case 0: return 417;
    case 2: return -342;
    case 4: return n * 3 + 337;
    case 8: return 348;
    default: return n - 408;
    }
}
long fn_338(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 115;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_339(long n) {
    int a = (int)n - 12;
    unsigned b = 4000000339u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_340(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 3;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_341(long n) {
    unsigned h = 2166136602u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_342(long n) {
    switch ((int)n) {
    case 0: return 422;
    case 2: return -347;
    case 4: return n * 3 + 342;
    case 8: return 353;
    default: return n - 413;
    }
}
long fn_343(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 103;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_344(long n) {
    int a = (int)n - 8;
    unsigned b = 4000000344u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_345(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 8;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_346(long n) {
    unsigned h = 2166136607u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_347(long n) {
    switch ((int)n) {
    case 0: return 427;
    case 2: return -352;
    case 4: return n * 3 + 347;
    case 8: return 358;
    default: return n - 418;
    }
}
long fn_348(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 108;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_349(long n) {
    int a = (int)n - 13;
    unsigned b = 4000000349u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_350(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 13;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_351(long n) {
    unsigned h = 2166136612u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_352(long n) {
    switch ((int)n) {
    case 0: return 432;
    case 2: return -357;
    case 4: return n * 3 + 352;
    case 8: return 363;
    default: return n - 423;
    }
}
long fn_353(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 113;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_354(long n) {
    int a = (int)n - 9;
    unsigned b = 4000000354u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_355(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 5;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_356(long n) {
    unsigned h = 2166136617u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_357(long n) {
    switch ((int)n) {
    case 0: return 437;
    case 2: return -362;
    case 4: return n * 3 + 357;
    case 8: return 368;
    default: return n - 428;
    }
}
long fn_358(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 101;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_359(long n) {
    int a = (int)n - 14;
    unsigned b = 4000000359u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_360(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 10;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_361(long n) {
    unsigned h = 2166136622u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_362(long n) {
    switch ((int)n) {
    case 0: return 442;
    case 2: return -367;
    case 4: return n * 3 + 362;
    case 8: return 373;
    default: return n - 433;
    }
}
long fn_363(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 106;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_364(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000364u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_365(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 2;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_366(long n) {
    unsigned h = 2166136627u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_367(long n) {
    switch ((int)n) {
    case 0: return 447;
    case 2: return -372;
    case 4: return n * 3 + 367;
    case 8: return 378;
    default: return n - 438;
    }
}
long fn_368(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 111;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_369(long n) {
    int a = (int)n - 6;
    unsigned b = 4000000369u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_370(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 7;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_371(long n) {
    unsigned h = 2166136632u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_372(long n) {
    switch ((int)n) {
    case 0: return 452;
    case 2: return -377;
    case 4: return n * 3 + 372;
    case 8: return 383;
    default: return n - 443;
    }
}
long fn_373(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 116;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_374(long n) {
    int a = (int)n - 11;
    unsigned b = 4000000374u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_375(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 12;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_376(long n) {
    unsigned h = 2166136637u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_377(long n) {
    switch ((int)n) {
    case 0: return 457;
    case 2: return -382;
    case 4: return n * 3 + 377;
    case 8: return 388;
    default: return n - 448;
    }
}
long fn_378(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 104;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_379(long n) {
    int a = (int)n - 7;
    unsigned b = 4000000379u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_380(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 4;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_381(long n) {
    unsigned h = 2166136642u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_382(long n) {
    switch ((int)n) {
    case 0: return 462;
    case 2: return -387;
    case 4: return n * 3 + 382;
    case 8: return 393;
    default: return n - 453;
    }
}
long fn_383(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 109;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_384(long n) {
    int a = (int)n - 12;
    unsigned b = 4000000384u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_385(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 9;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_386(long n) {
    unsigned h = 2166136647u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_387(long n) {
    switch ((int)n) {
    case 0: return 467;
    case 2: return -392;
    case 4: return n * 3 + 387;
    case 8: return 398;
    default: return n - 458;
    }
}
long fn_388(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 114;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_389(long n) {
    int a = (int)n - 8;
    unsigned b = 4000000389u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_390(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 1;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_391(long n) {
    unsigned h = 2166136652u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_392(long n) {
    switch ((int)n) {
    case 0: return 472;
    case 2: return -397;
    case 4: return n * 3 + 392;
    case 8: return 403;
    default: return n - 463;
    }
}
long fn_393(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 102;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_394(long n) {
    int a = (int)n - 13;
    unsigned b = 4000000394u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_395(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 6;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_396(long n) {
    unsigned h = 2166136657u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_397(long n) {
    switch ((int)n) {
    case 0: return 477;
    case 2: return -402;
    case 4: return n * 3 + 397;
    case 8: return 408;
    default: return n - 468;
    }
}
long fn_398(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 107;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_399(long n) {
    int a = (int)n - 9;
    unsigned b = 4000000399u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_400(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 11;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_401(long n) {
    unsigned h = 2166136662u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_402(long n) {
    switch ((int)n) {
    case 0: return 482;
    case 2: return -407;
    case 4: return n * 3 + 402;
    case 8: return 413;
    default: return n - 473;
    }
}
long fn_403(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 112;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_404(long n) {
    int a = (int)n - 14;
    unsigned b = 4000000404u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_405(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 3;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_406(long n) {
    unsigned h = 2166136667u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_407(long n) {
    switch ((int)n) {
    case 0: return 487;
    case 2: return -412;
    case 4: return n * 3 + 407;
    case 8: return 418;
    default: return n - 478;
    }
}
long fn_408(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 100;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_409(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000409u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_410(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 8;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_411(long n) {
    unsigned h = 2166136672u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_412(long n) {
    switch ((int)n) {
    case 0: return 492;
    case 2: return -417;
    case 4: return n * 3 + 412;
    case 8: return 423;
    default: return n - 483;
    }
}
long fn_413(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 105;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_414(long n) {
    int a = (int)n - 6;
    unsigned b = 4000000414u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_415(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 13;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_416(long n) {
    unsigned h = 2166136677u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_417(long n) {
    switch ((int)n) {
    case 0: return 497;
    case 2: return -422;
    case 4: return n * 3 + 417;
    case 8: return 428;
    default: return n - 488;
    }
}
long fn_418(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 110;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_419(long n) {
    int a = (int)n - 11;
    unsigned b = 4000000419u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_420(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 5;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_421(long n) {
    unsigned h = 2166136682u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_422(long n) {
    switch ((int)n) {
    case 0: return 502;
    case 2: return -427;
    case 4: return n * 3 + 422;
    case 8: return 433;
    default: return n - 493;
    }
}
long fn_423(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 115;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_424(long n) {
    int a = (int)n - 7;
    unsigned b = 4000000424u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_425(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 10;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_426(long n) {
    unsigned h = 2166136687u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_427(long n) {
    switch ((int)n) {
    case 0: return 507;
    case 2: return -432;
    case 4: return n * 3 + 427;
    case 8: return 438;
    default: return n - 498;
    }
}
long fn_428(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 103;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_429(long n) {
    int a = (int)n - 12;
    unsigned b = 4000000429u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_430(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 2;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_431(long n) {
    unsigned h = 2166136692u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_432(long n) {
    switch ((int)n) {
    case 0: return 512;
    case 2: return -437;
    case 4: return n * 3 + 432;
    case 8: return 443;
    default: return n - 503;
    }
}
long fn_433(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 108;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_434(long n) {
    int a = (int)n - 8;
    unsigned b = 4000000434u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_435(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 7;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_436(long n) {
    unsigned h = 2166136697u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_437(long n) {
    switch ((int)n) {
    case 0: return 517;
    case 2: return -442;
    case 4: return n * 3 + 437;
    case 8: return 448;
    default: return n - 508;
    }
}
long fn_438(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 113;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_439(long n) {
    int a = (int)n - 13;
    unsigned b = 4000000439u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_440(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 12;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_441(long n) {
    unsigned h = 2166136702u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_442(long n) {
    switch ((int)n) {
    case 0: return 522;
    case 2: return -447;
    case 4: return n * 3 + 442;
    case 8: return 453;
    default: return n - 513;
    }
}
long fn_443(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 101;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_444(long n) {
    int a = (int)n - 9;
    unsigned b = 4000000444u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_445(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 4;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_446(long n) {
    unsigned h = 2166136707u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_447(long n) {
    switch ((int)n) {
    case 0: return 527;
    case 2: return -452;
    case 4: return n * 3 + 447;
    case 8: return 458;
    default: return n - 518;
    }
}
long fn_448(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 106;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_449(long n) {
    int a = (int)n - 14;
    unsigned b = 4000000449u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_450(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 9;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_451(long n) {
    unsigned h = 2166136712u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_452(long n) {
    switch ((int)n) {
    case 0: return 532;
    case 2: return -457;
    case 4: return n * 3 + 452;
    case 8: return 463;
    default: return n - 523;
    }
}
long fn_453(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 111;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_454(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000454u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_455(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 1;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_456(long n) {
    unsigned h = 2166136717u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_457(long n) {
    switch ((int)n) {
    case 0: return 537;
    case 2: return -462;
    case 4: return n * 3 + 457;
    case 8: return 468;
    default: return n - 528;
    }
}
long fn_458(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 116;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_459(long n) {
    int a = (int)n - 6;
    unsigned b = 4000000459u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_460(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 6;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_461(long n) {
    unsigned h = 2166136722u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_462(long n) {
    switch ((int)n) {
    case 0: return 542;
    case 2: return -467;
    case 4: return n * 3 + 462;
    case 8: return 473;
    default: return n - 533;
    }
}
long fn_463(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 104;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_464(long n) {
    int a = (int)n - 11;
    unsigned b = 4000000464u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_465(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 11;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_466(long n) {
    unsigned h = 2166136727u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_467(long n) {
    switch ((int)n) {
    case 0: return 547;
    case 2: return -472;
    case 4: return n * 3 + 467;
    case 8: return 478;
    default: return n - 538;
    }
}
long fn_468(long n) {
    struct Pair p;
    p.tag = n - 12; p.value = n << 10; p.count = n - 109;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_469(long n) {
    int a = (int)n - 7;
    unsigned b = 4000000469u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_470(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 3;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_471(long n) {
    unsigned h = 2166136732u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_472(long n) {
    switch ((int)n) {
    case 0: return 552;
    case 2: return -477;
    case 4: return n * 3 + 472;
    case 8: return 483;
    default: return n - 543;
    }
}
long fn_473(long n) {
    struct Pair p;
    p.tag = n - 10; p.value = n << 10; p.count = n - 114;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_474(long n) {
    int a = (int)n - 12;
    unsigned b = 4000000474u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_475(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 8;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_476(long n) {
    unsigned h = 2166136737u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_477(long n) {
    switch ((int)n) {
    case 0: return 557;
    case 2: return -482;
    case 4: return n * 3 + 477;
    case 8: return 488;
    default: return n - 548;
    }
}
long fn_478(long n) {
    struct Pair p;
    p.tag = n - 8; p.value = n << 10; p.count = n - 102;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_479(long n) {
    int a = (int)n - 8;
    unsigned b = 4000000479u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_480(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 13;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_481(long n) {
    unsigned h = 2166136742u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_482(long n) {
    switch ((int)n) {
    case 0: return 562;
    case 2: return -487;
    case 4: return n * 3 + 482;
    case 8: return 493;
    default: return n - 553;
    }
}
long fn_483(long n) {
    struct Pair p;
    p.tag = n - 6; p.value = n << 10; p.count = n - 107;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_484(long n) {
    int a = (int)n - 13;
    unsigned b = 4000000484u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_485(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 5;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_486(long n) {
    unsigned h = 2166136747u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_487(long n) {
    switch ((int)n) {
    case 0: return 567;
    case 2: return -492;
    case 4: return n * 3 + 487;
    case 8: return 498;
    default: return n - 558;
    }
}
long fn_488(long n) {
    struct Pair p;
    p.tag = n - 11; p.value = n << 10; p.count = n - 112;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_489(long n) {
    int a = (int)n - 9;
    unsigned b = 4000000489u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_490(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 10;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_491(long n) {
    unsigned h = 2166136752u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_492(long n) {
    switch ((int)n) {
    case 0: return 572;
    case 2: return -497;
    case 4: return n * 3 + 492;
    case 8: return 503;
    default: return n - 563;
    }
}
long fn_493(long n) {
    struct Pair p;
    p.tag = n - 9; p.value = n << 10; p.count = n - 100;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_494(long n) {
    int a = (int)n - 14;
    unsigned b = 4000000494u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
long fn_495(long n) {
    int a[16], sum = 0;
    for (int j = 0; j < 16; j++) a[j] = j * n - 2;
    for (int j = 15; j >= 0; j--) sum += a[j];
    return sum;
}
long fn_496(long n) {
    unsigned h = 2166136757u;
    for (int j = 0; j < n; j++) h = (h ^ g_bytes[j & 7]) * 16777619u;
    return h ^ (h >> 13);
}
long fn_497(long n) {
    switch ((int)n) {
    case 0: return 577;
    case 2: return -502;
    case 4: return n * 3 + 497;
    case 8: return 508;
    default: return n - 568;
    }
}
long fn_498(long n) {
    struct Pair p;
    p.tag = n - 7; p.value = n << 10; p.count = n - 105;
    p.value += p.tag * p.count;
    return p.value;
}
long fn_499(long n) {
    int a = (int)n - 10;
    unsigned b = 4000000499u + n;
    return (a / 3 + a % 3 + (a >> 1)) + (long)(b / 7 | b % 7);
}
