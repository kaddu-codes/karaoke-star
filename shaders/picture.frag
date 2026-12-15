// A background picture, drawn opaque. SDL GPU, SPIR-V: fragment samplers
// live in set 2.
#version 450

layout(location = 0) in vec2 v_uv;

layout(set = 2, binding = 0) uniform sampler2D picture;

layout(location = 0) out vec4 out_color;

void main() {
    out_color = vec4(texture(picture, v_uv).rgb, 1.0);
}
