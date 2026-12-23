// Compact frosted-glass blur with subtle specular rim and chromatic edge tint.

struct GlassUniforms {
    rect_size: vec2<f32>,
    corner_radius: f32,
    blur_radius: f32,
    tint_color: vec4<f32>,
    specular_alpha: f32,
    chromatic_offset: f32,
    _pad: vec2<f32>,
}

@group(0) @binding(0) var<uniform> u: GlassUniforms;
@group(0) @binding(1) var bg_tex: texture_2d<f32>;
@group(0) @binding(2) var bg_samp: sampler;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var positions = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let pos = positions[idx];
    var out: VsOut;
    out.clip_pos = vec4<f32>(pos, 0.0, 1.0);
    out.uv = vec2<f32>(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return out;
}

fn sd_rounded_box(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let r = min(radius, min(half_size.x, half_size.y));
    let q = abs(p) - (half_size - vec2<f32>(r, r));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let size = max(u.rect_size, vec2<f32>(1.0, 1.0));
    let texel = 1.0 / size;
    let step = texel * max(u.blur_radius, 0.0);

    // 9-tap frosted glass kernel
    var blur = textureSample(bg_tex, bg_samp, in.uv) * 0.24;
    blur += textureSample(bg_tex, bg_samp, in.uv + vec2<f32>( step.x,  0.0)) * 0.12;
    blur += textureSample(bg_tex, bg_samp, in.uv + vec2<f32>(-step.x,  0.0)) * 0.12;
    blur += textureSample(bg_tex, bg_samp, in.uv + vec2<f32>( 0.0,  step.y)) * 0.12;
    blur += textureSample(bg_tex, bg_samp, in.uv + vec2<f32>( 0.0, -step.y)) * 0.12;
    blur += textureSample(bg_tex, bg_samp, in.uv + vec2<f32>( step.x,  step.y)) * 0.07;
    blur += textureSample(bg_tex, bg_samp, in.uv + vec2<f32>(-step.x,  step.y)) * 0.07;
    blur += textureSample(bg_tex, bg_samp, in.uv + vec2<f32>( step.x, -step.y)) * 0.07;
    blur += textureSample(bg_tex, bg_samp, in.uv + vec2<f32>(-step.x, -step.y)) * 0.07;

    let half_size = size * 0.5;
    let local_pos = (in.uv - vec2<f32>(0.5, 0.5)) * size;
    let dist = sd_rounded_box(local_pos, half_size, u.corner_radius);

    // Subtle chromatic edge dispersion along the glass rim
    let edge_band = 1.0 - smoothstep(0.0, 6.0, abs(dist));
    let chroma = texel * u.chromatic_offset * edge_band;
    let r_edge = textureSample(bg_tex, bg_samp, in.uv + chroma).r;
    let b_edge = textureSample(bg_tex, bg_samp, in.uv - chroma).b;
    let refracted = vec3<f32>(
        mix(blur.r, r_edge, 0.35 * edge_band),
        blur.g,
        mix(blur.b, b_edge, 0.35 * edge_band),
    );

    // Dark Liquid-Glass tint composite
    let tinted = mix(refracted, u.tint_color.rgb, u.tint_color.a);

    // Specular rim weighted toward the top edge
    let rim = (1.0 - smoothstep(0.0, 1.5, abs(dist + 0.75))) * clamp(1.15 - in.uv.y, 0.15, 1.0);
    let final_rgb = tinted + vec3<f32>(rim * u.specular_alpha);

    let shape_alpha = 1.0 - smoothstep(-0.75, 0.75, dist);
    return vec4<f32>(final_rgb * shape_alpha, shape_alpha);
}
