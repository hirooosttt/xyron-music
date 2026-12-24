// Camera pass: shake, directional blur, chromatic aberration, grain, invert.
cbuffer P : register(b0) { float2 res; float2 blur; float2 shift; float chroma; float zoom; float rot; float invert; float grain; float time; float4 flash; float4 desat; };
Texture2D tex : register(t0);
SamplerState smp : register(s0);
struct VO { float4 pos:SV_Position; float2 uv:T; };
VO vs(uint i : SV_VertexID) { VO o; o.uv = float2((i << 1) & 2, i & 2); o.pos = float4(o.uv * float2(2, -2) + float2(-1, 1), 0, 1); return o; }
float h2(float2 p) { return frac(sin(dot(p, float2(127.1, 311.7))) * 43758.5453); }
float4 ps(VO v) : SV_Target {
    float2 q = (v.uv - .5) * res; float s, c; sincos(rot, s, c);
    q = float2(q.x * c - q.y * s, q.x * s + q.y * c) / zoom + shift;
    float2 uv = q / res + .5; float3 o;
    if (chroma < .05 && dot(blur, blur) < .05) o = tex.SampleLevel(smp, uv, 0).rgb;
    else {
        float2 d = blur / res, ch = (normalize(blur + float2(1e-3, 0)) * chroma) / res; float j = h2(v.pos.xy) - .5; o = 0;
        [loop] for (int n = 0; n < 12; n++) {
            float2 u = uv + d * ((n + .5 + j) / 12 - .5);
            o += float3(tex.SampleLevel(smp, u - ch, 0).r, tex.SampleLevel(smp, u, 0).g, tex.SampleLevel(smp, u + ch, 0).b);
        }
        o /= 12;
    }
    o = lerp(o, dot(o, float3(.35, .5, .15)).xxx + desat.rgb, desat.a); // paused: the red drains away
    o = lerp(o, 1 - o, invert);
    o = lerp(o, flash.rgb, flash.a);
    o += (h2(v.pos.xy + frac(time) * 61) - .5) * grain;
    return float4(o, 1);
}
