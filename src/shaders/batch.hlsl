// One uber-shader for everything that is drawn: boxes, glyphs, characters, particles, icons.
cbuffer C : register(b0) { float2 vp; float time; float pad0; };
Texture2D<float> atlas : register(t0);
Texture2D chA : register(t1);
Texture2D chB : register(t2);
Texture2D thumbs : register(t3);
SamplerState smp : register(s0);

struct VI { float4 rect:A0; float4 uv:A1; float4 col:A2; float4 col2:A3; float4 p0:A4; float4 p1:A5; uint vid:SV_VertexID; };
struct VO {
    float4 pos:SV_Position; float2 l:L;
    nointerpolation float2 size:S; nointerpolation float4 uv:U; nointerpolation float4 col:C0; nointerpolation float4 col2:C1;
    nointerpolation float4 p0:P0; nointerpolation float4 p1:P1;
};

VO vs(VI i) {
    VO o; float2 c = float2(i.vid & 1, i.vid >> 1) * 2 - 1;
    float2 pad = 1.5;
    if (i.p0.x == 1) pad += abs(i.p0.zw) * 0.5 + abs(i.p1.z);
    if (i.p0.x == 0 || i.p0.x == 3) pad += i.p1.z;
    if (i.p0.x == 6) pad += i.p1.z * 2;
    float2 l = c * (i.rect.zw * 0.5 + pad);
    float2 p = l; p.x -= i.p1.y * l.y;
    float s, k; sincos(i.p1.x, s, k);
    p = float2(p.x * k - p.y * s, p.x * s + p.y * k) + i.rect.xy;
    o.pos = float4(p / vp * float2(2, -2) + float2(-1, 1), 0, 1);
    o.l = l; o.size = i.rect.zw; o.uv = i.uv; o.col = i.col; o.col2 = i.col2; o.p0 = i.p0; o.p1 = i.p1;
    return o;
}

float h1(float n) { return frac(sin(n * 127.1) * 43758.5453); }
float h2(float2 p) { return frac(sin(dot(p, float2(127.1, 311.7))) * 43758.5453); }
float n2(float2 p) {
    float2 i = floor(p), f = frac(p); f = f * f * (3 - 2 * f);
    return lerp(lerp(h2(i), h2(i + float2(1, 0)), f.x), lerp(h2(i + float2(0, 1)), h2(i + 1), f.x), f.y);
}
float box(float2 p, float2 b, float r) { float2 q = abs(p) - b + r; return length(max(q, 0)) + min(max(q.x, q.y), 0) - r; }
float seg(float2 p, float2 a, float2 b) { float2 pa = p - a, ba = b - a; return length(pa - ba * saturate(dot(pa, ba) / dot(ba, ba))); }
float tri(float2 p, float2 a, float2 b, float2 c) {
    float2 e0 = b - a, e1 = c - b, e2 = a - c, v0 = p - a, v1 = p - b, v2 = p - c;
    float2 q0 = v0 - e0 * saturate(dot(v0, e0) / dot(e0, e0)), q1 = v1 - e1 * saturate(dot(v1, e1) / dot(e1, e1)), q2 = v2 - e2 * saturate(dot(v2, e2) / dot(e2, e2));
    float s = sign(e0.x * e2.y - e0.y * e2.x);
    float2 d = min(min(float2(dot(q0, q0), s * (v0.x * e0.y - v0.y * e0.x)), float2(dot(q1, q1), s * (v1.x * e1.y - v1.y * e1.x))), float2(dot(q2, q2), s * (v2.x * e2.y - v2.y * e2.x)));
    return -sqrt(d.x) * sign(d.y);
}
float aa(float d) { return saturate(0.5 - d); } // every distance here is in pixels, so no gradient ops: branches stay real branches

// icons live in a [-1,1] box
float icon(float2 p, int id) {
    const float w = 0.11;
    if (id == 0) return tri(p, float2(-.55, -.8), float2(.85, 0), float2(-.55, .8)) - .06;
    if (id == 1) return min(box(p - float2(-.42, 0), float2(.22, .8), .05), box(p - float2(.42, 0), float2(.22, .8), .05));
    if (id == 2 || id == 3) { if (id == 3) p.x = -p.x; return min(tri(p, float2(-.75, -.68), float2(.4, 0), float2(-.75, .68)) - .05, box(p - float2(.62, 0), float2(.11, .72), .03)); }
    if (id == 4) { // shuffle
        float d = min(seg(p, float2(-.85, -.5), float2(-.45, -.5)), seg(p, float2(-.45, -.5), float2(.3, .5)));
        d = min(d, seg(p, float2(.3, .5), float2(.8, .5))); d = min(d, seg(p, float2(-.85, .5), float2(-.45, .5)));
        d = min(d, seg(p, float2(-.45, .5), float2(-.2, .17))); d = min(d, seg(p, float2(.08, -.2), float2(.3, -.5))); d = min(d, seg(p, float2(.3, -.5), float2(.8, -.5)));
        d = min(d, min(seg(p, float2(.85, .5), float2(.6, .26)), seg(p, float2(.85, .5), float2(.6, .74))));
        return min(d, min(seg(p, float2(.85, -.5), float2(.6, -.26)), seg(p, float2(.85, -.5), float2(.6, -.74)))) - w;
    }
    if (id == 5 || id == 6) { // repeat / repeat one
        float d = abs(box(p, float2(.82, .52), .3)) - w;
        d = max(d, -box(p - float2(.1, -.52), float2(.24, .2), 0)); d = max(d, -box(p - float2(-.1, .52), float2(.24, .2), 0));
        d = min(d, tri(p, float2(.02, -.86), float2(.42, -.52), float2(.02, -.18))); d = min(d, tri(p, float2(-.02, .86), float2(-.42, .52), float2(-.02, .18)));
        if (id == 6) d = min(d, min(seg(p, float2(.02, -.2), float2(.02, .22)), seg(p, float2(.02, -.2), float2(-.12, -.1))) - .08);
        return d;
    }
    if (id == 7 || id == 8) { // volume / mute
        float d = min(box(p - float2(-.68, 0), float2(.2, .26), .03), tri(p, float2(-.85, 0), float2(-.05, -.75), float2(-.05, .75)));
        if (id == 7) { float r = length(p - float2(-.1, 0)); d = min(d, max(min(abs(r - .45), abs(r - .85)) - w, -(p.x - .12 - abs(p.y) * .35))); }
        else d = min(d, min(seg(p, float2(.3, -.3), float2(.85, .3)), seg(p, float2(.3, .3), float2(.85, -.3))) - w);
        return d;
    }
    if (id == 9) { float2 q = abs(p); return min(seg(q, float2(.8, .8), float2(.8, .35)), seg(q, float2(.8, .8), float2(.35, .8))) - w; }
    if (id == 10) { float a = atan2(p.y, p.x), r = length(p); return max(r - .62 - .2 * smoothstep(-.25, .25, cos(a * 8)), .3 - r); }
    if (id == 11) return seg(p, float2(-.6, 0), float2(.6, 0)) - .07;
    if (id == 12) return abs(box(p, float2(.58, .58), 0)) - .07;
    if (id == 13) return min(seg(p, float2(-.55, -.55), float2(.55, .55)), seg(p, float2(-.55, .55), float2(.55, -.55))) - .07;
    if (id == 14) return min(abs(box(p - float2(-.15, .15), float2(.48, .48), 0)) - .07, max(abs(box(p - float2(.12, -.12), float2(.5, .5), 0)) - .07, -box(p - float2(-.15, .15), float2(.55, .55), 0)));
    if (id == 15) { float2 q = p - float2(0, .1); return min(min(seg(p, float2(-.75, -.35), float2(.75, -.35)), seg(p, float2(-.75, .05), float2(.75, .05))), seg(p, float2(-.75, .45), float2(.2, .45))) - w; }
    return 1;
}

float lod(Texture2D t, float2 uv, float2 px) { float w, h; t.GetDimensions(w, h); return max(0, log2(abs(uv.y) * h / px.y) - .35); }
float4 chr(int k, float2 uv, float l) { return k == 2 ? chA.SampleLevel(smp, uv, l) : chB.SampleLevel(smp, uv, l); }

float4 ps(VO i) : SV_Target {
    int kind = (int)i.p0.x; float4 c = i.col; float2 t = i.l / i.size + .5; float a = 1;
    if (kind == 0) {
        float d = box(i.l, i.size * .5, min(i.p0.y, min(i.size.x, i.size.y) * .5));
        if (i.p1.w > 0) d = abs(d + i.p1.w * .5) - i.p1.w * .5;
        a = i.p1.z > 0 ? smoothstep(i.p1.z, -i.p1.z, d) : aa(d);
    } else if (kind == 1) {
        if (i.p1.z != 0) { float row = floor(t.y * 7), f = floor(time * 24); t.x += (h2(float2(row, f)) - .5) * i.p1.z / i.size.x * step(.45, h2(float2(f, row + 3))); }
        float2 b = i.p0.zw / i.size; float2 du = i.uv.zw - i.uv.xy; float s = 0;
        if (dot(b, b) < 1e-6) { float2 q = saturate(t); s = atlas.SampleLevel(smp, i.uv.xy + du * q, 0) * all(q == t); }
        else {
            float j = h2(i.pos.xy) - .5;
            [loop] for (int n = 0; n < 22; n++) { float2 u = t + b * ((n + .5 + j) / 22 - .5); s += all(saturate(u) == u) ? atlas.SampleLevel(smp, i.uv.xy + du * u, 0) : 0; }
            s /= 22;
        }
        a = s;
    } else if (kind == 2 || kind == 12) {
        int k = kind == 12 ? 3 : 2;
        float2 u = t; float2 dc = t - float2(.5, .38);
        float w = smoothstep(.16, .55, length(dc)) * i.p1.z;
        u.x += (sin(time * 1.35 + t.y * 5.5) * .6 + sin(time * 2.2 + t.y * 11 + t.x * 4) * .4) * w;
        u.y += sin(time * 1.1 + t.x * 6) * w * .45;
        u = lerp(i.uv.xy, i.uv.zw, u);
        float lv = k == 2 ? lod(chA, i.uv.zw - i.uv.xy, i.size) : lod(chB, i.uv.zw - i.uv.xy, i.size); float4 x = chr(k, u, lv); float inb = all(saturate(u) == u); x.a *= inb;
        x.rgb = lerp(x.rgb, i.col2.rgb, i.col2.a);
        if (i.p1.w > 0) { // sticker outline
            float m = 0; float2 px = i.p1.w / i.size;
            [unroll] for (int n = 0; n < 16; n++) { float s, q; sincos(n * .3927, s, q); m = max(m, chr(k, u + float2(q, s) * px, lv).a); }
            x.rgb = lerp(i.col.rgb, x.rgb, x.a); x.a = max(x.a, m * inb); return float4(x.rgb, x.a * i.col.a);
        }
        c = float4(x.rgb * i.col.rgb, i.col.a); a = x.a;
    } else if (kind == 3) {
        float d = length(i.l) - i.size.x * .5; a = i.p1.z > 0 ? smoothstep(i.p1.z, -i.p1.z, d) : aa(d);
    } else if (kind == 4) {
        float2 u = lerp(i.uv.xy, i.uv.zw, saturate(t - float2(i.p1.y * i.l.y / i.size.x * .5, 0)));
        float4 x = thumbs.SampleLevel(smp, u, lod(thumbs, i.uv.zw - i.uv.xy, i.size)); float g = dot(x.rgb, float3(.3, .59, .11)); x.rgb = lerp(x.rgb, g, i.p1.z);
        c = float4(lerp(i.col2.rgb, x.rgb, x.a), i.col.a); a = aa(box(i.l, i.size * .5, i.p0.y));
    } else if (kind == 5) { // halftone
        float cell = i.p1.z; float2 p = mul(float2x2(.7071, -.7071, .7071, .7071), i.l) / cell; float2 q = frac(p) - .5;
        float2 ctr = mul(float2x2(.7071, .7071, -.7071, .7071), (floor(p) + .5) * cell) / i.size + .5;
        float g = i.p1.w > 0 ? 1 - length((ctr - .5) * 2) : ctr.y; g = saturate(g) * i.p0.y;
        a = aa((length(q) - sqrt(g) * .72) * cell) * step(.02, g);
    } else if (kind == 6) { // rough ink disc / ring
        float an = atan2(i.l.y, i.l.x), r = length(i.l), R = i.size.x * .5;
        float ro = (n2(float2(an * 9 + 40, i.p0.y)) - .5) * i.p1.z + (n2(float2(an * 40 + 200, i.p0.y + 3)) - .5) * i.p1.z * .4;
        float d = r - R + ro; if (i.p1.w > 0) d = abs(d + i.p1.w * .5) - i.p1.w * .5 * (.55 + .9 * n2(float2(an * 3 + 9, i.p0.y + 7)));
        a = aa(d);
    } else if (kind == 7) { // vignette background
        float2 q = (t - i.uv.xy) * i.uv.zw; float g = smoothstep(i.p1.z, i.p1.w, length(q));
        c = lerp(i.col, i.col2, g); c.rgb += (h2(i.pos.xy) - .5) / 160;
    } else if (kind == 8) {
        float2 p = i.l / (i.size * .5); a = saturate(.5 - icon(p, (int)i.p0.y) * i.size.x * .5);
    } else if (kind == 9) { // dry brush stroke
        float x = t.x, y = (t.y - .5) * 2; float sd = i.p0.y;
        float h = smoothstep(0, .06, x) * (1 - .55 * smoothstep(.45, 1, x)); y += (n2(float2(x * 3 + sd, 1)) - .5) * .18;
        float st = n2(float2(x * 2.2 + sd, y * 26 + sd * 3)) * .65 + n2(float2(x * 9, y * 60 + sd)) * .35;
        float dry = smoothstep(.35, 1.05, x) * .85 + .16;
        a = smoothstep(0, .06, h - abs(y)) * smoothstep(dry - .12, dry + .05, st + .28 * (1 - x));
        a *= step(x, i.p1.z);
    } else if (kind == 10) { // manga focus lines
        float2 q = (t - i.uv.xy) * i.size / i.size.y; float an = atan2(q.y, q.x) / 6.2831853 + .5, r = length(q * float2(.75, 1));
        float n = n2(float2(an * 170, i.p0.y * 17)) * .6 + n2(float2(an * 420, i.p0.y * 31)) * .4;
        a = smoothstep(.0, .035, r - lerp(.62, .3, i.p1.z) - (1 - n) * .55) * step(.42, n);
    } else if (kind == 11) { // petal
        float2 p = i.l / (i.size * .5); float d = length(float2(p.x, p.y * (1.7 + p.x * .6))) - .95; a = saturate(.5 - d * i.size.x * .5);
    }
    return float4(c.rgb, c.a * a);
}
