// One step of the visualiser: the last picture, moved and faded, with the
// music drawn on top. Repeating that makes the trails.
#version 450
#extension GL_GOOGLE_include_directive : require
#include "visualiser.glsl"

layout(location = 0) in vec2 v_uv;
layout(set = 2, binding = 0) uniform sampler2D last;
layout(location = 0) out vec4 out_color;

mat2 turned(float angle) {
    float s = sin(angle);
    float c = cos(angle);
    return mat2(c, s, -s, c);
}

// Light from a thin line `far` away from here.
float line(float far, float width) {
    float x = far / width;
    return exp(-x * x);
}

void main() {
    float t = m.now.x;
    float aspect = m.now.y;
    float push = 0.010 * m.now.z + 0.008 * m.parts.x;
    // The middle is 0, top and bottom are -1 and 1.
    vec2 p = (v_uv * 2.0 - 1.0) * vec2(aspect, 1.0);
    float r = length(p);
    float angle = atan(p.y, p.x);

    vec4 shares = vec4(share(SMOKE), share(TUNNEL), share(FLOWER), share(BARS));

    // Where the light here was a step ago, in each scene.
    vec2 smoke = p * (0.993 - push)
        + 0.0045 * vec2(sin(p.y * 3.1 + t * 0.7), cos(p.x * 2.3 - t * 0.5))
        + 0.0025 * vec2(cos(p.y * 7.0 - t * 1.1), sin(p.x * 6.0 + t * 0.9));
    smoke = turned(0.004 * sin(t * 0.21)) * smoke;
    vec2 tunnel = turned(0.012 * sin(t * 0.17) + 0.004) * p * (0.978 - 1.4 * push);
    vec2 flower = turned(0.010 * cos(r * 3.0 - t * 0.6)) * p
        * (0.986 - push + 0.006 * sin(angle * 6.0 + t * 0.4));
    vec2 flame = p + vec2(0.003 * sin(p.y * 9.0 + t * 2.0), 0.011 + 0.4 * push);
    vec2 from = shares.x * smoke + shares.y * tunnel + shares.z * flower + shares.w * flame;

    vec2 uv = (from / vec2(aspect, 1.0) + 1.0) * 0.5;
    // Nothing comes in from outside the picture.
    vec2 inside = step(vec2(0.0), uv) * step(uv, vec2(1.0));
    vec3 light = texture(last, uv).rgb * inside.x * inside.y;
    float keep = dot(shares, vec4(0.972, 0.966, 0.968, 0.935));
    light = max(light * keep - 0.0012, 0.0);

    // What the music draws now. Colours drift with the song, so trails show
    // the colours of a moment ago further out.
    float drift = t * 0.045;
    if (shares.x > 0.0) {
        float x = p.x / aspect * 0.5 + 0.5;
        float ends = smoothstep(0.0, 0.12, x) * smoothstep(1.0, 0.88, x);
        float tilt = 0.25 * sin(t * 0.23);
        float y = tilt * p.x + 0.42 * ends * wave_at(x);
        light += palette(drift + x * 0.25) * line(p.y - y, 0.011) * 0.50 * shares.x;
        light += palette(drift + 0.45 + x * 0.25) * line(p.y + y, 0.008) * 0.22 * shares.x;
    }
    if (shares.y > 0.0) {
        // Mirrored left and right, so the ring closes.
        float around = abs(atan(p.x, -p.y)) / PI;
        float ring = 0.34 + 0.10 * m.parts.x + 0.13 * wave_at(around);
        light += palette(drift + around * 0.3) * line(r - ring, 0.012) * 0.60 * shares.y;
    }
    if (shares.z > 0.0) {
        // Six petals, each a mirrored piece of the wave.
        float petal = abs(fract((angle + t * 0.15) / (PI / 3.0)) * 2.0 - 1.0);
        float rim = 0.22 + 0.34 * petal * (0.45 + m.parts.y) + 0.10 * wave_at(petal);
        light += palette(drift + r * 0.4) * line(r - rim, 0.012) * 0.50 * shares.z;
        float heart = 0.10 + 0.07 * m.parts.x;
        light += palette(drift + 0.6) * line(r - heart, 0.010) * 0.35 * shares.z;
    }
    if (shares.w > 0.0) {
        int bar = bar_at(v_uv);
        if (bar >= 0) {
            float top = BARS_FLOOR - BARS_HEIGHT * m.bands[bar / 4][bar % 4];
            float lit = line(v_uv.y - top, 0.012);
            light += palette(drift + float(bar) / float(BANDS) * 0.6) * lit * 0.20 * shares.w;
        }
    }
    // Never so bright that it takes long to fade.
    out_color = vec4(min(light, vec3(2.0)), 1.0);
}
