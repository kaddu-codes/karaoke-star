// SDL GPU, SPIR-V: fragment samplers live in set 2. Output is premultiplied.
#version 450

layout(location = 0) in vec2 v_local;
layout(location = 1) in flat vec2 v_half;
layout(location = 2) in vec2 v_uv;
layout(location = 3) in flat vec4 v_fill;
layout(location = 4) in flat vec4 v_edge;
layout(location = 5) in flat vec4 v_glow;
layout(location = 6) in flat vec4 v_params;
layout(location = 7) in flat vec4 v_extra;
layout(location = 8) in flat vec4 v_clip;

layout(set = 2, binding = 0) uniform sampler2D atlas;
layout(set = 2, binding = 1) uniform sampler2D covers;

layout(location = 0) out vec4 out_color;

const float MODE_GLYPH = 1.0;
const float MODE_HATCHED = 2.0;
const float MODE_SEGMENT = 3.0;
const float MODE_TRIANGLE = 4.0;
const float MODE_DIAMOND = 5.0;
const float MODE_STAR = 6.0;
const float MODE_CROWN = 7.0;
const float MODE_COVER = 8.0;
const float MODE_TRIANGLE3 = 9.0;
const float MODE_RIDGE = 10.0;
const float MODE_RING = 11.0;

vec4 premultiply(vec4 c) {
    return vec4(c.rgb * c.a, c.a);
}

// Signed distance to a rounded box centred on 0: negative inside.
float rounded_box(vec2 p, vec2 half_size, float radius) {
    radius = min(radius, min(half_size.x, half_size.y));
    vec2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

// Distance to a line from a to b, minus its half width: a line with round
// ends.
float segment(vec2 p, vec2 a, vec2 b, float half_width) {
    vec2 pa = p - a;
    vec2 ba = b - a;
    float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h) - half_width;
}

// An upright equilateral triangle that fits a box of half size `r`.
float triangle(vec2 p, float r) {
    const float k = sqrt(3.0);
    p.y = -p.y + r * 0.25; // screen y points down; sit it in the box
    p.x = abs(p.x) - r;
    p.y = p.y + r / k;
    if (p.x + k * p.y > 0.0) {
        p = vec2(p.x - k * p.y, -k * p.x - p.y) / 2.0;
    }
    p.x -= clamp(p.x, -2.0 * r, 0.0);
    return -length(p) * sign(p.y);
}

// Any triangle, corners from the box centre. Negative inside. After
// Inigo Quilez.
float triangle3(vec2 p, vec2 p0, vec2 p1, vec2 p2) {
    vec2 e0 = p1 - p0, e1 = p2 - p1, e2 = p0 - p2;
    vec2 v0 = p - p0, v1 = p - p1, v2 = p - p2;
    vec2 pq0 = v0 - e0 * clamp(dot(v0, e0) / dot(e0, e0), 0.0, 1.0);
    vec2 pq1 = v1 - e1 * clamp(dot(v1, e1) / dot(e1, e1), 0.0, 1.0);
    vec2 pq2 = v2 - e2 * clamp(dot(v2, e2) / dot(e2, e2), 0.0, 1.0);
    float s = sign(e0.x * e2.y - e0.y * e2.x);
    vec2 d = min(min(vec2(dot(pq0, pq0), s * (v0.x * e0.y - v0.y * e0.x)),
                     vec2(dot(pq1, pq1), s * (v1.x * e1.y - v1.y * e1.x))),
                     vec2(dot(pq2, pq2), s * (v2.x * e2.y - v2.y * e2.x)));
    return -sqrt(d.x) * sign(d.y);
}

// The part of the box below a line from (left, y0) to (right, y1): one
// stretch of a mountain ridge. Smooth along the line; the sides are cut
// sharp at the box, so stretches side by side meet without a seam.
float ridge(vec2 p, vec2 half_size, float y0, float y1) {
    float t = (p.x + half_size.x) / (2.0 * half_size.x);
    float line_y = mix(y0, y1, t);
    float slope = (y1 - y0) / (2.0 * half_size.x);
    float d = (line_y - p.y) / sqrt(1.0 + slope * slope);
    bool inside_x = p.x >= -half_size.x && p.x < half_size.x;
    bool inside_y = p.y <= half_size.y;
    return (inside_x && inside_y) ? d : 1e4;
}

// A square turned on its corner, filling a box of half size `r`.
float diamond(vec2 p, float r) {
    return (abs(p.x) + abs(p.y) - r) * 0.70710678;
}

// A five-pointed star with its points at radius `r` and its inner corners
// at `r * inner`, point up, centred in its box. After Inigo Quilez.
float star(vec2 p, float r, float inner) {
    // Screen y points down; the shape's box is a little taller than wide.
    p.y = -p.y + r * 0.095;
    const vec2 k1 = vec2(0.809016994375, -0.587785252292);
    const vec2 k2 = vec2(-k1.x, k1.y);
    p.x = abs(p.x);
    p -= 2.0 * max(dot(k1, p), 0.0) * k1;
    p -= 2.0 * max(dot(k2, p), 0.0) * k2;
    p.x = abs(p.x);
    p.y -= r;
    vec2 ba = inner * vec2(-k1.y, k1.x) - vec2(0.0, 1.0);
    float h = clamp(dot(p, ba) / dot(ba, ba), 0.0, r);
    return length(p - ba * h) * sign(p.y * ba.x - p.x * ba.y);
}

// Distance to a closed polygon, negative inside. After Inigo Quilez.
const int CROWN_POINTS = 7;
float polygon(vec2 p, vec2 v[CROWN_POINTS]) {
    float d = dot(p - v[0], p - v[0]);
    float s = 1.0;
    for (int i = 0, j = CROWN_POINTS - 1; i < CROWN_POINTS; j = i, i++) {
        vec2 e = v[j] - v[i];
        vec2 w = p - v[i];
        vec2 b = w - e * clamp(dot(w, e) / dot(e, e), 0.0, 1.0);
        d = min(d, dot(b, b));
        bvec3 c = bvec3(p.y >= v[i].y, p.y < v[j].y, e.x * w.y > e.y * w.x);
        if (all(c) || all(not(c))) {
            s *= -1.0;
        }
    }
    return s * sqrt(d);
}

// The crown of the results design (an 80 by 56 SVG): five points, three
// balls on the tips. `p` in those units, from the top left.
float crown(vec2 p) {
    vec2 v[CROWN_POINTS] = vec2[](
        vec2(10.0, 50.0), vec2(4.0, 17.0), vec2(23.0, 31.0), vec2(40.0, 7.0),
        vec2(57.0, 31.0), vec2(76.0, 17.0), vec2(70.0, 50.0)
    );
    float d = polygon(p, v);
    d = min(d, length(p - vec2(4.0, 14.0)) - 4.5);
    d = min(d, length(p - vec2(40.0, 5.0)) - 5.0);
    d = min(d, length(p - vec2(76.0, 14.0)) - 4.5);
    return d;
}

void main() {
    vec2 at = gl_FragCoord.xy;
    if (at.x < v_clip.x || at.y < v_clip.y || at.x > v_clip.z || at.y > v_clip.w) {
        discard;
    }
    float mode = v_params.w;
    if (abs(mode - MODE_GLYPH) < 0.5) {
        float coverage = texture(atlas, v_uv).r;
        out_color = premultiply(v_fill) * coverage;
        return;
    }

    float radius = v_params.x;
    float outline = v_params.y;
    float glow_radius = v_params.z;

    // A cover thumbnail with rounded corners, faded by the fill's alpha.
    if (abs(mode - MODE_COVER) < 0.5) {
        float inside = clamp(0.5 - rounded_box(v_local, v_half, radius), 0.0, 1.0);
        vec4 c = texture(covers, v_uv);
        out_color = vec4(c.rgb, 1.0) * c.a * v_fill.a * inside;
        return;
    }

    float d;
    // Star: v_extra.x is how much is filled, from the left; the rest is
    // v_edge. Crown: v_extra.x is its turn in radians; below its band line
    // it is v_edge.
    vec4 fill = v_fill;
    if (abs(mode - MODE_STAR) < 0.5) {
        float r = min(v_half.x, v_half.y * 1.05);
        d = star(v_local, r, 0.47);
        float edge_x = -v_half.x + 2.0 * v_half.x * clamp(v_extra.x, 0.0, 1.0);
        fill = v_local.x <= edge_x ? v_fill : v_edge;
        outline = 0.0;
    } else if (abs(mode - MODE_CROWN) < 0.5) {
        float c = cos(v_extra.x);
        float s = sin(v_extra.x);
        vec2 q = vec2(c * v_local.x + s * v_local.y, -s * v_local.x + c * v_local.y);
        float units = 80.0 / (2.0 * v_half.x);
        vec2 p = (q + v_half) * units;
        d = crown(p) / units;
        fill = p.y >= 41.0 ? v_edge : v_fill;
        outline = 0.0;
    } else if (abs(mode - MODE_SEGMENT) < 0.5) {
        d = segment(v_local, v_extra.xy, v_extra.zw, radius);
    } else if (abs(mode - MODE_TRIANGLE) < 0.5) {
        d = triangle(v_local, min(v_half.x, v_half.y));
    } else if (abs(mode - MODE_TRIANGLE3) < 0.5) {
        // Corners: v_params.xy, v_extra.xy and v_extra.zw.
        d = triangle3(v_local, v_params.xy, v_extra.xy, v_extra.zw);
        outline = 0.0;
    } else if (abs(mode - MODE_RIDGE) < 0.5) {
        // The line's height at the box's left and right: v_extra.x, .y.
        d = ridge(v_local, v_half, v_extra.x, v_extra.y);
        outline = 0.0;
    } else if (abs(mode - MODE_RING) < 0.5) {
        // A rounded rectangle's outline (v_extra: its centre from ours, its
        // half size), `outline` thick. The colour runs from v_fill on our
        // left to v_edge on our right.
        d = abs(rounded_box(v_local - v_extra.xy, v_extra.zw, radius)) - outline * 0.5;
        fill = mix(v_fill, v_edge, clamp(v_local.x / (2.0 * v_half.x) + 0.5, 0.0, 1.0));
        outline = 0.0;
    } else if (abs(mode - MODE_DIAMOND) < 0.5) {
        d = diamond(v_local, min(v_half.x, v_half.y));
    } else {
        d = rounded_box(v_local, v_half, radius);
    }
    float inside = clamp(0.5 - d, 0.0, 1.0);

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
