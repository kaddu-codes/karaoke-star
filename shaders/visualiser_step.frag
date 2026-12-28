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
    float energy = m.now.z;
    float kick = m.hits.x;
    float snare = m.hits.y;
    float hat = m.hits.z;
    // Trails crawl in quiet parts, stream in loud ones and leap on a kick.
    float push = 0.010 * energy + 0.026 * kick;
    // How brightly the music draws.
    float glow = 0.45 + 0.45 * energy + 0.45 * kick;
    // The middle is 0, top and bottom are -1 and 1.
    vec2 p = (v_uv * 2.0 - 1.0) * vec2(aspect, 1.0);
    float r = length(p);
    float angle = atan(p.y, p.x);

    float smoke = share(SMOKE);
    float orbits = share(ORBITS);
    float bars = share(BARS);
    float aurora = share(AURORA);
    float tunnel = share(TUNNEL);
    float fireworks = share(FIREWORKS);
    float flower = share(FLOWER);
    float spiral = share(SPIRAL);

    // Where the light here was a step ago, in each scene.
    vec2 drifting = p * (0.996 - push)
        + 0.0045 * vec2(sin(p.y * 3.1 + t * 0.7), cos(p.x * 2.3 - t * 0.5))
        + 0.0025 * vec2(cos(p.y * 7.0 - t * 1.1), sin(p.x * 6.0 + t * 0.9));
    vec2 from = smoke * (turned(0.004 * sin(t * 0.21)) * drifting);
    from += orbits * (turned(-0.006) * p * (0.995 - 0.7 * push));
    from += bars * (p + vec2(0.003 * sin(p.y * 9.0 + t * 2.0), 0.007 + 0.5 * push));
    from += aurora * (p + vec2(0.003 * sin(p.y * 4.0 + t * 0.6), 0.003 + 0.4 * push));
    from += tunnel * (turned(0.012 * sin(t * 0.17) + 0.004) * p * (0.986 - 1.3 * push));
    from += fireworks * (p - vec2(0.0, 0.0015));
    from += flower * (turned(0.010 * cos(r * 3.0 - t * 0.6)) * p
        * (0.993 - push + 0.006 * sin(angle * 6.0 + t * 0.4)));
    from += spiral * (turned(0.010) * p * (0.990 - push));

    vec2 uv = (from / vec2(aspect, 1.0) + 1.0) * 0.5;
    // Nothing comes in from outside the picture.
    vec2 inside = step(vec2(0.0), uv) * step(uv, vec2(1.0));
    vec3 light = texture(last, uv).rgb * inside.x * inside.y;
    float keep = smoke * 0.972 + orbits * 0.972 + bars * 0.935 + aurora * 0.950
        + tunnel * 0.966 + fireworks * 0.945 + flower * 0.968 + spiral * 0.950;
    light = max(light * keep - 0.0012, 0.0);

    // What the music draws now. Colours drift with the song, so trails show
    // the colours of a moment ago further out.
    float drift = t * 0.045;
    if (smoke > 0.0) {
        float x = p.x / aspect * 0.5 + 0.5;
        float ends = smoothstep(0.0, 0.12, x) * smoothstep(1.0, 0.88, x);
        float tilt = 0.25 * sin(t * 0.23);
        float y = tilt * p.x + (0.16 + 0.46 * energy + 0.22 * kick) * ends * wave_at(x);
        light += palette(drift + x * 0.25) * line(p.y - y, 0.010 + 0.008 * kick) * glow * smoke;
        light += palette(drift + 0.45 + x * 0.25) * line(p.y + y, 0.008) * (0.12 + 0.6 * snare) * smoke;
    }
    if (tunnel > 0.0) {
        // Mirrored left and right, so the ring closes.
        float around = abs(atan(p.x, -p.y)) / PI;
        float ring = 0.20 + 0.10 * energy + 0.20 * kick + (0.08 + 0.18 * energy) * wave_at(around);
        light += palette(drift + around * 0.3) * line(r - ring, 0.012 + 0.008 * kick) * glow * tunnel;
    }
    if (flower > 0.0) {
        // Six petals, each a mirrored piece of the wave.
        float petal = abs(fract((angle + t * 0.15) / (PI / 3.0)) * 2.0 - 1.0);
        float rim = 0.16 + 0.10 * kick + petal * (0.12 + 0.25 * energy + 0.34 * snare)
            + (0.05 + 0.12 * energy) * wave_at(petal);
        light += palette(drift + r * 0.4) * line(r - rim, 0.012) * glow * flower;
        float heart = 0.06 + 0.16 * kick;
        light += palette(drift + 0.6) * line(r - heart, 0.010) * (0.15 + 0.6 * kick) * flower;
    }
    if (bars > 0.0) {
        int bar = bar_at(v_uv);
        if (bar >= 0) {
            float top = BARS_FLOOR - BARS_HEIGHT * m.bands[bar / 4][bar % 4];
            float lit = line(v_uv.y - top, 0.012);
            light += palette(drift + float(bar) / float(BANDS) * 0.6) * lit * (0.10 + 0.25 * kick) * bars;
        }
    }
    if (orbits > 0.0) {
        // Comets, each going round with its own part of the sound.
        for (int i = 0; i < 10; i++) {
            float n = float(i);
            float level = band_near((n + 0.5) / 10.0);
            float way = i % 2 == 0 ? 1.0 : -1.0;
            float at = way * t * (1.5 - 0.09 * n) + n * 2.4;
            float reach = 0.16 + 0.075 * n + 0.22 * level + 0.10 * kick;
            vec2 comet = reach * vec2(1.35 * cos(at), sin(at));
            float head = line(length(p - comet), 0.008 + 0.024 * level);
            light += palette(drift + n * 0.1) * head * (0.08 + 1.1 * level) * orbits;
        }
    }
    if (aurora > 0.0) {
        // Three curtains of light, each hanging from a slow wave.
        for (int i = 0; i < 3; i++) {
            float n = float(i);
            float x = p.x / aspect * 0.5 + 0.5;
            float hem = 0.30 - 0.28 * n + 0.16 * sin(p.x * (1.3 + 0.4 * n) + t * 0.35 + n * 2.0)
                + 0.05 * sin(p.x * 4.1 - t * 0.6 + n);
            float up = hem - p.y;
            float level = band_near(fract(x * 0.8 + n * 0.21));
            float tall = 0.08 + 0.65 * level * level + 0.18 * kick;
            float curtain = smoothstep(-0.03, 0.02, up) * exp(-max(up, 0.0) / tall);
            float folds = 0.6 + 0.4 * sin(p.x * 23.0 + 5.0 * sin(p.x * 2.0 + t * 0.4) + n * 4.0);
            folds += 0.5 * hat * sin(p.x * 61.0 + n);
            light += palette(drift + n * 0.2 + up * 0.5) * curtain * folds
                * (0.008 + 0.100 * level * level + 0.03 * kick) * aurora;
        }
    }
    if (fireworks > 0.0) {
        // One goes up with each kick (src/visualiser.rs).
        const float RAYS = 18.0;
        for (int i = 0; i < BURSTS; i++) {
            float age = m.bursts[i].z;
            float dice = m.bursts[i].w;
            if (age >= 1.0) continue;
            vec2 q = p - m.bursts[i].xy - vec2(0.0, 0.22 * age * age);
            // One ray's slice, turned to lie along x.
            float slice = 2.0 * PI / RAYS;
            float a = mod(atan(q.y, q.x) + dice * 6.0, slice) - slice * 0.5;
            vec2 folded = length(q) * vec2(cos(a), sin(a));
            float reach = (0.35 + 0.35 * dice) * (1.0 - exp(-4.5 * age));
            float fade = (1.0 - age) * (1.0 - age);
            float rays = line(length(folded - vec2(reach, 0.0)), 0.014)
                + 0.6 * line(length(folded - vec2(reach * 0.6, 0.0)), 0.011);
            light += palette(dice + age * 0.3) * rays * fade * (0.6 + 0.6 * energy) * fireworks;
        }
    }
    if (spiral > 0.0) {
        // Three arms; along them, from the middle out, low to high sounds.
        float along = log(r + 0.04);
        float arm = 0.5 + 0.5 * cos(3.0 * angle - 6.0 * along - t * 1.3);
        float level = band_near(r * 0.6);
        float arms = pow(arm, 16.0 - 11.0 * kick) * exp(-r * 0.9) * smoothstep(0.02, 0.12, r);
        light += palette(drift + r * 0.45) * arms * (0.01 + 0.17 * level * level + 0.05 * kick) * spiral;
        light += palette(drift + 0.5) * line(r, 0.04 + 0.12 * kick) * (0.03 + 0.10 * kick) * spiral;
    }
    // Sparks thrown off by the hits; the trails carry them on.
    for (int i = 0; i < SPARKS; i++) {
        vec4 spark = m.sparks[i];
        if (spark.z <= 0.0) continue;
        light += palette(drift + spark.w) * line(length(p - spark.xy), 0.011) * spark.z;
    }
    // Never so bright that it takes long to fade.
    out_color = vec4(min(light, vec3(2.0)), 1.0);
}
