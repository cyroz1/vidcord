use constify::constify;
use egui::{Vec2, vec2};

use crate::{BufferMutRef, color::SelectedImpl, egui_texture::EguiTexture, render::DrawInfo};

#[constify]
pub fn draw_rect(
    simd_impl: impl SelectedImpl,
    buffer: &mut BufferMutRef,
    texture: &EguiTexture,
    draw: &DrawInfo,
    #[constify] vert_col_vary: bool,
    #[constify] vert_uvs_vary: bool,
    #[constify] alpha_blend: bool,
) {
    simd_impl.dispatch(|simd_impl| {
        draw_rect_impl::<vert_col_vary, vert_uvs_vary, alpha_blend>(
            simd_impl, buffer, texture, draw,
        )
    })
}

#[inline]
#[allow(non_upper_case_globals)]
fn draw_rect_impl<const vert_col_vary: bool, const vert_uvs_vary: bool, const alpha_blend: bool>(
    simd_impl: impl SelectedImpl,
    buffer: &mut BufferMutRef,
    texture: &EguiTexture,
    draw: &DrawInfo,
) {
    let const_tri_color_u8x4 = draw.const_tri_color_u8x4;
    let clip_bounds = &draw.clip_bounds;
    let tri_min = draw.tri_min;
    let tri_max = draw.tri_max;
    let min_x = ((tri_min.x + 0.5) as i64).max(clip_bounds[0].x);
    let min_y = ((tri_min.y + 0.5) as i64).max(clip_bounds[0].y);
    let max_x = ((tri_max.x + 0.5) as i64).min(clip_bounds[1].x);
    let max_y = ((tri_max.y + 0.5) as i64).min(clip_bounds[1].y);

    let sizex = max_x - min_x;
    let sizey = max_y - min_y;

    if sizex <= 0 || sizey <= 0 {
        return;
    }

    let min_x = min_x as usize;
    let min_y = min_y as usize;
    let max_x = max_x as usize;
    let max_y = max_y as usize;

    if !vert_uvs_vary && !vert_col_vary {
        for y in min_y..max_y {
            if alpha_blend {
                simd_impl.egui_blend_u8_slice_one_src(
                    const_tri_color_u8x4,
                    buffer.get_mut_span(min_x, max_x, y),
                );
            } else {
                buffer
                    .get_mut_span(min_x, max_x, y)
                    .fill(const_tri_color_u8x4);
            }
        }
    } else {
        // TODO could another level of constify make this cleaner (const use_nearest_sampling?)
        let mut min_uv = vec2(
            draw.uv[0].x.min(draw.uv[1].x).min(draw.uv[2].x),
            draw.uv[0].y.min(draw.uv[1].y).min(draw.uv[2].y),
        );
        let max_uv = vec2(
            draw.uv[0].x.max(draw.uv[1].x).max(draw.uv[2].x),
            draw.uv[0].y.max(draw.uv[1].y).max(draw.uv[2].y),
        );

        let uv_step = (max_uv - min_uv) / (tri_max - tri_min);
        min_uv += uv_step * (vec2(min_x as f32, min_y as f32) - tri_min).max(Vec2::ZERO); // Offset to account for clip
        min_uv += uv_step * 0.5; // Raster at pixel centers

        let ts_min = min_uv * texture.fsize;
        let ts_max = max_uv * texture.fsize;

        let use_nearest_sampling = {
            let ss_step = uv_step * texture.fsize;
            let dist_from_px_center = (ts_min - ts_min.floor() - vec2(0.5, 0.5)).abs();
            let steps_off_from_1px = (ss_step - Vec2::ONE).abs();
            let eps = 0.01;
            let steps_are_1px = steps_off_from_1px.x < eps && steps_off_from_1px.y < eps;
            let start_on_texture_px_center =
                dist_from_px_center.x < eps && dist_from_px_center.y < eps;

            steps_are_1px && start_on_texture_px_center
        };

        let no_texture_wrap_or_overflow =
            (ts_max.x as usize) < texture.width && (ts_max.y as usize) < texture.height;

        // A nearly 1:1 scale can still round the destination up by a pixel.
        // Check the actual read span, including the final row.
        if use_nearest_sampling
            && no_texture_wrap_or_overflow
            && ts_min.x >= 0.
            && ts_min.y >= 0.
            && (ts_min.x as usize).saturating_add(max_x - min_x) <= texture.width
            && (ts_min.y as usize).saturating_add(max_y - min_y) <= texture.height
        {
            // Can just directly blend the texture over the dst buffer, no need to sample with uv
            let min_uv = [ts_min.x as i32, ts_min.y as i32];
            let mut tex_row = min_uv[1];
            for y in min_y..max_y {
                let tex_row_start = tex_row as usize * texture.width;
                let tex_start = tex_row_start + min_uv[0] as usize;
                let tex_end = tex_start + max_x - min_x;

                let dst = &mut buffer.get_mut_span(min_x, max_x, y);
                let src = &texture.data[tex_start..tex_end];

                simd_impl.egui_blend_u8_slice_tinted(src, draw.const_vert_color_u8x4, dst);
                tex_row += 1;
            }
        } else {
            if sizex >= 96
                && sizey >= 64
                && draw.const_vert_color_u8x4 == [255; 4]
                && texture.options.wrap_mode == egui::TextureWrapMode::ClampToEdge
                && texture.options.magnification == egui::TextureFilter::Linear
                && crate::fully_opaque(&texture.data)
            {
                opaque_image(buffer, texture, min_x..max_x, min_y..max_y, min_uv, uv_step);
                return;
            }
            // There's overflow or can't use nearest. So we need to do full sample.
            // TODO perf: there could be a situation where we could nearest sample but with wrapping/clipping.
            // We don't have a fast path for that and are falling back to the more general solution below.
            // This would be (use_nearest_sampling && !no_texture_wrap_or_overflow) which at least never occurs in the
            // demo as far as I can tell
            let mut uv = min_uv;
            for y in min_y..max_y {
                uv.x = min_uv.x;
                let buf_y = y * buffer.width;
                for x in min_x..max_x {
                    let tex_color = texture.sample_bilinear(uv);
                    let pixel = &mut buffer.data[x + buf_y];
                    let src = simd_impl.unorm_mult4x4(draw.const_vert_color_u8x4, tex_color);
                    *pixel = simd_impl.egui_blend_u8(src, *pixel);
                    uv.x += uv_step.x;
                }
                uv.y += uv_step.y;
            }
        }
    };
}

// Vidcord: scale large untinted, opaque images. Keep the original UV stepping,
// weight order and normalized floats so rounding matches sample_bilinear.
fn opaque_image(
    buffer: &mut BufferMutRef,
    texture: &EguiTexture,
    xs: core::ops::Range<usize>,
    ys: core::ops::Range<usize>,
    origin: Vec2,
    step: Vec2,
) {
    use crate::color::u8x4_to_vec4;
    use crate::math::vec4::Vec4;
    use alloc::vec::Vec;
    let axis = |uv: f32, size: usize| {
        let pos = uv * size as f32 - 0.5;
        let i = pos.floor() as i32;
        let last = size as i32 - 1;
        (
            i.clamp(0, last) as usize,
            (i + 1).clamp(0, last) as usize,
            pos - i as f32,
        )
    };
    let mut u = origin.x;
    let columns: Vec<_> = xs
        .clone()
        .map(|_| {
            let col = axis(u, texture.width);
            u += step.x;
            col
        })
        .collect();
    // Each source row is normalized once during upscaling.
    let mut top = Vec::<Vec4>::with_capacity(texture.width);
    let mut bottom = Vec::<Vec4>::with_capacity(texture.width);
    let mut previous = None;
    let mut v = origin.y;
    let load = |row: &mut Vec<Vec4>, index: usize| {
        row.clear();
        row.extend(
            texture.data[index * texture.width..][..texture.width]
                .iter()
                .map(u8x4_to_vec4),
        );
    };
    for y in ys {
        let (a, b, fy) = axis(v, texture.height);
        v += step.y;
        if previous != Some((a, b)) {
            if previous.is_some_and(|(_, last)| last == a) {
                core::mem::swap(&mut top, &mut bottom);
            } else {
                load(&mut top, a);
            }
            load(&mut bottom, b);
            previous = Some((a, b));
        }
        let dst = buffer.get_mut_span(xs.start, xs.end, y);
        for (pixel, &(l, r, fx)) in dst.iter_mut().zip(&columns) {
            let value = top[l] * ((1. - fx) * (1. - fy))
                + bottom[l] * ((1. - fx) * fy)
                + top[r] * (fx * (1. - fy))
                + bottom[r] * (fx * fy);
            // Rust's float-to-byte cast saturates. All four samples are opaque,
            // so the interpolated alpha always rounds to 255.
            let v = value * 255.0 + 0.5;
            *pixel = [v.x as u8, v.y as u8, v.z as u8, 255];
        }
    }
}
