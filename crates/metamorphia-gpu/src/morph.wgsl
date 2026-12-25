// The same steps as metamorphia-core's `render`, which is the reference.
// OUTPUT_FORMAT and OUTPUT_ENCODING are filled in by lib.rs.

struct Params {
    size: vec2u,
    columns: u32,
    rows: u32,
    step: f32,
    blend: f32,
    bicubic: u32,
    transparent_outside: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var image_a: texture_2d<f32>;
@group(0) @binding(2) var image_b: texture_2d<f32>;
@group(0) @binding(3) var<storage, read> nodes_a: array<vec2f>;
@group(0) @binding(4) var<storage, read> nodes_b: array<vec2f>;
@group(0) @binding(5) var output: texture_storage_2d<OUTPUT_FORMAT, write>;

fn fetch(image: texture_2d<f32>, p: vec2i) -> vec4f {
    let size = vec2i(textureDimensions(image));
    let inside = all(p >= vec2i(0)) && all(p < size);
    if !inside && params.transparent_outside != 0u {
        return vec4f(0.0);
    }
    return textureLoad(image, clamp(p, vec2i(0), size - 1), 0);
}

fn catmull_rom(t: f32) -> vec4f {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4f(
        -0.5 * t3 + t2 - 0.5 * t,
        1.5 * t3 - 2.5 * t2 + 1.0,
        -1.5 * t3 + 2.0 * t2 + 0.5 * t,
        0.5 * t3 - 0.5 * t2,
    );
}

// Within the range of the four pixels, like the CPU.
fn cubic(p: array<vec4f, 4>, w: vec4f) -> vec4f {
    let sum = p[0] * w.x + p[1] * w.y + p[2] * w.z + p[3] * w.w;
    let lo = min(min(p[0], p[1]), min(p[2], p[3]));
    let hi = max(max(p[0], p[1]), max(p[2], p[3]));
    return clamp(sum, lo, hi);
}

fn sample(image: texture_2d<f32>, position: vec2f) -> vec4f {
    var q = position - 0.5;
    // Positions are 32-bit here, so round-off is larger than on the CPU.
    let near = round(q);
    q = select(q, near, abs(q - near) < vec2f(1e-3));
    // Far outside, only the edge matters; the limit keeps the conversion to integers defined.
    let base = clamp(floor(q), vec2f(-1e6), vec2f(1e6));
    let f = clamp(q - base, vec2f(0.0), vec2f(1.0));
    let p = vec2i(base);
    if params.bicubic == 0u {
        let top = mix(fetch(image, p), fetch(image, p + vec2i(1, 0)), f.x);
        let bottom = mix(fetch(image, p + vec2i(0, 1)), fetch(image, p + vec2i(1, 1)), f.x);
        return mix(top, bottom, f.y);
    }
    let wx = catmull_rom(f.x);
    let wy = catmull_rom(f.y);
    var lines: array<vec4f, 4>;
    for (var j = 0; j < 4; j++) {
        var line: array<vec4f, 4>;
        for (var i = 0; i < 4; i++) {
            line[i] = fetch(image, p + vec2i(i - 1, j - 1));
        }
        lines[j] = cubic(line, wx);
    }
    return cubic(lines, wy);
}

fn srgb(v: vec3f) -> vec3f {
    let c = clamp(v, vec3f(0.0), vec3f(1.0));
    return select(1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3f(0.0031308));
}

// For the screen: sRGB, premultiplied after encoding, as egui expects.
fn encode_screen(c: vec4f) -> vec4f {
    let a = clamp(c.a, 0.0, 1.0);
    if a <= 0.0 {
        return vec4f(0.0);
    }
    return vec4f(srgb(c.rgb / a) * a, a);
}

fn encode_linear(c: vec4f) -> vec4f {
    return c;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= params.size) {
        return;
    }
    let g = (vec2f(id.xy) + 0.5) / params.step;
    let cell = min(vec2u(g), vec2u(params.columns, params.rows) - 2u);
    let f = g - vec2f(cell);
    let k = cell.y * params.columns + cell.x;
    let below = k + params.columns;

    var colour = vec4f(0.0);
    if params.blend < 1.0 {
        let p = mix(mix(nodes_a[k], nodes_a[k + 1u], f.x), mix(nodes_a[below], nodes_a[below + 1u], f.x), f.y);
        colour = sample(image_a, p);
    }
    if params.blend > 0.0 {
        let p = mix(mix(nodes_b[k], nodes_b[k + 1u], f.x), mix(nodes_b[below], nodes_b[below + 1u], f.x), f.y);
        colour = colour * (1.0 - params.blend) + sample(image_b, p) * params.blend;
    }
    textureStore(output, vec2i(id.xy), OUTPUT_ENCODING(colour));
}
