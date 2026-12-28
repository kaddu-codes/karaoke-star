// The visualiser on the screen: its light on the theme's ground, and the
// bars, drawn sharp at the window's own size.
#version 450
#extension GL_GOOGLE_include_directive : require
#include "visualiser.glsl"

layout(location = 0) in vec2 v_uv;
layout(set = 2, binding = 0) uniform sampler2D picture;
layout(location = 0) out vec4 out_color;

void main() {
    // A kick pulls the whole picture closer for a moment.
    vec2 uv = (v_uv - 0.5) * (1.0 - 0.045 * m.hits.x) + 0.5;
    vec3 light = texture(picture, uv).rgb;

    float bars = share(BARS);
    int bar = bar_at(v_uv);
    if (bars > 0.0 && bar >= 0) {
        float level = m.bands[bar / 4][bar % 4];
        float peak = m.peaks[bar / 4][bar % 4];
        vec3 color = palette(m.now.x * 0.045 + float(bar) / float(BANDS) * 0.6);
        // Height above the floor; under it a faint mirror image.
        float up = (BARS_FLOOR - v_uv.y) / BARS_HEIGHT;
        float strength = 1.0;
        if (up < 0.0) {
            strength = 0.28 * smoothstep(-0.34, 0.0, up);
            up *= -1.6;
        }
        float soft = fwidth(v_uv.y) / BARS_HEIGHT;
        float body = 1.0 - smoothstep(level - soft, level + soft, up);
        light += color * body * (0.30 + 0.60 * up + 0.25 * m.hits.x) * strength * bars;
        float cap = 1.0 - smoothstep(0.004, 0.004 + soft, abs(up - peak - 0.012));
        light += mix(color, vec3(1.0), 0.4) * cap * step(0.01, peak) * strength * bars;
    }

    // Calmer at the bottom, where the lyrics are.
    light *= 1.0 - 0.6 * smoothstep(0.66, 0.80, v_uv.y);
    // Bright light levels off instead of clipping.
    light = 1.0 - exp(-light * 1.5 * m.now.w);
    float edge = length(v_uv - 0.5);
    vec3 color = m.ground.rgb * (1.0 - 0.5 * edge) + light * (1.0 - 0.45 * edge * edge);
    // A little noise hides the steps in dark gradients.
    float noise = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453);
    out_color = vec4(clamp(color + (noise - 0.5) / 255.0, 0.0, 1.0), 1.0);
}
