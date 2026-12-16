// One instance per rectangle or glyph. SDL GPU, SPIR-V: vertex uniforms
// live in set 1.
#version 450

layout(location = 0) in vec4 a_rect;   // x, y, width, height in pixels
layout(location = 1) in vec4 a_uv;     // atlas u0, v0, u1, v1 (glyphs, covers); hatch spacing in .x;
                                       // segment ends x0, y0, x1, y1 from the centre (segments)
layout(location = 2) in vec4 a_fill;   // straight alpha
layout(location = 3) in vec4 a_edge;
layout(location = 4) in vec4 a_glow;
layout(location = 5) in vec4 a_params; // radius, outline width, glow radius, mode
layout(location = 6) in vec4 a_clip;   // left, top, right, bottom in pixels

layout(set = 1, binding = 0) uniform Screen {
    vec4 size; // width, height in pixels
} screen;

layout(location = 0) out vec2 v_local;
layout(location = 1) out flat vec2 v_half;
layout(location = 2) out vec2 v_uv;
layout(location = 3) out flat vec4 v_fill;
layout(location = 4) out flat vec4 v_edge;
layout(location = 5) out flat vec4 v_glow;
layout(location = 6) out flat vec4 v_params;
layout(location = 7) out flat vec4 v_extra;
layout(location = 8) out flat vec4 v_clip;

const vec2 CORNERS[6] = vec2[](
    vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
    vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)
);

void main() {
    vec2 corner = CORNERS[gl_VertexIndex];
    // Glyphs and covers sample a texture across the rectangle.
    bool glyph = a_params.w > 0.5 && a_params.w < 1.5;
    bool cover = a_params.w > 7.5 && a_params.w < 8.5;
    bool textured = glyph || cover;
    // Shapes grow by their glow and one pixel of antialiasing. The glow
    // fades as a Gaussian with sigma = radius / 2: at 1.5 radii (3 sigma)
    // it is gone, so it isn't cut off square.
    float pad = textured ? 0.0 : a_params.z * 1.5 + 1.0;
    vec2 pos = a_rect.xy - pad + corner * (a_rect.zw + 2.0 * pad);

    v_half = a_rect.zw * 0.5;
    v_local = pos - (a_rect.xy + v_half);
    v_uv = textured ? mix(a_uv.xy, a_uv.zw, corner) : a_uv.xy;
    v_fill = a_fill;
    v_edge = a_edge;
    v_glow = a_glow;
    v_params = a_params;
    v_extra = a_uv;
    v_clip = a_clip;

    vec2 ndc = pos / screen.size.xy * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
}
