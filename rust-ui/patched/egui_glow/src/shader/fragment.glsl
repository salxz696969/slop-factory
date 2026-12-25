#ifdef GL_ES
    // To avoid weird distortion issues when rendering text etc, we want highp if possible.
    // But apparently some devices don't support it, so we have to check first.
    #if defined(GL_FRAGMENT_PRECISION_HIGH) && GL_FRAGMENT_PRECISION_HIGH == 1
        precision highp float;
    #else
        precision mediump float;
    #endif
#endif

uniform sampler2D u_sampler;

#if NEW_SHADER_INTERFACE
    in vec4 v_rgba_in_gamma;
    in vec2 v_tc;
#if LCD
    layout(location = 0, index = 0) out vec4 f_color;
    // How much each color covers what is below it.
    layout(location = 0, index = 1) out vec4 f_cover;
#else
    out vec4 f_color;
#endif
    // a dirty hack applied to support webGL2
    #define gl_FragColor f_color
    #define texture2D texture
#else
    varying vec4 v_rgba_in_gamma;
    varying vec2 v_tc;
#endif

// -----------------------------------------------
// Adapted from
// https://www.shadertoy.com/view/llVGzG
// Originally presented in:
// Jimenez 2014, "Next Generation Post-Processing in Call of Duty"
//
// A good overview can be found in
// https://blog.demofox.org/2022/01/01/interleaved-gradient-noise-a-different-kind-of-low-discrepancy-sequence/
// via https://github.com/rerun-io/rerun/
float interleaved_gradient_noise(vec2 n) {
    float f = 0.06711056 * n.x + 0.00583715 * n.y;
    return fract(52.9829189 * fract(f));
}

vec3 dither_interleaved(vec3 rgb, float levels) {
    float noise = interleaved_gradient_noise(gl_FragCoord.xy);
    // scale down the noise slightly to ensure flat colors aren't getting dithered
    noise = (noise - 0.5) * 0.95;
    return rgb + noise / (levels - 1.0);
}

#if LCD
// Coverage as Skia draws it (SkMaskGamma.cpp), so that light and dark letters look as strong. The two numbers come
// from a comparison with Chrome on Windows.
vec3 corrected(vec3 cover, vec3 light) {
    const float GAMMA = 2.2;
    const float CONTRAST = 1.0;
    vec3 below = 1.0 - light;
    vec3 linear = pow(light, vec3(GAMMA));
    vec3 linear_below = pow(below, vec3(GAMMA));
    cover += (1.0 - cover) * CONTRAST * linear_below * cover;
    vec3 mixed = pow(mix(linear_below, linear, cover), vec3(1.0 / GAMMA));
    vec3 apart = light - below;
    vec3 far = step(vec3(1.0 / 256.0), abs(apart));
    return clamp(mix(cover, (mixed - below) / mix(vec3(1.0), apart, far), far), 0.0, 1.0);
}
#endif

void main() {
    vec4 texture_in_gamma = texture2D(u_sampler, v_tc);

    // We multiply the colors in gamma space, because that's the only way to get text to look right.
    vec4 frag_color_gamma = v_rgba_in_gamma * texture_in_gamma;

#if LCD
    f_cover = vec4(frag_color_gamma.a);
    // Only the letters of ClearType have a color and an alpha of 0, see `epaint::lcd`.
    if (texture_in_gamma.a == 0.0 && v_rgba_in_gamma.a > 0.0) {
        vec3 light = clamp(v_rgba_in_gamma.rgb / v_rgba_in_gamma.a, 0.0, 1.0);
        vec3 cover = corrected(texture_in_gamma.rgb, light);
        f_cover = vec4(cover * v_rgba_in_gamma.a, 1.0);
        frag_color_gamma = vec4(v_rgba_in_gamma.rgb * cover, v_rgba_in_gamma.a * max(cover.r, max(cover.g, cover.b)));
    }
#endif

    // Dither the float color down to eight bits to reduce banding.
    // This step is optional for egui backends.
#if DITHERING
    frag_color_gamma.rgb = dither_interleaved(frag_color_gamma.rgb, 256.);
#endif
    gl_FragColor = frag_color_gamma;
}
