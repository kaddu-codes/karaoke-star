// What the visualiser's shaders share: the music's numbers, in the order of
// `uniforms` in src/visualiser.rs. SDL GPU, SPIR-V: fragment samplers live in
// set 2, uniforms in set 3.

const int WAVE = 256;
const int BANDS = 48;
const int BURSTS = 4;
const int SPARKS = 24;

layout(set = 3, binding = 0) uniform Music {
    vec4 now;     // how far it has travelled, width over height, energy, brightness
    vec4 scene;   // the scene, the next one, how far that has faded in
    vec4 parts;   // bass, middle and treble, 0 to 1
    vec4 hits;    // kick, snare and hi-hat: 1 as one lands, then fading
    vec4 colors[3];
    vec4 ground;
    vec4 bursts[BURSTS]; // fireworks: where, age (0 to 1), a random number
    vec4 sparks[SPARKS]; // where, how bright, colour
    vec4 wave[WAVE / 4];
    vec4 bands[BANDS / 4];
    vec4 peaks[BANDS / 4];
} m;

const float PI = 3.14159265;

// The numbers of the scenes.
const int SMOKE = 0;
const int ORBITS = 1;
const int BARS = 2;
const int AURORA = 3;
const int TUNNEL = 4;
const int FIREWORKS = 5;
const int FLOWER = 6;
const int SPIRAL = 7;

// How much of a scene is showing.
float share(int which) {
    float share = 0.0;
    if (int(m.scene.x) == which) share += 1.0 - m.scene.z;
    if (int(m.scene.y) == which) share += m.scene.z;
    return share;
}

// The waveform at x from 0 to 1, between its points.
float wave_at(float x) {
    float at = clamp(x, 0.0, 1.0) * float(WAVE - 1);
    int i = int(at);
    int j = min(i + 1, WAVE - 1);
    return mix(m.wave[i / 4][i % 4], m.wave[j / 4][j % 4], fract(at));
}

// The bars' heights as a smooth line, at x from 0 to 1.
float band_near(float x) {
    float at = clamp(x, 0.0, 1.0) * float(BANDS - 1);
    int i = int(at);
    int j = min(i + 1, BANDS - 1);
    return mix(m.bands[i / 4][i % 4], m.bands[j / 4][j % 4], fract(at));
}

// The theme's three colours, one flowing into the next and round again.
vec3 palette(float x) {
    float at = fract(x) * 3.0;
    int i = int(at) % 3;
    return mix(m.colors[i].rgb, m.colors[(i + 1) % 3].rgb, smoothstep(0.0, 1.0, fract(at)));
}

// Where the bars stand, in the window's own units (y down, 0 to 1).
const float BARS_FLOOR = 0.80;
const float BARS_HEIGHT = 0.58;
const float BARS_MARGIN = 0.06;

// The bar at `uv`: its number, or -1 beside or between them.
int bar_at(vec2 uv) {
    float at = (uv.x - BARS_MARGIN) / (1.0 - 2.0 * BARS_MARGIN) * float(BANDS);
    if (at < 0.0 || at >= float(BANDS) || fract(at) > 0.78) return -1;
    return int(at);
}
