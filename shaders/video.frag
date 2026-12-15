// A video frame from three planes: Y at full size, U and V at half size.
// SDL GPU, SPIR-V: fragment samplers live in set 2, uniforms in set 3.
#version 450

layout(location = 0) in vec2 v_uv;

layout(set = 2, binding = 0) uniform sampler2D plane_y;
layout(set = 2, binding = 1) uniform sampler2D plane_u;
layout(set = 2, binding = 2) uniform sampler2D plane_v;

// rgb = row . (y, u, v) + bias, from the video's colour matrix and range
// (src/media/color.rs).
layout(set = 3, binding = 0) uniform ToRgb {
    vec4 red;
    vec4 green;
    vec4 blue;
} m;

layout(location = 0) out vec4 out_color;

void main() {
    vec3 yuv = vec3(
        texture(plane_y, v_uv).r,
        texture(plane_u, v_uv).r,
        texture(plane_v, v_uv).r
    );
    vec3 rgb = vec3(
        dot(m.red.xyz, yuv) + m.red.w,
        dot(m.green.xyz, yuv) + m.green.w,
        dot(m.blue.xyz, yuv) + m.blue.w
    );
    out_color = vec4(clamp(rgb, 0.0, 1.0), 1.0);
}
