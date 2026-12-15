// The background: one quad over the whole window, showing the part of the
// picture given by `crop`. SDL GPU, SPIR-V: vertex uniforms live in set 1.
#version 450

layout(set = 1, binding = 0) uniform Crop {
    vec4 crop; // u0, v0, u1, v1 of the picture to show
} u;

layout(location = 0) out vec2 v_uv;

const vec2 CORNERS[6] = vec2[](
    vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
    vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)
);

void main() {
    vec2 corner = CORNERS[gl_VertexIndex];
    v_uv = mix(u.crop.xy, u.crop.zw, corner);
    vec2 ndc = corner * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
}
