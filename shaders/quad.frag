// SDL GPU, SPIR-V: fragment samplers live in set 2. Output is premultiplied.
#version 450

layout(location = 0) in vec2 v_local;
layout(location = 1) in flat vec2 v_half;
layout(location = 2) in vec2 v_uv;
layout(location = 3) in flat vec4 v_fill;
layout(location = 4) in flat vec4 v_edge;
layout(location = 5) in flat vec4 v_glow;
layout(location = 6) in flat vec4 v_params;

layout(set = 2, binding = 0) uniform sampler2D atlas;

layout(location = 0) out vec4 out_color;

const float MODE_GLYPH = 1.0;
const float MODE_HATCHED = 2.0;

vec4 premultiply(vec4 c) {
    return vec4(c.rgb * c.a, c.a);
}

// Signed distance to a rounded box centred on 0: negative inside.
float rounded_box(vec2 p, vec2 half_size, float radius) {
    radius = min(radius, min(half_size.x, half_size.y));
    vec2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

void main() {
    float mode = v_params.w;
    if (abs(mode - MODE_GLYPH) < 0.5) {
        float coverage = texture(atlas, v_uv).r;
        out_color = premultiply(v_fill) * coverage;
        return;
    }

    float radius = v_params.x;
    float outline = v_params.y;
    float glow_radius = v_params.z;

    float d = rounded_box(v_local, v_half, radius);
    float inside = clamp(0.5 - d, 0.0, 1.0);

    vec4 fill = v_fill;
    if (abs(mode - MODE_HATCHED) < 0.5) {
        float spacing = max(v_uv.x, 2.0);
        float stripe = step(0.5, fract((v_local.x + v_local.y) / spacing));
        fill.a *= mix(0.25, 1.0, stripe);
    }
    vec4 color = premultiply(fill);
    if (outline > 0.0) {
        float band = clamp(d + outline + 0.5, 0.0, 1.0);
        vec4 edge = premultiply(v_edge) * band;
        color = edge + color * (1.0 - edge.a);
    }
    color *= inside;

    if (glow_radius > 0.0 && v_glow.a > 0.0) {
        // Roughly a CSS box-shadow: a Gaussian falloff outside the shape.
        float sigma = glow_radius * 0.5;
        float outside = max(d, 0.0);
        float glow = exp(-(outside * outside) / (2.0 * sigma * sigma));
        color += premultiply(v_glow) * glow * (1.0 - color.a);
    }
    out_color = color;
}
