// Modified from Zed's GPUI by r1nzai: see CHANGES.md.
cbuffer GlobalParams: register(b0) {
    float2 global_viewport_size;
    float text_contrast;
    float text_gamma;
    uint is_bgr;
    float depth_scale;
    uint2 global_pad;
};

cbuffer BatchParams: register(b1) {
    uint batch_start_index;
    uint3 batch_pad;
};

Texture2D<float4> t_sprite: register(t0);
SamplerState s_sprite: register(s0);

struct SubpixelSpriteFragmentOutput {
    float4 foreground : SV_Target0;
    float4 alpha : SV_Target1;
};

struct Bounds {
    float2 origin;
    float2 size;
};

struct Corners {
    float top_left;
    float top_right;
    float bottom_right;
    float bottom_left;
};

struct Edges {
    float top;
    float right;
    float bottom;
    float left;
};

struct Hsla {
    float h;
    float s;
    float l;
    float a;
};

struct LinearColorStop {
    Hsla color;
    float percentage;
};

struct RadialGeometry {
    float center_x_fraction;
    float center_y_fraction;
    float center_x;
    float center_y;
    float radius_x;
    float radius_y;
    // The extent (0 for the radii, else 1 closest-side, 2 closest-corner, 3 farthest-side,
    // 4 farthest-corner), plus 8 for a circle.
    uint shape;
};

struct Background {
    // 0u is Solid
    // 1u is LinearGradient
    // 2u is PatternSlash
    // 3u is Checkerboard
    // 4u is RadialGradient
    uint tag;
    // 0u is sRGB color
    // 1u is Oklab color
    uint color_space;
    Hsla solid;
    float gradient_angle_or_pattern_height;
    LinearColorStop colors[4];
    RadialGeometry radial;
};

struct PreparedBackground {
    nointerpolation float4 color0: COLOR1;
    nointerpolation float4 color1: COLOR2;
    nointerpolation float4 color2: COLOR3;
    nointerpolation float4 color3: COLOR4;
    nointerpolation uint tag: TEXCOORD2;
};

struct AtlasTextureId {
    uint index;
    uint kind;
};

struct AtlasBounds {
    int2 origin;
    int2 size;
};

struct AtlasTile {
    AtlasTextureId texture_id;
    uint tile_id;
    uint padding;
    AtlasBounds bounds;
};

struct TransformationMatrix {
    float2x2 rotation_scale;
    float2 translation;
};

static const float M_PI_F = 3.141592653f;
static const float3 GRAYSCALE_FACTORS = float3(0.2126f, 0.7152f, 0.0722f);

static const uint SIMPLE_PRIMITIVE_FLAG = 1u << 31;

float4 to_device_position_impl(float2 position) {
    float2 device_position = position / global_viewport_size * float2(2.0, -2.0) + float2(-1.0, 1.0);
    return float4(device_position, 0., 1.);
}

float4 to_device_position(float2 unit_vertex, Bounds bounds) {
    float2 position = unit_vertex * bounds.size + bounds.origin;
    return to_device_position_impl(position);
}

float quad_depth(uint quad_id) {
    return saturate(float(quad_id + 1u) * depth_scale);
}

static const float4 CULLED_POSITION = float4(0.0, 0.0, 0.0, 1.0);

float4 distance_from_clip_rect_impl(float2 position, Bounds clip_bounds) {
    float2 tl = position - clip_bounds.origin;
    float2 br = clip_bounds.origin + clip_bounds.size - position;
    return float4(tl.x, br.x, tl.y, br.y);
}

float4 distance_from_clip_rect_transformed(float2 unit_vertex, Bounds bounds, Bounds clip_bounds, TransformationMatrix transformation) {
    float2 position = unit_vertex * bounds.size + bounds.origin;
    float2 transformed = mul(position, transformation.rotation_scale) + transformation.translation;
    return distance_from_clip_rect_impl(transformed, clip_bounds);
}

struct ClippedVertex {
    float2 position;
    // The corner as a fraction of the original bounds.
    float2 unit_vertex;
};

ClippedVertex clip_to_mask(float2 unit_vertex, Bounds bounds, Bounds mask) {
    float2 origin = max(bounds.origin, mask.origin);
    float2 corner = min(bounds.origin + bounds.size, mask.origin + mask.size);
    float2 size = max(corner - origin, float2(0.0, 0.0));

    ClippedVertex result;
    result.position = origin + unit_vertex * size;
    result.unit_vertex = (result.position - bounds.origin) / bounds.size;
    return result;
}

// Convert linear RGB to sRGB
float3 linear_to_srgb(float3 color) {
    return pow(color, float3(1.0 / 2.2, 1.0 / 2.2, 1.0 / 2.2));
}

// Convert sRGB to linear RGB
float3 srgb_to_linear(float3 color) {
    return pow(color, float3(2.2, 2.2, 2.2));
}

/// Hsla to sRGB conversion.
float4 hsla_to_rgba(Hsla hsla) {
    float h = hsla.h * 6.0; // Now, it's an angle but scaled in [0, 6) range
    float s = hsla.s;
    float l = hsla.l;
    float a = hsla.a;

    float c = (1.0 - abs(2.0 * l - 1.0)) * s;
    float x = c * (1.0 - abs(fmod(h, 2.0) - 1.0));
    float m = l - c / 2.0;

    float r = 0.0;
    float g = 0.0;
    float b = 0.0;

    if (h >= 0.0 && h < 1.0) {
        r = c;
        g = x;
        b = 0.0;
    } else if (h >= 1.0 && h < 2.0) {
        r = x;
        g = c;
        b = 0.0;
    } else if (h >= 2.0 && h < 3.0) {
        r = 0.0;
        g = c;
        b = x;
    } else if (h >= 3.0 && h < 4.0) {
        r = 0.0;
        g = x;
        b = c;
    } else if (h >= 4.0 && h < 5.0) {
        r = x;
        g = 0.0;
        b = c;
    } else {
        r = c;
        g = 0.0;
        b = x;
    }

    float4 rgba;
    rgba.x = (r + m);
    rgba.y = (g + m);
    rgba.z = (b + m);
    rgba.w = a;
    return rgba;
}

// Converts a sRGB color to the Oklab color space.
// Reference: https://bottosson.github.io/posts/oklab/#converting-from-linear-srgb-to-oklab
float4 srgb_to_oklab(float4 color) {
    // Convert non-linear sRGB to linear sRGB
    color = float4(srgb_to_linear(color.rgb), color.a);

    float l = 0.4122214708 * color.r + 0.5363325363 * color.g + 0.0514459929 * color.b;
    float m = 0.2119034982 * color.r + 0.6806995451 * color.g + 0.1073969566 * color.b;
    float s = 0.0883024619 * color.r + 0.2817188376 * color.g + 0.6299787005 * color.b;

    float l_ = pow(l, 1.0/3.0);
    float m_ = pow(m, 1.0/3.0);
    float s_ = pow(s, 1.0/3.0);

    return float4(
        0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
        color.a
    );
}

// Converts an Oklab color to the sRGB color space.
float4 oklab_to_srgb(float4 color) {
    float l_ = color.r + 0.3963377774 * color.g + 0.2158037573 * color.b;
    float m_ = color.r - 0.1055613458 * color.g - 0.0638541728 * color.b;
    float s_ = color.r - 0.0894841775 * color.g - 1.2914855480 * color.b;

    float l = l_ * l_ * l_;
    float m = m_ * m_ * m_;
    float s = s_ * s_ * s_;

    float3 linear_rgb = float3(
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
    );

    // Convert linear sRGB to non-linear sRGB
    return float4(linear_to_srgb(linear_rgb), color.a);
}

float4 over(float4 below, float4 above) {
    float alpha = above.a + below.a * (1.0 - above.a);
    float3 premultiplied = above.rgb * above.a + below.rgb * below.a * (1.0 - above.a);
    return float4(premultiplied / (alpha == 0.0 ? 1.0 : alpha), alpha);
}

float2 to_tile_position(float2 unit_vertex, AtlasTile tile) {
    float2 atlas_size;
    t_sprite.GetDimensions(atlas_size.x, atlas_size.y);
    return (float2(tile.bounds.origin) + unit_vertex * float2(tile.bounds.size)) / atlas_size;
}

// Selects corner radius based on quadrant.
float pick_corner_radius(float2 center_to_point, Corners corner_radii) {
    if (center_to_point.x < 0.) {
        if (center_to_point.y < 0.) {
            return corner_radii.top_left;
        } else {
            return corner_radii.bottom_left;
        }
    } else {
        if (center_to_point.y < 0.) {
            return corner_radii.top_right;
        } else {
            return corner_radii.bottom_right;
        }
    }
}

float4 to_device_position_transformed(float2 unit_vertex, Bounds bounds,
                                      TransformationMatrix transformation) {
    float2 position = unit_vertex * bounds.size + bounds.origin;
    float2 transformed = mul(position, transformation.rotation_scale) + transformation.translation;
    float2 device_position = transformed / global_viewport_size * float2(2.0, -2.0) + float2(-1.0, 1.0);
    return float4(device_position, 0.0, 1.0);
}

// Implementation of quad signed distance field
float quad_sdf_impl(float2 corner_center_to_point, float corner_radius) {
    if (corner_radius == 0.0) {
        // Fast path for unrounded corners
        return max(corner_center_to_point.x, corner_center_to_point.y);
    } else {
        // Signed distance of the point from a quad that is inset by corner_radius
        // It is negative inside this quad, and positive outside
        float signed_distance_to_inset_quad =
            // 0 inside the inset quad, and positive outside
            length(max(float2(0.0, 0.0), corner_center_to_point)) +
            // 0 outside the inset quad, and negative inside
            min(0.0, max(corner_center_to_point.x, corner_center_to_point.y));

        return signed_distance_to_inset_quad - corner_radius;
    }
}

float quad_sdf(float2 pt, Bounds bounds, Corners corner_radii) {
    float2 half_size = bounds.size / 2.;
    float2 center = bounds.origin + half_size;
    float2 center_to_point = pt - center;
    float corner_radius = pick_corner_radius(center_to_point, corner_radii);
    float2 corner_to_point = abs(center_to_point) - half_size;
    float2 corner_center_to_point = corner_to_point + corner_radius;
    return quad_sdf_impl(corner_center_to_point, corner_radius);
}

PreparedBackground prepare_background(Background background) {
    PreparedBackground output;
    output.tag = background.tag;
    output.color1 = float4(0.0, 0.0, 0.0, 0.0);
    output.color2 = float4(0.0, 0.0, 0.0, 0.0);
    output.color3 = float4(0.0, 0.0, 0.0, 0.0);

    if (background.tag == 1 || background.tag == 4) {
        output.color0 = hsla_to_rgba(background.colors[0].color);
        output.color1 = hsla_to_rgba(background.colors[1].color);
        output.color2 = hsla_to_rgba(background.colors[2].color);
        output.color3 = hsla_to_rgba(background.colors[3].color);
        // Interpolating in Oklab means converting the stops once rather
        // than at every pixel.
        if (background.color_space == 1) {
            output.color0 = srgb_to_oklab(output.color0);
            output.color1 = srgb_to_oklab(output.color1);
            output.color2 = srgb_to_oklab(output.color2);
            output.color3 = srgb_to_oklab(output.color3);
        }
    } else {
        output.color0 = hsla_to_rgba(background.solid);
    }

    return output;
}

// Ordered (Bayer 4x4) dither threshold, remapped to [-1, +1].
float dither_offset(float2 position) {
    uint2 cell = uint2(position) & 3u;
    uint z = cell.x ^ cell.y;
    uint threshold = ((z & 1u) << 3)
        | ((cell.y & 1u) << 2)
        | (z & 2u)
        | ((cell.y & 2u) >> 1);
    return (float(threshold) + 0.5) * (1.0 / 8.0) - 1.0;
}

// Where `position` falls along a gradient: 0 at its start (or center), 1 at its end.
float gradient_position(Background background, Bounds bounds, float2 position) {
    if (background.tag == 1u) {
        float radians = background.gradient_angle_or_pattern_height * (M_PI_F / 180.0);
        float2 direction = float2(sin(radians), -cos(radians));
        // CSS's gradient line: just long enough for its ends to reach the corners.
        float line_length = abs(bounds.size.x * direction.x) + abs(bounds.size.y * direction.y);
        float2 center = bounds.origin + bounds.size * 0.5;
        return line_length > 0.0 ? dot(position - center, direction) / line_length + 0.5 : 0.0;
    }

    RadialGeometry radial = background.radial;
    float2 center = bounds.origin
        + bounds.size * float2(radial.center_x_fraction, radial.center_y_fraction)
        + float2(radial.center_x, radial.center_y);
    float2 radii = float2(radial.radius_x, radial.radius_y);
    uint extent = radial.shape & 7u;
    if (extent != 0u) {
        float2 to_start = abs(center - bounds.origin);
        float2 to_end = abs(bounds.origin + bounds.size - center);
        float2 sides = extent <= 2u ? min(to_start, to_end) : max(to_start, to_end);
        bool to_corner = extent == 2u || extent == 4u;
        if ((radial.shape & 8u) != 0u) {
            float radius = to_corner ? length(sides)
                : extent == 1u ? min(sides.x, sides.y) : max(sides.x, sides.y);
            radii = float2(radius, radius);
        } else {
            // An ellipse through a corner keeps the sides' aspect ratio.
            radii = to_corner ? sides * sqrt(2.0) : sides;
        }
    }
    return length((position - center) / max(radii, float2(1e-6, 1e-6)));
}

float4 premultiply(float4 color) {
    return float4(color.rgb * color.a, color.a);
}

// The color at `t` along the stops, interpolated with premultiplied alpha as CSS does.
float4 gradient_color(PreparedBackground prepared, Background background, float t) {
    float4 stops[4] = { prepared.color0, prepared.color1, prepared.color2, prepared.color3 };
    float4 color = premultiply(stops[0]);
    [unroll]
    for (uint i = 1u; i < 4u; i++) {
        float from = background.colors[i - 1u].percentage;
        float to = background.colors[i].percentage;
        float amount = to > from ? saturate((t - from) / (to - from)) : (t >= to ? 1.0 : 0.0);
        color = lerp(color, premultiply(stops[i]), amount);
    }
    if (color.a > 0.0) {
        color.rgb /= color.a;
    }
    return color;
}

float4 background_color(PreparedBackground prepared, Background background, Bounds bounds,
                        float2 position) {
    float4 color = prepared.color0;
    if (prepared.tag == 0u) {
        return color;
    }

    switch (prepared.tag) {
        case 1:
        case 4: {
            color = gradient_color(prepared, background,
                gradient_position(background, bounds, position));
            if (background.color_space == 1) {
                color = oklab_to_srgb(color);
            }

            // Dither to reduce banding in gradients (especially dark/alpha).
            float dither = dither_offset(position);
            color.rgb += dither * 1.0 / 255.0;
            color.a   += dither * 1.5 / 255.0;
            break;
        }
        case 2: {
            float pattern_height_encoded = background.gradient_angle_or_pattern_height;
            float pattern_width = (pattern_height_encoded / 65535.0) / 255.0;
            float pattern_interval = fmod(pattern_height_encoded, 65535.0) / 255.0;
            float pattern_height = pattern_width + pattern_interval;
            // Only the rotated x coordinate is used, and a row-vector multiply
            // by the rotation reduces it to dot(v, float2(cos a, sin a)).
            float stripe_angle = M_PI_F / 4.0;
            float2 stripe_direction = float2(cos(stripe_angle), sin(stripe_angle));
            float pattern_period = pattern_height * sin(stripe_angle);
            float threshold = pattern_period * (pattern_width / pattern_height) / 2.0;
            float pattern = fmod(dot(position - bounds.origin, stripe_direction), pattern_period);
            float distance = min(pattern, pattern_period - pattern) - threshold;
            color.a *= saturate(0.5 - distance);
            break;
        }
        case 5: {
            // A dot centered in each cell, solid to radius_x and gone by radius_y.
            float cell = background.gradient_angle_or_pattern_height;
            float2 local = position - bounds.origin;
            float2 to_center = local - (floor(local / cell) + 0.5) * cell;
            float inner = background.radial.radius_x;
            float outer = background.radial.radius_y;
            float d = length(to_center);
            color.a *= outer > inner ? 1.0 - saturate((d - inner) / (outer - inner))
                                     : (d < inner ? 1.0 : 0.0);
            break;
        }
        case 3: {
            // checkerboard
            float cell_size = background.gradient_angle_or_pattern_height;
            float2 relative_position = position - bounds.origin;
            float x_index = floor(relative_position.x / cell_size);
            float y_index = floor(relative_position.y / cell_size);
            color.a *= saturate((x_index + y_index) % 2.0);
            break;
        }
    }

    return color;
}

// Returns the dash velocity of a corner given the dash velocity of the two
// sides, by returning the slower velocity (larger dashes).
//
// Since 0 is used for dash velocity when the border width is 0 (instead of
// +inf), this returns the other dash velocity in that case.
//
// An alternative to this might be to appropriately interpolate the dash
// velocity around the corner, but that seems overcomplicated.
float corner_dash_velocity(float dv1, float dv2) {
    if (dv1 == 0.0) {
        return dv2;
    } else if (dv2 == 0.0) {
        return dv1;
    } else {
        return min(dv1, dv2);
    }
}

// Returns alpha used to render antialiased dashes.
// `t` is within the dash when `fmod(t, period) < length`.
float dash_alpha(
    float t, float period, float length, float dash_velocity,
    float antialias_threshold
) {
    float half_period = period / 2.0;
    float half_length = length / 2.0;
    // Value in [-half_period, half_period]
    // The dash is in [-half_length, half_length]
    float centered = fmod(t + half_period - half_length, period) - half_period;
    // Signed distance for the dash, negative values are inside the dash
    float signed_distance = abs(centered) - half_length;
    // Antialiased alpha based on the signed distance
    return saturate(antialias_threshold - signed_distance / dash_velocity);
}

// This approximates distance to the nearest point to a quarter ellipse in a way
// that is sufficient for anti-aliasing when the ellipse is not very eccentric.
// The components of `point` are expected to be positive.
//
// Negative on the outside and positive on the inside.
float quarter_ellipse_sdf(float2 pt, float2 radii) {
    // Scale the space to treat the ellipse like a unit circle
    float2 circle_vec = pt / radii;
    float unit_circle_sdf = length(circle_vec) - 1.0;
    // Approximate up-scaling of the length by using the average of the radii.
    //
    // TODO: A better solution would be to use the gradient of the implicit
    // function for an ellipse to approximate a scaling factor.
    return unit_circle_sdf * (radii.x + radii.y) * -0.5;
}

/*
**
**              Quads
**
*/

struct Quad {
    uint order;
    uint border_style;
    Bounds bounds;
    Bounds content_mask;
    Background background;
    Hsla border_color;
    Corners corner_radii;
    Edges border_widths;
    // 0u under the border and inside it; 1u only under the border, over its color.
    uint background_clip;
    uint pad0;
    uint pad1;
    uint pad2;
};

bool has_rounded_corners(Corners corner_radii) {
    return corner_radii.top_left != 0.0
        || corner_radii.top_right != 0.0
        || corner_radii.bottom_right != 0.0
        || corner_radii.bottom_left != 0.0;
}

bool has_border(Edges border_widths) {
    return border_widths.top != 0.0
        || border_widths.right != 0.0
        || border_widths.bottom != 0.0
        || border_widths.left != 0.0;
}

bool is_shaped(Quad quad) {
    return has_rounded_corners(quad.corner_radii) || has_border(quad.border_widths);
}

struct QuadFragmentInput {
    nointerpolation uint quad_id: TEXCOORD0;
    float4 position: SV_Position;
    nointerpolation float4 border_color: COLOR0;
    PreparedBackground background;
};

// Opaque rectangles are drawn by the opaque pass instead of the quad pass.
bool is_opaque_rectangle(Quad quad) {
    return quad.background.tag == 0u
        && quad.background.solid.a >= 1.0
        && !has_rounded_corners(quad.corner_radii)
        && !has_border(quad.border_widths)
        && quad.background_clip == 0u;
}

StructuredBuffer<Quad> quads: register(t1);

QuadFragmentInput quad_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    uint quad_id = batch_start_index + instance_id;
    Quad quad = quads[quad_id];

    if (is_opaque_rectangle(quad)) {
        QuadFragmentInput culled = (QuadFragmentInput)0;
        culled.position = CULLED_POSITION;
        return culled;
    }

    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    ClippedVertex vertex = clip_to_mask(unit_vertex, quad.bounds, quad.content_mask);
    float4 device_position = to_device_position_impl(vertex.position);

    float4 border_color = hsla_to_rgba(quad.border_color);

    QuadFragmentInput output;
    output.position = device_position;
    output.position.z = quad_depth(quad_id);
    output.border_color = border_color;
    bool simple = !is_shaped(quad) && quad.background.tag == 0u && quad.background_clip == 0u;
    output.quad_id = quad_id | (simple ? SIMPLE_PRIMITIVE_FLAG : 0u);
    output.background = prepare_background(quad.background);
    return output;
}

float4 quad_fragment(QuadFragmentInput input): SV_Target {
    if ((input.quad_id & SIMPLE_PRIMITIVE_FLAG) != 0u) {
        return input.background.color0;
    }

    Quad quad = quads[input.quad_id];
    // As in CSS, a background is laid out on the padding box and repeats under the border;
    // a light in the border area is laid out on the border box.
    Bounds area = quad.bounds;
    area.origin += float2(quad.border_widths.left, quad.border_widths.top);
    area.size -= float2(quad.border_widths.left + quad.border_widths.right,
                        quad.border_widths.top + quad.border_widths.bottom);
    float2 background_position = input.position.xy;
    if (quad.background_clip != 1u && area.size.x > 0.0 && area.size.y > 0.0) {
        float2 offset = background_position - area.origin;
        background_position = area.origin + offset - area.size * floor(offset / area.size);
    } else {
        area = quad.bounds;
    }
    float4 background =
        background_color(input.background, quad.background, area, background_position);
    bool unrounded = !has_rounded_corners(quad.corner_radii);

    float2 size = quad.bounds.size;
    float2 half_size = size / 2.;
    float2 the_point = input.position.xy - quad.bounds.origin;
    float2 center_to_point = the_point - half_size;

    // Signed distance field threshold for inclusion of pixels. 0.5 is the
    // minimum distance between the center of the pixel and the edge.
    const float antialias_threshold = 0.5;

    // Radius of the nearest corner
    float corner_radius = pick_corner_radius(center_to_point, quad.corner_radii);

    float2 border = float2(
        center_to_point.x < 0.0 ? quad.border_widths.left : quad.border_widths.right,
        center_to_point.y < 0.0 ? quad.border_widths.top : quad.border_widths.bottom
    );

    // 0-width borders are reduced so that `inner_sdf >= antialias_threshold`.
    // The purpose of this is to not draw antialiasing pixels in this case.
    float2 reduced_border = float2(
        border.x == 0.0 ? -antialias_threshold : border.x,
        border.y == 0.0 ? -antialias_threshold : border.y
    );

    // Vector from the corner of the quad bounds to the point, after mirroring
    // the point into the bottom right quadrant. Both components are <= 0.
    float2 corner_to_point = abs(center_to_point) - half_size;

    // Vector from the point to the center of the rounded corner's circle, also
    // mirrored into bottom right quadrant.
    float2 corner_center_to_point = corner_to_point + corner_radius;

    // Whether the nearest point on the border is rounded
    bool is_near_rounded_corner =
        corner_center_to_point.x >= 0.0 &&
        corner_center_to_point.y >= 0.0;

    // Vector from straight border inner corner to point.
    //
    // 0-width borders are turned into width -1 so that inner_sdf is > 1.0 near
    // the border. Without this, antialiasing pixels would be drawn.
    float2 straight_border_inner_corner_to_point = corner_to_point + reduced_border;

    // Whether the point is beyond the inner edge of the straight border
    bool is_beyond_inner_straight_border =
        straight_border_inner_corner_to_point.x > 0.0 ||
        straight_border_inner_corner_to_point.y > 0.0;

    // Whether the point is far enough inside the quad, such that the pixels are
    // not affected by the straight border.
    bool is_within_inner_straight_border =
        straight_border_inner_corner_to_point.x < -antialias_threshold &&
        straight_border_inner_corner_to_point.y < -antialias_threshold;

    // Fast path for points that must be part of the background
    if (is_within_inner_straight_border && !is_near_rounded_corner) {
        return quad.background_clip == 1u ? float4(0.0, 0.0, 0.0, 0.0) : background;
    }

    // Signed distance of the point to the outside edge of the quad's border
    float outer_sdf = quad_sdf_impl(corner_center_to_point, corner_radius);

    // Approximate signed distance of the point to the inside edge of the quad's
    // border. It is negative outside this edge (within the border), and
    // positive inside.
    //
    // This is not always an accurate signed distance:
    // * The rounded portions with varying border width use an approximation of
    //   nearest-point-on-ellipse.
    // * When it is quickly known to be outside the edge, -1.0 is used.
    float inner_sdf = 0.0;
    if (corner_center_to_point.x <= 0.0 || corner_center_to_point.y <= 0.0) {
        // Fast paths for straight borders
        inner_sdf = -max(straight_border_inner_corner_to_point.x,
                        straight_border_inner_corner_to_point.y);
    } else if (is_beyond_inner_straight_border) {
        // Fast path for points that must be outside the inner edge
        inner_sdf = -1.0;
    } else if (reduced_border.x == reduced_border.y) {
        // Fast path for circular inner edge.
        inner_sdf = -(outer_sdf + reduced_border.x);
    } else {
        float2 ellipse_radii = max(float2(0.0, 0.0), float2(corner_radius, corner_radius) - reduced_border);
        inner_sdf = quarter_ellipse_sdf(corner_center_to_point, ellipse_radii);
    }

    // Negative when inside the border
    float border_sdf = max(inner_sdf, outer_sdf);

    float4 color = background;
    if (quad.background_clip == 1u) {
        color.a = 0.0;
    }
    if (border_sdf < antialias_threshold) {
        float4 border_color = input.border_color;
        // Dashed border logic when border_style == 1
        if (quad.border_style == 1) {
            // Position along the perimeter in "dash space", where each dash
            // period has length 1
            float t = 0.0;

            // Total number of dash periods, so that the dash spacing can be
            // adjusted to evenly divide it
            float max_t = 0.0;

            // Border width is proportional to dash size. This is the behavior
            // used by browsers, but also avoids dashes from different segments
            // overlapping when dash size is smaller than the border width.
            //
            // Dash pattern: (2 * border width) dash, (1 * border width) gap, and
            // for borders thinner than 3px, (3 * border width) and (2 * border width).
            const bool thin_dashes = max(max(quad.border_widths.top, quad.border_widths.right), max(quad.border_widths.bottom, quad.border_widths.left)) < 3.0;
            const float dash_length_per_width = thin_dashes ? 3.0 : 2.0;
            const float dash_gap_per_width = thin_dashes ? 2.0 : 1.0;
            const float dash_period_per_width = dash_length_per_width + dash_gap_per_width;

            // Since the dash size is determined by border width, the density of
            // dashes varies. Multiplying a pixel distance by this returns a
            // position in dash space - it has units (dash period / pixels). So
            // a dash velocity of (1 / 10) is 1 dash every 10 pixels.
            float dash_velocity = 0.0;

            // Dividing this by the border width gives the dash velocity
            const float dv_numerator = 1.0 / dash_period_per_width;

            if (unrounded) {
                // When corners aren't rounded, the dashes are separately laid
                // out on each straight line, rather than around the whole
                // perimeter. This way each line starts and ends with a dash.
                bool is_horizontal = corner_center_to_point.x < corner_center_to_point.y;
                // Choosing the right border width for dashed borders.
                // TODO: A better solution exists taking a look at the whole file.
                // this does not fix single dashed borders at the corners
                float2 dashed_border = float2(
                    max(quad.border_widths.bottom, quad.border_widths.top),
                    max(quad.border_widths.right, quad.border_widths.left)
                );
                float border_width = is_horizontal ? dashed_border.x : dashed_border.y;
                dash_velocity = dv_numerator / border_width;
                t = is_horizontal ? the_point.x : the_point.y;
                t *= dash_velocity;
                max_t = is_horizontal ? size.x : size.y;
                max_t *= dash_velocity;
            } else {
                // When corners are rounded, the dashes are laid out clockwise
                // around the whole perimeter.

                float r_tr = quad.corner_radii.top_right;
                float r_br = quad.corner_radii.bottom_right;
                float r_bl = quad.corner_radii.bottom_left;
                float r_tl = quad.corner_radii.top_left;

                float w_t = quad.border_widths.top;
                float w_r = quad.border_widths.right;
                float w_b = quad.border_widths.bottom;
                float w_l = quad.border_widths.left;

                // Straight side dash velocities
                float dv_t = w_t <= 0.0 ? 0.0 : dv_numerator / w_t;
                float dv_r = w_r <= 0.0 ? 0.0 : dv_numerator / w_r;
                float dv_b = w_b <= 0.0 ? 0.0 : dv_numerator / w_b;
                float dv_l = w_l <= 0.0 ? 0.0 : dv_numerator / w_l;

                // Straight side lengths in dash space
                float s_t = (size.x - r_tl - r_tr) * dv_t;
                float s_r = (size.y - r_tr - r_br) * dv_r;
                float s_b = (size.x - r_br - r_bl) * dv_b;
                float s_l = (size.y - r_bl - r_tl) * dv_l;

                float corner_dash_velocity_tr = corner_dash_velocity(dv_t, dv_r);
                float corner_dash_velocity_br = corner_dash_velocity(dv_b, dv_r);
                float corner_dash_velocity_bl = corner_dash_velocity(dv_b, dv_l);
                float corner_dash_velocity_tl = corner_dash_velocity(dv_t, dv_l);

                // Corner lengths in dash space
                float c_tr = r_tr * (M_PI_F / 2.0) * corner_dash_velocity_tr;
                float c_br = r_br * (M_PI_F / 2.0) * corner_dash_velocity_br;
                float c_bl = r_bl * (M_PI_F / 2.0) * corner_dash_velocity_bl;
                float c_tl = r_tl * (M_PI_F / 2.0) * corner_dash_velocity_tl;

                // Cumulative dash space upto each segment
                float upto_tr = s_t;
                float upto_r = upto_tr + c_tr;
                float upto_br = upto_r + s_r;
                float upto_b = upto_br + c_br;
                float upto_bl = upto_b + s_b;
                float upto_l = upto_bl + c_bl;
                float upto_tl = upto_l + s_l;
                max_t = upto_tl + c_tl;

                if (is_near_rounded_corner) {
                    float radians = atan2(corner_center_to_point.y, corner_center_to_point.x);
                    float corner_t = radians * corner_radius;

                    if (center_to_point.x >= 0.0) {
                        if (center_to_point.y < 0.0) {
                            dash_velocity = corner_dash_velocity_tr;
                            // Subtracted because radians is pi/2 to 0 when
                            // going clockwise around the top right corner,
                            // since the y axis has been flipped
                            t = upto_r - corner_t * dash_velocity;
                        } else {
                            dash_velocity = corner_dash_velocity_br;
                            // Added because radians is 0 to pi/2 when going
                            // clockwise around the bottom-right corner
                            t = upto_br + corner_t * dash_velocity;
                        }
                    } else {
                        if (center_to_point.y >= 0.0) {
                            dash_velocity = corner_dash_velocity_bl;
                            // Subtracted because radians is pi/1 to 0 when
                            // going clockwise around the bottom-left corner,
                            // since the x axis has been flipped
                            t = upto_l - corner_t * dash_velocity;
                        } else {
                            dash_velocity = corner_dash_velocity_tl;
                            // Added because radians is 0 to pi/2 when going
                            // clockwise around the top-left corner, since both
                            // axis were flipped
                            t = upto_tl + corner_t * dash_velocity;
                        }
                    }
                } else {
                    // Straight borders
                    bool is_horizontal = corner_center_to_point.x < corner_center_to_point.y;
                    if (is_horizontal) {
                        if (center_to_point.y < 0.0) {
                            dash_velocity = dv_t;
                            t = (the_point.x - r_tl) * dash_velocity;
                        } else {
                            dash_velocity = dv_b;
                            t = upto_bl - (the_point.x - r_bl) * dash_velocity;
                        }
                    } else {
                        if (center_to_point.x < 0.0) {
                            dash_velocity = dv_l;
                            t = upto_tl - (the_point.y - r_tl) * dash_velocity;
                        } else {
                            dash_velocity = dv_r;
                            t = upto_r + (the_point.y - r_tr) * dash_velocity;
                        }
                    }
                }
            }
            float dash_length = dash_length_per_width / dash_period_per_width;
            float desired_dash_gap = dash_gap_per_width / dash_period_per_width;

            // Straight borders should start and end with a dash, so max_t is
            // reduced to cause this.
            max_t -= unrounded ? dash_length : 0.0;
            if (max_t >= 1.0) {
                // Adjust dash gap to evenly divide max_t
                float dash_count = floor(max_t);
                float dash_period = max_t / dash_count;
                border_color.a *= dash_alpha(t, dash_period, dash_length, dash_velocity, antialias_threshold);
            } else if (unrounded) {
                // When there isn't enough space for the full gap between the
                // two start / end dashes of a straight border, reduce gap to
                // make them fit.
                float dash_gap = max_t - dash_length;
                if (dash_gap > 0.0) {
                    float dash_period = dash_length + dash_gap;
                    border_color.a *= dash_alpha(t, dash_period, dash_length, dash_velocity, antialias_threshold);
                }
            }
        }

        float ring = saturate(antialias_threshold - inner_sdf);
        if (quad.background_clip == 1u) {
            // As CSS's border-area clip: the background over the border, only in the ring.
            color = over(border_color, background);
            color.a *= ring;
        } else {
            border_color.a *= ring;
            color = over(background, border_color);
        }
    }

    return color * float4(1.0, 1.0, 1.0, saturate(antialias_threshold - outer_sdf));
}

/*
**
**              Opaque quads
**
*/

struct OpaqueQuadFragmentInput {
    float4 position: SV_Position;
    nointerpolation float4 color: COLOR0;
};

OpaqueQuadFragmentInput opaque_quad_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    uint quad_id = batch_start_index - instance_id;
    Quad quad = quads[quad_id];

    OpaqueQuadFragmentInput output;
    if (!is_opaque_rectangle(quad)) {
        output.position = CULLED_POSITION;
        output.color = float4(0.0, 0.0, 0.0, 0.0);
        return output;
    }

    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    ClippedVertex vertex = clip_to_mask(unit_vertex, quad.bounds, quad.content_mask);

    output.position = to_device_position_impl(vertex.position);
    output.position.z = quad_depth(quad_id);
    output.color = hsla_to_rgba(quad.background.solid);
    return output;
}

float4 opaque_quad_fragment(OpaqueQuadFragmentInput input): SV_Target {
    return input.color;
}

/*
**
**              Shadows
**
*/

struct Shadow {
    uint order;
    float blur_radius;
    Bounds bounds;
    Corners corner_radii;
    Bounds content_mask;
    Hsla color;
    Bounds shape_bounds;
    Corners shape_corner_radii;
    Bounds element_bounds;
    uint inset;
    uint pad; // align to 8 bytes
};

struct PreparedBlurredRoundedRect {
    nointerpolation float4 shape: TEXCOORD1;
    nointerpolation float4 r1: TEXCOORD2;
    nointerpolation float4 exponent: TEXCOORD3;
    nointerpolation float4 scale: TEXCOORD4;
};

struct ShadowFragmentInput {
    nointerpolation uint shadow_id: TEXCOORD0;
    float4 position: SV_Position;
    nointerpolation float4 color: COLOR;
    PreparedBlurredRoundedRect blur;
};

StructuredBuffer<Shadow> shadows: register(t1);

float erf7(float x) {
    x = clamp(x, -10., 10.) * (2. / sqrt(M_PI_F));
    float xx = x * x;
    x = x + (0.24295 + (0.03395 + 0.0104 * xx) * xx) * (x * xx);
    return x / sqrt(1. + x * x);
}

// Raph Levien's blurred rounded rectangle approximation, whose blur s is sigma * sqrt(2):
// https://raphlinus.github.io/graphics/2020/04/21/blurred-rounded-rects.html
PreparedBlurredRoundedRect prepare_blurred_rounded_rect(float2 size, Corners corner_radii, float sigma) {
    float s = max(sigma * sqrt(2.), 1e-6);
    float s_inv = 1. / s;
    float min_edge = min(size.x, size.y);
    float r_max = 0.5 * min_edge;
    float4 radii = float4(corner_radii.top_left, corner_radii.top_right,
                          corner_radii.bottom_right, corner_radii.bottom_left);
    float4 r0 = min(sqrt(radii * radii + 1.15 * 1.15 * s * s), r_max);
    float4 r1 = min(sqrt(radii * radii + 4. * s * s), r_max);

    float2 half_extent = 0.5 * s_inv * size;
    float delta = 1.25 * s * (exp(-half_extent.x * half_extent.x) - exp(-half_extent.y * half_extent.y));
    float2 adjusted_size = float2(size.x + min(delta, 0.), size.y - max(delta, 0.));
    float4 peak = s_inv * 0.5 * (max(adjusted_size.x, adjusted_size.y) - 0.5 * radii);

    PreparedBlurredRoundedRect output;
    output.shape = float4(0.5 * adjusted_size, s_inv, min_edge);
    output.r1 = r1;
    output.exponent = 2. * r1 / r0;
    output.scale = 0.5 * float4(erf7(peak.x), erf7(peak.y), erf7(peak.z), erf7(peak.w));
    return output;
}

float pick_corner(float2 center_to_point, float4 values) {
    Corners corners = { values.x, values.y, values.z, values.w };
    return pick_corner_radius(center_to_point, corners);
}

float blurred_rounded_rect(float2 center_to_point, PreparedBlurredRoundedRect prepared) {
    float r1 = pick_corner(center_to_point, prepared.r1);
    float exponent = pick_corner(center_to_point, prepared.exponent);
    float scale = pick_corner(center_to_point, prepared.scale);
    float s_inv = prepared.shape.z;
    float min_edge = prepared.shape.w;

    float2 p0 = abs(center_to_point) - (prepared.shape.xy - r1);
    float2 p1 = max(p0, 0.);
    float d_pos;
    [branch] if (p1.x > 0. && p1.y > 0.) {
        d_pos = pow(pow(p1.x, exponent) + pow(p1.y, exponent), 1. / exponent);
    } else {
        d_pos = p1.x + p1.y;
    }

    float d_neg = min(max(p0.x, p0.y), 0.);
    float d = d_pos + d_neg - r1;
    return scale * (erf7(s_inv * (min_edge + d)) - erf7(s_inv * d));
}

ShadowFragmentInput shadow_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    uint shadow_id = batch_start_index + instance_id;
    Shadow shadow = shadows[shadow_id];

    ClippedVertex vertex = clip_to_mask(unit_vertex, shadow.bounds, shadow.content_mask);
    float4 device_position = to_device_position_impl(vertex.position);
    float4 color = hsla_to_rgba(shadow.color);

    ShadowFragmentInput output;
    output.position = device_position;
    output.color = color;
    output.shadow_id = shadow_id;
    output.blur = prepare_blurred_rounded_rect(shadow.shape_bounds.size, shadow.shape_corner_radii, shadow.blur_radius);

    return output;
}

float4 shadow_fragment(ShadowFragmentInput input): SV_TARGET {
    Shadow shadow = shadows[input.shadow_id];

    float alpha;
    if (shadow.blur_radius == 0.) {
        float distance = quad_sdf(input.position.xy, shadow.shape_bounds, shadow.shape_corner_radii);
        alpha = saturate(0.5 - distance);
    } else {
        float2 center = shadow.shape_bounds.origin + shadow.shape_bounds.size / 2.;
        alpha = blurred_rounded_rect(input.position.xy - center, input.blur);
    }

    if (shadow.inset != 0u) {
        // The inset shadow is the complement of the (blurred) hole rect, clipped to the element.
        // `saturate(0.5 - d)` gives a 1-pixel antialiased edge: d <= -0.5 -> 1, d >= 0.5 -> 0.
        alpha = 1.0 - alpha;
        float element_distance = quad_sdf(input.position.xy, shadow.bounds, shadow.corner_radii);
        alpha *= saturate(0.5 - element_distance);
    } else {
        // A drop shadow is clipped to outside its element, as CSS draws one.
        float element_distance = quad_sdf(input.position.xy, shadow.element_bounds, shadow.corner_radii);
        alpha *= saturate(0.5 + element_distance);
    }

    return input.color * float4(1., 1., 1., alpha);
}

/*
**
**              Path Tiles
**
*/

struct PathCurve {
    float2 p0;
    float2 p1;
    float2 a;
    float2 b;
    float sign;
    uint pad;
};

struct PathTile {
    uint paint;
    uint curve_start;
    uint curve_count;
    int backdrop;
    float2 top_left;
    float2 bottom_right;
    float2 reference;
    float2 curves_top_left;
    float2 curves_bottom_right;
};

struct PathPaint {
    Bounds bounds;
    Bounds content_mask;
    Background color;
    uint even_odd;
    uint pad;
};

StructuredBuffer<PathTile> path_tiles: register(t1);
StructuredBuffer<PathCurve> path_curves: register(t2);
StructuredBuffer<PathPaint> path_paints: register(t3);

struct PathTileFragmentInput {
    float4 position: SV_Position;
    nointerpolation uint tile_id: TEXCOORD0;
    nointerpolation float4 curve_box: TEXCOORD1;
    PreparedBackground background;
};

PathTileFragmentInput path_tile_vertex(uint vertex_id: SV_VertexID, uint tile_id: SV_InstanceID) {
    uint tile_index = batch_start_index + tile_id;
    PathTile tile = path_tiles[tile_index];
    PathPaint paint = path_paints[tile.paint];

    // Neighboring tiles store their shared edge as the same number, so clipping each corner on its
    // own gives them bit-identical edges, which the rasterizer neither overlaps nor leaves gaps
    // between. Interpolating from an origin and a size would not.
    float2 mask_top_left = paint.content_mask.origin;
    float2 mask_bottom_right = paint.content_mask.origin + paint.content_mask.size;
    float2 top_left = clamp(tile.top_left, mask_top_left, mask_bottom_right);
    float2 bottom_right = clamp(tile.bottom_right, top_left, mask_bottom_right);
    float2 position = float2(
        (vertex_id & 1u) != 0u ? bottom_right.x : top_left.x,
        (vertex_id & 2u) != 0u ? bottom_right.y : top_left.y);

    PathTileFragmentInput output;
    output.position = to_device_position_impl(position);
    output.tile_id = tile_index;
    output.curve_box = float4(tile.curves_top_left, tile.curves_bottom_right);
    output.background = prepare_background(paint.color);
    return output;
}

// Solves a*t^2 + b*t + c = 0 for the root in [0, 1] on a monotone piece.
float monotone_quadratic_root(float a, float b, float c, float direction) {
    float discriminant = max(b * b - 4.0 * a * c, 0.0);
    float denominator = b + direction * sqrt(discriminant);
    if (denominator == 0.0) {
        return 0.0;
    }
    return saturate(-2.0 * c / denominator);
}

// Coverage estimate adapted from https://github.com/EricLengyel/Slug/blob/be3c13eb7d63f9e8aa5c583e42d92c374cb91d98/SlugPixelShader.hlsl
// Copyright (c) 2017 Eric Lengyel.
// Licensed under the MIT license.

// Accumulates the curve's winding along the pixel's leftward and upward rays. Like Slug, a crossing
// within half a pixel of the center counts fractionally.
void add_curve_winding(PathCurve curve, float2 center, inout float2 winding, inout float2 weight) {
    float min_x = min(curve.p0.x, curve.p1.x);
    float max_x = max(curve.p0.x, curve.p1.x);

    [branch]
    if (curve.p0.y <= center.y && center.y < curve.p1.y) {
        [branch]
        if (max_x <= center.x - 0.5) {
            winding.x += curve.sign;
        } else {
            float t = monotone_quadratic_root(curve.a.y, curve.b.y, curve.p0.y - center.y, 1.0);
            float x = (curve.a.x * t + curve.b.x) * t + curve.p0.x;
            float distance = center.x - x;
            winding.x += curve.sign * saturate(distance + 0.5);
            weight.x = max(weight.x, saturate(1.0 - 2.0 * abs(distance)));
        }
    }

    [branch]
    if (min_x <= center.x && center.x < max_x) {
        float direction = curve.p1.x > curve.p0.x ? 1.0 : -1.0;
        [branch]
        if (curve.p1.y <= center.y - 0.5) {
            winding.y -= curve.sign * direction;
        } else if (curve.p0.y < center.y + 0.5) {
            float t = monotone_quadratic_root(curve.a.x, curve.b.x, curve.p0.x - center.x, direction);
            float y = (curve.a.y * t + curve.b.y) * t + curve.p0.y;
            float distance = center.y - y;
            winding.y -= curve.sign * direction * saturate(distance + 0.5);
            weight.y = max(weight.y, saturate(1.0 - 2.0 * abs(distance)));
        }
    }
}

// The backdrop gives the unlisted curves' winding along a leftward ray from the tile's reference
// corner. We need it at the current pixel, along both leftward and upward rays. Because paths are
// closed, chains of unlisted curves can only begin or end where a listed curve does. So, we can
// compute the winding at the current pixel by correcting the backdrop for each listed endpoint
// between its ray and the pixel.
void correct_for_endpoint(float2 endpoint, float step, float2 reference, float2 center,
                          inout float2 winding) {
    if (endpoint.x <= reference.x) {
        winding.x -= step * (float(endpoint.y <= center.y) - float(endpoint.y <= reference.y));
    }
    if (endpoint.y <= reference.y && endpoint.x <= center.x) {
        winding.y += step;
    }
}

float4 path_tile_fragment(PathTileFragmentInput input): SV_Target {
    float2 center = floor(input.position.xy) + 0.5;
    if (input.background.tag == 0u
        && (any(center < input.curve_box.xy) || any(center > input.curve_box.zw))) {
        return input.background.color0;
    }
    PathTile tile = path_tiles[input.tile_id];
    PathPaint paint = path_paints[tile.paint];

    float2 winding = float(tile.backdrop);
    float2 weight = float2(0.0, 0.0);
    [loop]
    for (uint i = 0u; i < tile.curve_count; i++) {
        PathCurve curve = path_curves[tile.curve_start + i];
        if (min(curve.p0.x, curve.p1.x) >= center.x + 0.5) {
            break;
        }
        if (curve.p0.y < center.y + 0.5) {
            add_curve_winding(curve, center, winding, weight);
            correct_for_endpoint(curve.p0, curve.sign, tile.reference, center, winding);
            correct_for_endpoint(curve.p1, -curve.sign, tile.reference, center, winding);
        }
    }

    // Weight the winding computed by each ray by its nearest crossing's distance from the pixel center,
    // using Slug's technique.
    float coverage = max(
        abs(dot(winding, weight)) / max(weight.x + weight.y, 1.0 / 65536.0),
        min(abs(winding.x), abs(winding.y)));
    coverage = paint.even_odd != 0u
        ? 1.0 - abs(1.0 - frac(coverage * 0.5) * 2.0)
        : saturate(coverage);

    if (coverage == 0.0) {
        return float4(0.0, 0.0, 0.0, 0.0);
    }

    float4 color =
        background_color(input.background, paint.color, paint.bounds, input.position.xy);
    return float4(color.rgb, color.a * coverage);
}

/*
**
**              Underlines
**
*/

struct Underline {
    uint order;
    float wave_thickness;
    Bounds bounds;
    Bounds content_mask;
    Hsla color;
    float thickness;
    uint wavy;
};

struct UnderlineFragmentInput {
  nointerpolation uint underline_id: TEXCOORD0;
  float4 position: SV_Position;
  nointerpolation float4 color: COLOR;
};

StructuredBuffer<Underline> underlines: register(t1);

UnderlineFragmentInput underline_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    uint underline_id = batch_start_index + instance_id;
    Underline underline = underlines[underline_id];
    ClippedVertex vertex = clip_to_mask(unit_vertex, underline.bounds, underline.content_mask);
    float4 device_position = to_device_position_impl(vertex.position);
    float4 color = hsla_to_rgba(underline.color);

    UnderlineFragmentInput output;
    output.position = device_position;
    output.color = color;
    output.underline_id = underline_id | (underline.wavy == 0u ? SIMPLE_PRIMITIVE_FLAG : 0u);
    return output;
}

float4 underline_fragment(UnderlineFragmentInput input): SV_Target {
    const float WAVE_FREQUENCY = 2.0;
    const float WAVE_HEIGHT_RATIO = 0.8;

    if ((input.underline_id & SIMPLE_PRIMITIVE_FLAG) != 0u) {
        return input.color;
    }

    Underline underline = underlines[input.underline_id];
    float half_thickness = underline.thickness * 0.5;
    float2 origin = underline.bounds.origin;

    float2 st = ((input.position.xy - origin) / underline.bounds.size.y) - float2(0., 0.5);
    float frequency = (M_PI_F * WAVE_FREQUENCY * underline.wave_thickness) / underline.bounds.size.y;
    float amplitude = (underline.wave_thickness * WAVE_HEIGHT_RATIO) / underline.bounds.size.y;

    float sine = sin(st.x * frequency) * amplitude;
    float dSine = cos(st.x * frequency) * amplitude * frequency;
    float distance = (st.y - sine) / sqrt(1. + dSine * dSine);
    float distance_in_pixels = distance * underline.bounds.size.y;
    float distance_from_top_border = distance_in_pixels - half_thickness;
    float distance_from_bottom_border = distance_in_pixels + half_thickness;
    float alpha = saturate(
        0.5 - max(-distance_from_bottom_border, distance_from_top_border));
    return input.color * float4(1., 1., 1., alpha);
}

/*
**
**              Monochrome sprites
**
*/

struct MonochromeSprite {
    uint order;
    // The mask kind in the low 16 bits, then the animation.
    uint mask;
    AtlasTile tile;
    Bounds bounds;
    Bounds content_mask;
    Hsla color;
    TransformationMatrix transformation;
};

struct MonochromeSpriteFragmentInput {
    float4 position: SV_Position;
    float2 tile_position: POSITION;
    nointerpolation float4 color: COLOR;
    nointerpolation uint is_glyph: TEXCOORD0;
    float4 clip_distance: SV_ClipDistance;
    nointerpolation float4 tile_texel_centers: TEXCOORD2;
};

StructuredBuffer<MonochromeSprite> mono_sprites: register(t1);

// The texture coordinates of the centers of a tile's first and last texels. Sampling between
// them never reaches past the tile, so filtering doesn't blend in what's next to it in the atlas.
float4 tile_texel_centers(AtlasTile tile) {
    float2 atlas_size;
    t_sprite.GetDimensions(atlas_size.x, atlas_size.y);
    float2 first = float2(tile.bounds.origin) + 0.5;
    float2 last = float2(tile.bounds.origin) + float2(tile.bounds.size) - 0.5;
    return float4(first, last) / atlas_size.xyxy;
}

MonochromeSpriteFragmentInput monochrome_sprite_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    uint sprite_id = batch_start_index + instance_id;
    MonochromeSprite sprite = mono_sprites[sprite_id];
    float4 device_position =
        to_device_position_transformed(unit_vertex, sprite.bounds, sprite.transformation);
    float4 clip_distance = distance_from_clip_rect_transformed(unit_vertex, sprite.bounds, sprite.content_mask, sprite.transformation);
    float2 tile_position = to_tile_position(unit_vertex, sprite.tile);
    float4 color = hsla_to_rgba(sprite.color);

    MonochromeSpriteFragmentInput output;
    output.is_glyph = (sprite.mask & 0xffff) == 0;
    output.position = device_position;
    output.tile_position = tile_position;
    output.color = color;
    output.clip_distance = clip_distance;
    output.tile_texel_centers = tile_texel_centers(sprite.tile);
    return output;
}

// Skia's correcting coverage tables (SkMaskGamma.cpp), as Chrome builds them on Windows:
// text_gamma 0 is the sRGB curve, and the text colour is quantised to 3 bits a channel.
// pow(0, y) is NaN on some GPUs, so 0 is handled on its own.
float to_luma(float x) {
    if (x <= 0.0f) {
        return 0.0f;
    }
    if (text_gamma == 0.0f) {
        return x <= 0.04045f ? x / 12.92f : pow((x + 0.055f) / 1.055f, 2.4f);
    }
    return pow(x, text_gamma);
}

float from_luma(float l) {
    if (l <= 0.0f) {
        return 0.0f;
    }
    if (text_gamma == 0.0f) {
        return l <= 0.0031308f ? l * 12.92f : 1.055f * pow(l, 1.0f / 2.4f) - 0.055f;
    }
    return pow(l, 1.0f / text_gamma);
}

float canonical_channel(float c) {
    uint q = uint(round(saturate(c) * 255.0f)) >> 5;
    return float((q << 5) | (q << 2) | (q >> 1)) / 255.0f;
}

float text_luminance(float3 color) {
    float3 linear_color = float3(to_luma(color.r), to_luma(color.g), to_luma(color.b));
    float l = dot(linear_color, float3(0.2126f, 0.7152f, 0.0722f));
    return round(from_luma(l) * 255.0f) / 255.0f;
}

float correct_coverage(float coverage, float src) {
    float a = round(saturate(coverage) * 255.0f) / 255.0f;
    float dst = 1.0f - src;
    float lin_dst = to_luma(dst);
    float k = text_contrast * lin_dst;
    float srca = a + (1.0f - a) * k * a;
    float result = srca;
    if (abs(src - dst) >= 1.0f / 256.0f) {
        float lin_out = to_luma(src) * srca + (1.0f - srca) * lin_dst;
        result = (from_luma(lin_out) - dst) / (src - dst);
    }
    return round(saturate(result) * 255.0f) / 255.0f;
}

float4 monochrome_sprite_fragment(MonochromeSpriteFragmentInput input): SV_Target {
    // A sprite drawn bigger than its tile, or rotated, samples past its outermost texel centers.
    float2 tile_position = clamp(
        input.tile_position, input.tile_texel_centers.xy, input.tile_texel_centers.zw);
    float sample = t_sprite.Sample(s_sprite, tile_position).r;
    float alpha = input.is_glyph
        ? correct_coverage(sample, canonical_channel(text_luminance(input.color.rgb)))
        : sample;
    return float4(input.color.rgb, input.color.a * alpha);
}

MonochromeSpriteFragmentInput subpixel_sprite_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    return monochrome_sprite_vertex(vertex_id, instance_id);
}

SubpixelSpriteFragmentOutput subpixel_sprite_fragment(MonochromeSpriteFragmentInput input) {
    // A sprite drawn bigger than its tile, or rotated, samples past its outermost texel centers.
    float2 tile_position = clamp(
        input.tile_position, input.tile_texel_centers.xy, input.tile_texel_centers.zw);
    float3 sample = t_sprite.Sample(s_sprite, tile_position).rgb;
    if (is_bgr) {
        sample = sample.bgr;
    }
    float3 alpha_corrected = float3(
        correct_coverage(sample.r, canonical_channel(input.color.r)),
        correct_coverage(sample.g, canonical_channel(input.color.g)),
        correct_coverage(sample.b, canonical_channel(input.color.b)));

    SubpixelSpriteFragmentOutput output;
    output.foreground = float4(input.color.rgb, 1.0f);
    output.alpha = float4(input.color.a * alpha_corrected, 1.0f);
    return output;
}

/*
**
**              Polychrome sprites
**
*/

struct PolychromeSprite {
    uint order;
    uint pad;
    AtlasTile tile;
    uint grayscale;
    float opacity;
    Bounds bounds;
    Bounds content_mask;
    Corners corner_radii;
};

struct PolychromeSpriteFragmentInput {
    nointerpolation uint sprite_id: TEXCOORD0;
    float4 position: SV_Position;
    float2 tile_position: POSITION;
    nointerpolation float opacity: TEXCOORD1;
    nointerpolation float4 tile_texel_centers: TEXCOORD2;
};

StructuredBuffer<PolychromeSprite> poly_sprites: register(t1);

PolychromeSpriteFragmentInput polychrome_sprite_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    uint sprite_id = batch_start_index + instance_id;
    PolychromeSprite sprite = poly_sprites[sprite_id];
    ClippedVertex vertex = clip_to_mask(unit_vertex, sprite.bounds, sprite.content_mask);
    float4 device_position = to_device_position_impl(vertex.position);
    float2 tile_position = to_tile_position(vertex.unit_vertex, sprite.tile);

    PolychromeSpriteFragmentInput output;
    output.position = device_position;
    output.tile_position = tile_position;
    bool simple = !has_rounded_corners(sprite.corner_radii) && sprite.grayscale == 0u;
    output.sprite_id = sprite_id | (simple ? SIMPLE_PRIMITIVE_FLAG : 0u);
    output.opacity = sprite.opacity;
    output.tile_texel_centers = tile_texel_centers(sprite.tile);
    return output;
}

// The image's color at a pixel: averaged over the texels under it where the image is drawn
// smaller than it is, never past its outermost texel centers.
float4 sample_image(float2 tile_position, float4 texel_centers) {
    float2 atlas_size;
    t_sprite.GetDimensions(atlas_size.x, atlas_size.y);
    float2 footprint = abs(ddx(tile_position)) + abs(ddy(tile_position));
    float2 texels = footprint * atlas_size;
    if (all(texels <= 1.01)) {
        return t_sprite.SampleLevel(
            s_sprite, clamp(tile_position, texel_centers.xy, texel_centers.zw), 0.0);
    }

    // Each tap blends two texels.
    int2 taps = int2(texels <= 1.01 ? 1.0 : clamp(ceil(texels * 0.5), 2.0, 8.0));
    float4 sum = 0.0;
    for (int y = 0; y < taps.y; y++) {
        for (int x = 0; x < taps.x; x++) {
            float2 at = tile_position + footprint * ((float2(x, y) + 0.5) / float2(taps) - 0.5);
            float4 tap = t_sprite.SampleLevel(s_sprite, clamp(at, texel_centers.xy, texel_centers.zw), 0.0);
            sum += float4(tap.rgb * tap.a, tap.a);
        }
    }
    return float4(sum.rgb / max(sum.a, 0.0001), sum.a / float(taps.x * taps.y));
}

float4 polychrome_sprite_fragment(PolychromeSpriteFragmentInput input): SV_Target {
    float4 color = sample_image(input.tile_position, input.tile_texel_centers);
    if ((input.sprite_id & SIMPLE_PRIMITIVE_FLAG) != 0u) {
        return float4(color.rgb, color.a * input.opacity);
    }

    PolychromeSprite sprite = poly_sprites[input.sprite_id];
    if (sprite.grayscale != 0u) {
        color.rgb = dot(color.rgb, GRAYSCALE_FACTORS);
    }
    float distance = quad_sdf(input.position.xy, sprite.bounds, sprite.corner_radii);
    color.a *= input.opacity * saturate(0.5 - distance);
    return color;
}

/*
**
**              Backdrops
**
*/

struct Backdrop {
    uint order;
    float blur;
    float saturation;
    float opacity;
    Bounds bounds;
    Bounds content_mask;
    Corners corner_radii;
};

struct BackdropFragmentInput {
    float4 position: SV_Position;
    nointerpolation uint backdrop_id: TEXCOORD0;
};

StructuredBuffer<Backdrop> backdrops: register(t1);

BackdropFragmentInput backdrop_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    uint backdrop_id = batch_start_index + instance_id;
    Backdrop backdrop = backdrops[backdrop_id];
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    ClippedVertex vertex = clip_to_mask(unit_vertex, backdrop.bounds, backdrop.content_mask);

    BackdropFragmentInput output;
    output.position = to_device_position_impl(vertex.position);
    output.backdrop_id = backdrop_id;
    return output;
}

// CSS's saturate(): https://drafts.fxtf.org/filter-effects/#saturateEquivalent
float3 saturate_color(float3 rgb, float s) {
    float3x3 m = float3x3(
        0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s,
        0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s,
        0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s
    );
    return mul(m, rgb);
}

float4 backdrop_fragment(BackdropFragmentInput input): SV_Target {
    Backdrop backdrop = backdrops[input.backdrop_id];
    float2 position = input.position.xy;
    float4 sampled = t_sprite.SampleLevel(s_sprite, position / global_viewport_size, 0.0);
    sampled.rgb = saturate(saturate_color(sampled.rgb, backdrop.saturation));
    float distance = quad_sdf(position, backdrop.bounds, backdrop.corner_radii);
    float coverage = saturate(0.5 - distance) * backdrop.opacity;
    return float4(sampled.rgb, sampled.a * coverage);
}

// One pass of a backdrop's blur: a gaussian along `direction`, or a plain copy when sigma is 0.
// Like CSS's backdrop-filter, the blur only sees the backdrop's own bounds, mirrored at the edges.
struct BlurPass {
    float2 direction;
    float sigma;
    uint pad;
    float2 bounds_min;
    float2 bounds_max;
};

float2 mirror_into(float2 uv, float2 lo, float2 hi) {
    uv = lo + abs(uv - lo);
    return hi - abs(hi - uv);
}

struct BlurFragmentInput {
    float4 position: SV_Position;
    float2 uv: TEXCOORD0;
    nointerpolation uint pass_id: TEXCOORD1;
};

StructuredBuffer<BlurPass> blur_passes: register(t1);

BlurFragmentInput blur_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    BlurFragmentInput output;
    output.position = float4(unit_vertex.x * 2.0 - 1.0, 1.0 - unit_vertex.y * 2.0, 0.0, 1.0);
    output.uv = unit_vertex;
    output.pass_id = batch_start_index + instance_id;
    return output;
}

float4 blur_fragment(BlurFragmentInput input): SV_Target {
    BlurPass blur = blur_passes[input.pass_id];
    if (blur.sigma <= 0.0) {
        return t_sprite.SampleLevel(s_sprite, input.uv, 0.0);
    }
    float width, height;
    t_sprite.GetDimensions(width, height);
    float2 step = blur.direction / float2(width, height);
    float reach = min(ceil(blur.sigma * 3.0), 48.0);
    float spread = 2.0 * blur.sigma * blur.sigma;

    float2 uv = mirror_into(input.uv, blur.bounds_min, blur.bounds_max);
    float4 total = t_sprite.SampleLevel(s_sprite, uv, 0.0);
    float weight = 1.0;
    for (float offset = 1.0; offset <= reach; offset += 1.0) {
        float tap = exp(-offset * offset / spread);
        total += tap * t_sprite.SampleLevel(s_sprite, mirror_into(uv + step * offset, blur.bounds_min, blur.bounds_max), 0.0);
        total += tap * t_sprite.SampleLevel(s_sprite, mirror_into(uv - step * offset, blur.bounds_min, blur.bounds_max), 0.0);
        weight += tap * 2.0;
    }
    return total / weight;
}

/*
**
**              Layers
**
*/

struct LayerComposite {
    Bounds bounds;
    Bounds content_mask;
    TransformationMatrix transformation;
    float opacity;
    // 1u: masked by t_layer_mask; 2u: has a shadow in t_layer_shadow; 4u: masked by mask_background; 8u: under water.
    uint flags;
    Hsla shadow_color;
    float2 shadow_offset;
    Bounds mask_bounds;
    Background mask_background;
    float2 perspective;
    uint pad0;
    uint pad1;
    // The drop's place, the edge's distance, 1 going out or -1 in.
    float4 water_place;
    // Seconds, the waves' phase, the ripples' height, the sheen's strength.
    float4 water_play;
    // The first's w is the scale factor.
    float4 aurora0;
    float4 aurora1;
    float4 aurora2;
    Bounds water_area;
    Corners water_radii;
};

StructuredBuffer<LayerComposite> layer_composites: register(t1);
Texture2D<float4> t_layer_mask: register(t4);
Texture2D<float4> t_layer_shadow: register(t5);

struct LayerFragmentInput {
    float4 position: SV_Position;
    float2 uv: TEXCOORD0;
    float2 local: TEXCOORD1;
    nointerpolation uint layer_id: TEXCOORD2;
};

LayerFragmentInput layer_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    uint layer_id = batch_start_index + instance_id;
    LayerComposite layer = layer_composites[layer_id];
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    float2 local = layer.bounds.origin + unit_vertex * layer.bounds.size;
    float2 turned = mul(local, layer.transformation.rotation_scale) + layer.transformation.translation;
    float depth = 1.0 + dot(layer.perspective, local);

    LayerFragmentInput output;
    // With its depth in w, the texture is interpolated in perspective.
    output.position = to_device_position_impl(turned / depth) * depth;
    output.uv = unit_vertex;
    output.local = local;
    output.layer_id = layer_id;
    return output;
}

// Zen's theme water (web/packages/utils/theme-wave.ts). Distances are in pixels, times in seconds.
float water_wobble(float angle, float edge, float time, float seed) {
    return min(36.0, 0.05 * edge) * (0.5 * sin(3.0 * angle + 1.9 * time + seed)
        + 0.3 * sin(5.0 * angle - 2.7 * time + seed * 2.0)
        + 0.2 * sin(8.0 * angle + 4.1 * time + seed * 3.0));
}

// The slope of a train of ripples whose front is x away: steep in front, fading out behind.
float ripple_slope(float x, float time) {
    float k = 6.2832 / 28.0;
    float reach = x < 0.0 ? 70.0 : 9.8;
    float phase = k * x - 7.0 * time;
    return exp(-x * x / (2.0 * reach * reach)) * (-x / (reach * reach) * cos(phase) / k - sin(phase));
}

// A glint off a surface of this slope, bent a little more or less for each colour.
float water_glint(float2 slope, float bend, float3 to_light) {
    float3 n = normalize(float3(-slope * bend, 1.0));
    float3 mid = normalize(to_light + float3(0.0, 0.0, 1.0));
    return max(0.0, pow(max(dot(n, mid), 0.0), 40.0) - pow(mid.z, 40.0));
}

// The still layer on its side of the ring's edge, the light on the water over it.
float4 under_water(float4 still, LayerComposite layer, float2 local) {
    float scale = layer.aurora0.w;
    float edge = layer.water_place.z;
    float dir = layer.water_place.w;
    float time = layer.water_play.x;
    float seed = layer.water_play.y;
    float prism = layer.water_play.w;
    float light = dir > 0.0 ? 1.0 : 0.0;

    float2 v = local / scale - layer.water_place.xy;
    float away = length(v);
    float angle = away > 0.0 ? atan2(v.y, v.x) : 0.0;
    float e = away - edge - water_wobble(angle, edge, time, seed);
    float2 slope = 0.9 * layer.water_play.z * dir * ripple_slope(dir * e, time) * v / max(away, 0.001);

    float hue = frac(angle / 6.2832 + 0.15 * time + away * 0.0008) * 3.0;
    float3 tint = lerp(layer.aurora2.rgb, layer.aurora0.rgb, hue - 2.0);
    if (hue < 1.0) {
        tint = lerp(layer.aurora0.rgb, layer.aurora1.rgb, hue);
    } else if (hue < 2.0) {
        tint = lerp(layer.aurora1.rgb, layer.aurora2.rgb, hue - 1.0);
    }
    float film = 0.02 * e + 0.35 * sin(2.0 * angle + 0.6 * time + seed) + 0.25 * sin(5.0 * angle - 0.9 * time) + 0.25 * time;
    float3 band = 0.5 + 0.5 * cos(6.2832 * (float3(0.0, 0.33, 0.67) + film));
    float3 sheen = lerp(lerp(tint, band, 0.5), float3(1.0, 1.0, 1.0), 0.2);

    float3 to_light = normalize(float3(-0.45, -0.55, 0.7));
    float3 spark = float3(water_glint(slope, 0.8, to_light), water_glint(slope, 1.0, to_light), water_glint(slope, 1.2, to_light));
    float facing = dot(normalize(float3(-slope, 1.0)), to_light) - to_light.z;
    float3 lit = 1.6 * spark * lerp(float3(1.0, 1.0, 1.0), lerp(tint, sheen, 0.6), lerp(0.4, 0.85, light))
        + 0.6 * max(facing, 0.0) * tint;
    float shade = lerp(0.7, 0.45, light) * max(-facing, 0.0);
    float behind = e + 28.0 * dir;
    lit += prism * (0.9 * sheen * exp(-e * e / 160.0) + 0.5 * exp(-e * e / 6.0));
    lit += prism * 0.45 * tint * exp(-behind * behind / 1800.0);
    lit = saturate(lit);
    float cover = max(lit.r, max(lit.g, lit.b));
    float alpha = cover + shade * (1.0 - cover);

    float shown = saturate(0.5 + dir * e * scale);
    float inside = saturate(0.5 - quad_sdf(local, layer.water_area, layer.water_radii));
    return (float4(lit, alpha) + still * (shown * (1.0 - alpha))) * inside;
}

// The layer's content (premultiplied), its shadow under it, masked, at its opacity.
float4 layer_fragment(LayerFragmentInput input): SV_Target {
    LayerComposite layer = layer_composites[input.layer_id];
    float2 screen = input.position.xy;
    float2 mask_end = layer.content_mask.origin + layer.content_mask.size;
    if (any(screen < layer.content_mask.origin) || any(screen >= mask_end)) {
        return float4(0.0, 0.0, 0.0, 0.0);
    }

    float4 color = t_sprite.SampleLevel(s_sprite, input.uv, 0.0);
    if ((layer.flags & 8u) != 0u) {
        return under_water(color, layer, input.local);
    }
    if ((layer.flags & 2u) != 0u) {
        float2 shadow_uv = input.uv - layer.shadow_offset / layer.bounds.size;
        float shadow_alpha = t_layer_shadow.SampleLevel(s_sprite, shadow_uv, 0.0).a;
        float4 shadow = hsla_to_rgba(layer.shadow_color);
        shadow = float4(shadow.rgb * shadow.a, shadow.a) * shadow_alpha;
        color += shadow * (1.0 - color.a);
    }
    float mask = 1.0;
    if ((layer.flags & 1u) != 0u) {
        mask *= t_layer_mask.SampleLevel(s_sprite, input.uv, 0.0).a;
    }
    if ((layer.flags & 4u) != 0u) {
        PreparedBackground prepared = prepare_background(layer.mask_background);
        mask *= background_color(prepared, layer.mask_background, layer.mask_bounds, input.local).a;
    }
    return color * (mask * layer.opacity);
}
