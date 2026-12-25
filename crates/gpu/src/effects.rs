//! Effects run on the GPU over a symbol frame's composite (see `tooncraft_engine::nested`): the
//! frame is composited as any other, then each of its effects is a pass from its texture into a
//! second one or back, the last into its own. They do the processor's sums on the same bytes, so
//! what they make is what the processor's effects make of the frame drawn, within a level.
//!
//! Adjustments works pixel by pixel. Pixelate works over the box round what the frame paints (its
//! cells are laid from that box), which two small passes find first, without reading anything
//! back: each row's painted span into a texture one pixel wide, then the box of the spans into one
//! of two pixels, which the pixelate's pass reads.
//!
//! A perspective or a warp draws the frame's picture through the processor's triangles, laid over
//! that same box (their corners are kept in fractions of it, and placed where the box is found to
//! be): each pixel taken from where its triangle's map says, mixed from the four pixels round
//! there as the processor mixes it.

use std::num::NonZeroU64;

use tooncraft_engine::effects::EffectKind;
use tooncraft_engine::effects::bend::{self, Tri};
use tooncraft_engine::effects::render::{self, FullWork};
use tooncraft_engine::geom::IRect;

use crate::stale::NewTextures;
use crate::{CANVAS_FORMAT, PARAMS_STRIDE, ShadersMade, extent, texture_entry, uniform_entry};

/// A pass's numbers, as the shader reads them.
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Fx {
    a: [f32; 4],
    size: [f32; 4],
    /// The box a pixelate or a bend works over where it is told (left, top, right, bottom); empty:
    /// the one found round what is painted.
    over: [f32; 4],
}

/// A corner of a triangle a bend draws the picture through: where it shows, in fractions of the
/// box round what is painted, and its triangle's map from there to where the picture is taken
/// from (across and down, in fractions of the box too: each `x · a + y · b + c`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BendVertex {
    to: [f32; 2],
    across: [f32; 3],
    down: [f32; 3],
}

/// The triangles `tris` (laid over a box one by one) as the bend's pass draws them: back to front
/// as the processor lays them, each corner with its triangle's map; a triangle without an area,
/// or with a corner that isn't a number, left out.
fn bend_vertices(mut tris: Vec<Tri>) -> Vec<BendVertex> {
    tris.retain(|t| t.from.iter().chain(&t.to).all(|p| p.is_finite()));
    tris.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    let mut out = Vec::with_capacity(tris.len() * 3);
    for t in &tris {
        let [t0, t1, t2] = t.to.map(|p| (f64::from(p.x), f64::from(p.y)));
        let [f0, f1, f2] = t.from.map(|p| (f64::from(p.x), f64::from(p.y)));
        let (ux, uy, vx, vy) = (t1.0 - t0.0, t1.1 - t0.1, t2.0 - t0.0, t2.1 - t0.1);
        let det = ux * vy - uy * vx;
        if !det.is_finite() || det.abs() < 1e-12 {
            continue;
        }
        // one of the picture's coordinates (`a0` at the first corner, `a1` and `a2` at the others)
        // as a sum over where the pixel shows
        let row = |a0: f64, a1: f64, a2: f64| {
            let (d1, d2) = (a1 - a0, a2 - a0);
            let a = (d1 * vy - d2 * uy) / det;
            let b = (d2 * ux - d1 * vx) / det;
            [a as f32, b as f32, (a0 - a * t0.0 - b * t0.1) as f32]
        };
        let (across, down) = (row(f0.0, f1.0, f2.0), row(f0.1, f1.1, f2.1));
        out.extend(t.to.map(|p| BendVertex { to: [p.x, p.y], across, down }));
    }
    out
}

/// An effect's pass, with its numbers (a bend's: its triangles' corners).
#[derive(Clone)]
enum Step {
    Pixelate([f32; 4]),
    Adjust([f32; 4]),
    Bend(Vec<BendVertex>),
}

/// The passes `effects` take, in order (an effect the GPU doesn't run is never laid out for it:
/// see `tooncraft_engine::nested::chain_runs_on_gpu`).
fn steps(effects: &[EffectKind]) -> Vec<Step> {
    const UNIT: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    effects
        .iter()
        .filter_map(|kind| match kind {
            EffectKind::Pixelate { cell_size, pivot } => {
                Some(Step::Pixelate([(*cell_size).clamp(1, 1 << 20) as f32, pivot.x, pivot.y, 0.0]))
            }
            EffectKind::Adjustments { hue, saturation, brightness, contrast } => {
                Some(Step::Adjust([*hue, *saturation, *brightness, *contrast]))
            }
            EffectKind::Perspective(p) => Some(Step::Bend(bend_vertices(bend::perspective_tris(p, UNIT)))),
            EffectKind::Warp(warp) => Some(Step::Bend(bend_vertices(bend::warp_tris(warp, UNIT)))),
            _ => None,
        })
        .collect()
}

/// Textures the passes share grow in steps of this many pixels a side.
const GROW: u32 = 256;

/// The shared textures are let go of once no frame with effects was composited for this many
/// renders.
const KEPT_RENDERS: u64 = 120;

struct Tex {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

fn tex(device: &wgpu::Device, label: &str, (w, h): (u32, u32)) -> Tex {
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    tex_of(device, label, (w, h), CANVAS_FORMAT, usage)
}

/// The format of the textures a picture worked on at full size goes through: sums kept as they
/// come out between passes (see `run_full`).
const WORK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

fn tex_of(
    device: &wgpu::Device,
    label: &str,
    (w, h): (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> Tex {
    shown(device.create_texture(&desc_of(label, (w, h), format, usage)))
}

fn desc_of(
    label: &str,
    (w, h): (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureDescriptor<'_> {
    wgpu::TextureDescriptor {
        label: Some(label),
        size: extent(w.max(1), h.max(1)),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    }
}

fn shown(texture: wgpu::Texture) -> Tex {
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Tex { texture, view }
}

/// `have` if it is at least `w` × `h`, else a texture that is (and no smaller than `have` either
/// way).
fn at_least(
    device: &wgpu::Device,
    have: Option<Tex>,
    label: &str,
    (w, h): (u32, u32),
    format: wgpu::TextureFormat,
) -> Tex {
    let (hw, hh) = have.as_ref().map_or((0, 0), |t| (t.texture.width(), t.texture.height()));
    match have {
        Some(t) if hw >= w && hh >= h => t,
        _ => {
            // (what is laid in it is copied from, for the modes that read what is under them)
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC;
            tex_of(device, label, (w.max(hw), h.max(hh)), format, usage)
        }
    }
}

fn bytes_of(t: &Option<Tex>, each: u64) -> u64 {
    t.as_ref().map_or(0, |t| u64::from(t.texture.width()) * u64::from(t.texture.height()) * each)
}

/// The effects' passes, each drawn with a pipeline of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    /// Each row's painted span, and the box round them (see `painted_box`).
    Rows,
    Bounds,
    Pixelate,
    Adjust,
    /// A perspective's or a warp's triangles, each laid over those behind it: in place, and from
    /// one working picture into another (see `run_within`).
    Bend,
    BendInto,
    /// The passes of a picture worked on at full size (see `run_full`).
    Shrink,
    PixelateMap,
    AdjustWork,
    AverageX,
    AverageY,
    MixBack,
}

impl Pass {
    const ALL: [Pass; 12] = [
        Pass::Rows,
        Pass::Bounds,
        Pass::Pixelate,
        Pass::Adjust,
        Pass::Bend,
        Pass::BendInto,
        Pass::Shrink,
        Pass::PixelateMap,
        Pass::AdjustWork,
        Pass::AverageX,
        Pass::AverageY,
        Pass::MixBack,
    ];

    /// Its pipeline's label, its fragment shader's entry point and the format it draws into.
    fn drawn(self) -> (&'static str, &'static str, wgpu::TextureFormat) {
        match self {
            Pass::Rows => ("effect rows", "fs_rows", CANVAS_FORMAT),
            Pass::Bounds => ("effect box", "fs_box", CANVAS_FORMAT),
            Pass::Pixelate => ("pixelate", "fs_pixelate", CANVAS_FORMAT),
            Pass::Adjust => ("adjustments", "fs_adjust", CANVAS_FORMAT),
            Pass::Bend => ("bend", "fs_bend", CANVAS_FORMAT),
            Pass::BendInto => ("bend into", "fs_bend_into", WORK_FORMAT),
            Pass::Shrink => ("full shrink", "fs_shrink", WORK_FORMAT),
            Pass::PixelateMap => ("full pixelate", "fs_pixelate_map", WORK_FORMAT),
            Pass::AdjustWork => ("full adjustments", "fs_adjust_work", WORK_FORMAT),
            Pass::AverageX => ("full average across", "fs_average_x", WORK_FORMAT),
            Pass::AverageY => ("full average down", "fs_average_y", CANVAS_FORMAT),
            Pass::MixBack => ("full mix back", "fs_mix_back", CANVAS_FORMAT),
        }
    }
}

/// The effects' shaders.
const SOURCE: &str = include_str!("shaders/effects.wgsl");

/// The effects' pipelines on a device, and the textures their passes share. Each pipeline is made
/// as its pass is first drawn, its shaders' module with the first of them: a canvas showing no
/// effect makes none (a tablet's GPU took long over all of them as a canvas opened).
pub(crate) struct EffectPasses {
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    module: Option<wgpu::ShaderModule>,
    /// Each pass's pipeline, in the order of [`Pass::ALL`], once made.
    pipelines: [Option<wgpu::RenderPipeline>; 12],
    made: ShadersMade,
    /// How the textures copied into are made (see `stale.rs`).
    pub(crate) new: NewTextures,
    /// What a group worked on at full size lays, drawn that large, and the two textures its
    /// passes go between.
    full: Option<Tex>,
    work: [Option<Tex>; 2],
    /// Every pass's numbers of a render, each in a slot of its own.
    params: wgpu::Buffer,
    capacity: u64,
    next: u64,
    /// The second texture passes draw into and from: at least as large as the frame worked on.
    scratch: Option<Tex>,
    /// Each row's painted span, a pixel wide and at least as tall as the frame.
    spans: Option<Tex>,
    /// The box round what is painted, in two pixels.
    corners: Tex,
    /// The render that last ran effects.
    used: u64,
}

impl EffectPasses {
    pub(crate) fn new(device: &wgpu::Device) -> EffectPasses {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effects"),
            // (a bend's corners are placed by the box and the picture's size)
            entries: &[
                texture_entry(0),
                wgpu::BindGroupLayoutEntry { visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ..texture_entry(1) },
                uniform_entry(2, wgpu::ShaderStages::VERTEX_FRAGMENT, true, size_of::<Fx>() as u64),
            ],
        });
        EffectPasses {
            pipeline_layout: crate::pipeline_layout(device, "effects", &layout),
            module: None,
            pipelines: Default::default(),
            made: ShadersMade::default(),
            full: None,
            new: NewTextures::on(device),
            work: [None, None],
            layout,
            params: params(device, 16),
            capacity: 16,
            next: 0,
            scratch: None,
            spans: None,
            corners: tex_of(
                device,
                "effect box",
                (2, 1),
                CANVAS_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
            ),
            used: 0,
        }
    }

    /// The shader modules and pipelines made so far.
    pub(crate) fn made(&self) -> ShadersMade {
        self.made
    }

    /// The pipeline of `pass`, made now if it wasn't yet.
    fn pipeline(&mut self, device: &wgpu::Device, pass: Pass) -> wgpu::RenderPipeline {
        let slot = pass as usize;
        if let Some(Some(made)) = self.pipelines.get(slot) {
            return made.clone();
        }
        let made = &mut self.made;
        let module: &wgpu::ShaderModule =
            self.module.get_or_insert_with(|| crate::module(device, "effects", SOURCE, made));
        let (label, fs, format) = pass.drawn();
        let pipeline = match pass {
            Pass::Bend => bend_pipeline(device, (module, &self.pipeline_layout), ("vs_bend", fs), format, made),
            Pass::BendInto => {
                bend_pipeline(device, (module, &self.pipeline_layout), ("vs_bend_into", fs), format, made)
            }
            _ => crate::pipeline(
                device,
                label,
                (module, &self.pipeline_layout),
                ("vs_full", fs),
                format,
                None,
                wgpu::PrimitiveTopology::TriangleList,
                made,
            ),
        };
        if let Some(kept) = self.pipelines.get_mut(slot) {
            *kept = Some(pipeline.clone());
        }
        pipeline
    }

    /// Every pass's pipeline made now (as each would be when first drawn).
    pub(crate) fn ready_all(&mut self, device: &wgpu::Device) {
        for pass in Pass::ALL {
            self.pipeline(device, pass);
        }
    }

    /// A render begins: its passes' numbers from the first slot, and the shared textures let go
    /// of when no frame has had effects for a while.
    pub(crate) fn begin(&mut self, renders: u64) {
        self.next = 0;
        if self.used + KEPT_RENDERS < renders {
            self.let_go();
        }
    }

    /// Lets go of the shared textures (made again when next wanted).
    pub(crate) fn let_go(&mut self) {
        self.scratch = None;
        self.spans = None;
        self.full = None;
        self.work = [None, None];
    }

    /// The bytes the shared textures take.
    pub(crate) fn bytes(&self) -> u64 {
        let work: u64 = self.work.iter().map(|t| bytes_of(t, 8)).sum();
        bytes_of(&self.scratch, 4) + bytes_of(&self.spans, 4) + bytes_of(&self.full, 4) + work
    }

    /// One pass through `pipeline` from `src` (with `bounds`) into `dst`, over `area` of it (its
    /// left, top, width and height; the rest cleared), with numbers `fx`.
    fn pass(
        &mut self,
        ends: (&wgpu::Device, &wgpu::Queue),
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        views: (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView),
        fx: Fx,
        area: [u32; 4],
    ) {
        self.pass_through(ends, encoder, pipeline, views, (fx, None), area);
    }

    /// As [`EffectPasses::pass`], with a bend's triangles' corners drawn where `corners` are
    /// given (nothing where there are none).
    fn pass_through(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        (src, bounds, dst): (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView),
        (fx, corners): (Fx, Option<&[BendVertex]>),
        area: [u32; 4],
    ) {
        let corners = corners.map(|c| {
            (!c.is_empty()).then(|| {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("bend"),
                    size: size_of_val(c) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&buffer, 0, bytemuck::cast_slice(c));
                (buffer, c.len() as u32)
            })
        });
        queue.write_buffer(&self.params, self.next * PARAMS_STRIDE, bytemuck::bytes_of(&fx));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effect"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(bounds) },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.params,
                        offset: 0,
                        size: NonZeroU64::new(size_of::<Fx>() as u64),
                    }),
                },
            ],
        });
        let [x, y, w, h] = area;
        let mut rp = crate::begin(encoder, "effect", dst, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
        rp.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
        rp.set_scissor_rect(x, y, w, h);
        rp.set_pipeline(pipeline);
        rp.set_bind_group(0, &group, &[(self.next * PARAMS_STRIDE) as u32]);
        match &corners {
            Some(Some((buffer, n))) => {
                rp.set_vertex_buffer(0, buffer.slice(..));
                rp.draw(0..*n, 0..1);
            }
            Some(None) => {}
            None => rp.draw(0..3, 0..1),
        }
        self.next += 1;
    }

    /// Room for `slots` more passes' numbers.
    fn room(&mut self, device: &wgpu::Device, slots: u64) {
        if self.next + slots > self.capacity {
            // (the passes drawn so far keep the buffer they were given)
            self.capacity = (self.next + slots).next_power_of_two();
            self.params = params(device, self.capacity);
            self.next = 0;
        }
    }

    /// The box round what the picture in `view` (`w` × `h`) paints, in its pixels (none: nothing
    /// painted): found by two passes and read back, what is drawn so far sent to the GPU first.
    pub(crate) fn painted_box(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        (w, h): (u32, u32),
        renders: u64,
    ) -> Result<Option<[i32; 4]>, String> {
        self.used = renders;
        self.room(device, 2);
        if self.spans.as_ref().is_none_or(|t| t.texture.height() < h) {
            self.spans = Some(tex(device, "effect rows", (1, h.div_ceil(GROW) * GROW)));
        }
        let (Some(spans), corners) = (self.spans.as_ref().map(|t| t.view.clone()), self.corners.view.clone()) else {
            return Err("no texture for the rows".into());
        };
        let fx = Fx { size: [w as f32, h as f32, 0.0, 0.0], ..Fx::default() };
        let rows = self.pipeline(device, Pass::Rows);
        self.pass((device, queue), encoder, &rows, (view, &corners, &spans), fx, [0, 0, 1, h]);
        let bounds = self.pipeline(device, Pass::Bounds);
        self.pass((device, queue), encoder, &bounds, (&spans, &spans, &corners), fx, [0, 0, 2, 1]);
        crate::submit_so_far(device, queue, encoder);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("effect box"),
            size: u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut copy = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("effect box") });
        copy.copy_texture_to_buffer(
            self.corners.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
                    rows_per_image: Some(1),
                },
            },
            extent(2, 1),
        );
        let done = queue.submit([copy.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        crate::wait_for(device, done, crate::WAIT_LONGEST, || false)?;
        rx.recv_timeout(crate::WAIT_LONGEST).map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
        let read = buffer.slice(..8).get_mapped_range().map_err(|e| e.to_string())?;
        let two = |i: usize| {
            i32::from(read.get(i).copied().unwrap_or(0)) | (i32::from(read.get(i + 1).copied().unwrap_or(0)) << 8)
        };
        let found = [two(0), two(2), two(4), two(6)];
        drop(read);
        buffer.unmap();
        Ok((found[2] > found[0] && found[3] > found[1]).then_some(found))
    }

    /// The texture a group worked on at full size is drawn in made at least `size` big.
    pub(crate) fn full_target(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        self.full = Some(at_least(device, self.full.take(), "effect full", size, CANVAS_FORMAT));
    }

    /// That texture (see [`EffectPasses::full_target`]).
    pub(crate) fn full(&self) -> Option<(&wgpu::Texture, &wgpu::TextureView)> {
        self.full.as_ref().map(|t| (&t.texture, &t.view))
    }

    /// Runs `effects` over a group's picture drawn at full size (in the texture [`full_target`]
    /// gave, as `work` sizes it) with the processor's sums: made that little smaller, each effect
    /// over it there, and the result averaged back (or, worked on no larger than the layer's
    /// pixels, mixed back: see [`FullWork::averaged`]) into `dst`, the group's own picture, whose
    /// top left corner lies at `corner` of the layer's pixels.
    ///
    /// [`full_target`]: EffectPasses::full_target
    pub(crate) fn run_full(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        encoder: &mut wgpu::CommandEncoder,
        work: &FullWork,
        effects: &[EffectKind],
        (dst, corner): (&wgpu::TextureView, (i32, i32)),
        renders: u64,
    ) {
        self.used = renders;
        self.room(device, effects.len() as u64 + 3);
        let (w, h) = work.size;
        let placed = (work.placed.width(), work.placed.height());
        // (averaged back across into one of them first)
        let wide = if work.averaged() { w.max(placed.0) } else { w };
        for slot in &mut self.work {
            *slot = Some(at_least(device, slot.take(), "effect work", (wide, h), WORK_FORMAT));
        }
        let [Some(a), Some(b)] = self.work.each_ref().map(|t| t.as_ref().map(|t| t.view.clone())) else { return };
        let Some(full) = self.full.as_ref().map(|t| t.view.clone()) else { return };
        let views = [a, b];
        let corners = self.corners.view.clone();
        let ends = (device, queue);
        let (mut at, whole) = (0, [0, 0, w, h]);
        let view = |i: usize| views.get(i % 2).unwrap_or(&corners);
        let fx = Fx {
            a: [work.drawn.0 as f32 / w as f32, work.drawn.1 as f32 / h as f32, 0.0, 0.0],
            size: [work.drawn.0 as f32, work.drawn.1 as f32, 0.0, 0.0],
            ..Fx::default()
        };
        let shrink = self.pipeline(device, Pass::Shrink);
        self.pass(ends, encoder, &shrink, (&full, &corners, view(at)), fx, whole);
        at = self.worked_on(ends, encoder, effects, ((w, h), work.scale), (&views, at));
        let (dx, dy) = ((work.placed.x0 - corner.0).max(0) as u32, (work.placed.y0 - corner.1).max(0) as u32);
        if !work.averaged() {
            let (a, size) = ([work.scale, w as f32, h as f32, 0.0], [0.0, 0.0, dx as f32, dy as f32]);
            let back = Fx { a, size, ..Fx::default() };
            let pipeline = self.pipeline(device, Pass::MixBack);
            self.pass(ends, encoder, &pipeline, (view(at), &corners, dst), back, [dx, dy, placed.0, placed.1]);
            return;
        }
        let across = Fx { a: [work.scale, w as f32, 0.0, 0.0], ..Fx::default() };
        let pipeline = self.pipeline(device, Pass::AverageX);
        self.pass(ends, encoder, &pipeline, (view(at), &corners, view(at + 1)), across, [0, 0, placed.0, h]);
        let (a, size) = ([work.scale, h as f32, 0.0, 0.0], [0.0, 0.0, dx as f32, dy as f32]);
        let down = Fx { a, size, ..Fx::default() };
        let pipeline = self.pipeline(device, Pass::AverageY);
        self.pass(ends, encoder, &pipeline, (view(at + 1), &corners, dst), down, [dx, dy, placed.0, placed.1]);
    }

    /// Runs `effects` (pixelates and adjustments) over a working picture `size` big at `scale`
    /// pixels per layer pixel, from `views[at % 2]` on, each pass into the other of the two; where
    /// the result lies.
    fn worked_on(
        &mut self,
        ends: (&wgpu::Device, &wgpu::Queue),
        encoder: &mut wgpu::CommandEncoder,
        effects: &[EffectKind],
        ((w, h), scale): ((u32, u32), f32),
        (views, mut at): (&[wgpu::TextureView; 2], usize),
    ) -> usize {
        let corners = self.corners.view.clone();
        let whole = [0, 0, w, h];
        let size = [w as f32, h as f32, 0.0, 0.0];
        for kind in effects {
            let (src, dst) = (views.get(at % 2).unwrap_or(&corners), views.get((at + 1) % 2).unwrap_or(&corners));
            match kind {
                EffectKind::Pixelate { cell_size, pivot } => {
                    let cell = *cell_size as f32 * scale;
                    let Some((cols, rows)) = render::pixelate_maps((w as usize, h as usize), cell, *pivot) else {
                        continue;
                    };
                    let maps = self.maps(ends, &cols, &rows);
                    let pipeline = self.pipeline(ends.0, Pass::PixelateMap);
                    let fx = Fx { size, ..Fx::default() };
                    self.pass(ends, encoder, &pipeline, (src, &maps, dst), fx, whole);
                }
                EffectKind::Adjustments { hue, saturation, brightness, contrast } => {
                    let a = [*hue, *saturation, *brightness, *contrast];
                    let pipeline = self.pipeline(ends.0, Pass::AdjustWork);
                    let fx = Fx { a, size, ..Fx::default() };
                    self.pass(ends, encoder, &pipeline, (src, &corners, dst), fx, whole);
                }
                _ => continue,
            }
            at += 1;
        }
        at
    }

    /// Runs `effects` over a symbol frame's composite in `texture` (`view` its view) as the
    /// processor runs them over a picture within `cap` pixels a side (see [`render::smaller_work`]
    /// and, under a perspective or a warp, [`render::bent_work`]): the box they work over (`over`,
    /// or else the box round what it paints, read back) taken, and when that is larger than `cap`
    /// allows (or the bend carries it past), made
    /// smaller to the processor's sizes, the effects run there (the bend drawn from that picture
    /// into another, that much smaller again where the processor draws it so) and the result mixed
    /// back in its place; else run in place (see [`EffectPasses::run`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_within(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        encoder: &mut wgpu::CommandEncoder,
        (texture, view): (&wgpu::Texture, &wgpu::TextureView),
        (effects, over): (&[EffectKind], Option<IRect>),
        cap: u32,
        renders: u64,
    ) -> Result<(), String> {
        let size = (texture.width(), texture.height());
        let painted = match over {
            Some(told) => told,
            None => match self.painted_box((device, queue), encoder, view, size, renders)? {
                Some([x0, y0, x1, y1]) => IRect::new(x0, y0, x1, y1),
                None => return Ok(()),
            },
        };
        let (x0, y0) = (painted.x0, painted.y0);
        let limit = IRect::from_size(size.0, size.1);
        let bends = effects.iter().any(|k| matches!(k, EffectKind::Perspective(_) | EffectKind::Warp(_)));
        let planned = if bends {
            render::bent_work(painted, effects, cap, limit).map(|b| {
                let (first, size, scale, placed) = (b.first, b.size, b.scale, b.placed);
                (render::SmallerWork { painted, first, size, scale, placed }, Some(b))
            })
        } else {
            render::smaller_work(painted, cap, limit).map(|w| (w, None))
        };
        let Some((work, bent)) = planned else {
            self.run(device, queue, encoder, (texture, view), (effects, over), renders);
            return Ok(());
        };
        self.used = renders;
        self.room(device, effects.len() as u64 + 3);
        let (first, (w, h)) = (work.first, work.size);
        let (bw, bh) = bent.as_ref().map_or((0, 0), |b| b.bent);
        for slot in &mut self.work {
            let room = (first.0.max(w).max(bw), first.1.max(h).max(bh));
            *slot = Some(at_least(device, slot.take(), "effect work", room, WORK_FORMAT));
        }
        let [Some(a), Some(b)] = self.work.each_ref().map(|t| t.as_ref().map(|t| t.view.clone())) else {
            return Err("no textures to work in".into());
        };
        let views = [a, b];
        let corners = self.corners.view.clone();
        let ends = (device, queue);
        let (pw, ph) = (painted.width(), painted.height());
        // made smaller to the working size, then by the two pixels (each as the processor does)
        let fx = Fx {
            a: [pw as f32 / first.0 as f32, ph as f32 / first.1 as f32, 0.0, 0.0],
            size: [pw as f32, ph as f32, x0 as f32, y0 as f32],
            ..Fx::default()
        };
        let shrink = self.pipeline(device, Pass::Shrink);
        let [one, other] = &views;
        self.pass(ends, encoder, &shrink, (view, &corners, one), fx, [0, 0, first.0, first.1]);
        let mut at = 0;
        if first != (w, h) {
            let fx = Fx {
                a: [first.0 as f32 / w as f32, first.1 as f32 / h as f32, 0.0, 0.0],
                size: [first.0 as f32, first.1 as f32, 0.0, 0.0],
                ..Fx::default()
            };
            self.pass(ends, encoder, &shrink, (one, &corners, other), fx, [0, 0, w, h]);
            at = 1;
        }
        at = self.worked_on(ends, encoder, effects, ((w, h), work.scale), (&views, at));
        // the bend drawn from that picture into the other, as the processor draws it
        let (scale, (ox, oy), (w, h)) = match &bent {
            Some(b) => {
                let (src, dst) = (views.get(at % 2).unwrap_or(&corners), views.get((at + 1) % 2).unwrap_or(&corners));
                let size = [b.bent.0 as f32, b.bent.1 as f32, 0.0, 0.0];
                let fx = Fx { a: [w as f32, h as f32, 0.0, 0.0], size, ..Fx::default() };
                let tris = bend_vertices(b.tris.clone());
                let pipeline = self.pipeline(device, Pass::BendInto);
                let area = [0, 0, b.bent.0, b.bent.1];
                self.pass_through(ends, encoder, &pipeline, (src, &corners, dst), (fx, Some(&tris)), area);
                at += 1;
                (b.bent_scale, (b.origin.x, b.origin.y), b.bent)
            }
            None => (work.scale, (x0 as f32, y0 as f32), (w, h)),
        };
        let placed = work.placed;
        let back = Fx { a: [scale, w as f32, h as f32, 0.0], size: [0.0, 0.0, ox, oy], ..Fx::default() };
        let pipeline = self.pipeline(device, Pass::MixBack);
        let area = [placed.x0 as u32, placed.y0 as u32, placed.width(), placed.height()];
        self.pass(ends, encoder, &pipeline, (views.get(at % 2).unwrap_or(&corners), &corners, view), back, area);
        Ok(())
    }

    /// A texture of the pixels each column (`cols`, its first row) and each row (`rows`, its
    /// second) shows under a pixelate, each a whole number in two bytes.
    fn maps(&self, ends: (&wgpu::Device, &wgpu::Queue), cols: &[usize], rows: &[usize]) -> wgpu::TextureView {
        let n = cols.len().max(rows.len()).max(1);
        let mut bytes = vec![0u8; n * 2 * 4];
        for (line, map) in bytes.chunks_mut(n * 4).zip([cols, rows]) {
            for (px, v) in line.chunks_mut(4).zip(map) {
                if let Some(two) = px.get_mut(..2) {
                    two.copy_from_slice(&[(v & 255) as u8, ((v >> 8) & 255) as u8]);
                }
            }
        }
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let desc = desc_of("pixelate maps", (n as u32, 2), CANVAS_FORMAT, usage);
        let t = shown(self.new.texture(ends, &desc));
        self.new.write(ends.1, t.texture.as_image_copy(), &bytes, n as u32 * 4, extent(n as u32, 2));
        t.view
    }

    /// The shared textures made large enough for a frame `w` × `h`, and room for `slots` more
    /// passes' numbers.
    fn ready(&mut self, (device, queue): (&wgpu::Device, &wgpu::Queue), (w, h): (u32, u32), slots: u64) {
        let most = device.limits().max_texture_dimension_2d;
        let grown = |v: u32| (v.div_ceil(GROW) * GROW).min(most).max(v);
        let (sw, sh) = self.scratch.as_ref().map_or((0, 0), |t| (t.texture.width(), t.texture.height()));
        if sw < w || sh < h {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST;
            let size = (grown(w).max(sw), grown(h).max(sh));
            let desc = desc_of("effect scratch", size, CANVAS_FORMAT, usage);
            self.scratch = Some(shown(self.new.texture((device, queue), &desc)));
        }
        if self.spans.as_ref().is_none_or(|t| t.texture.height() < h) {
            self.spans = Some(tex(device, "effect rows", (1, grown(h))));
        }
        if self.next + slots > self.capacity {
            // (the passes drawn so far keep the buffer they were given)
            self.capacity = (self.next + slots).next_power_of_two();
            self.params = params(device, self.capacity);
            self.next = 0;
        }
    }

    /// Runs `effects` over the frame composited in `texture` (`view` its view), in place, over the
    /// box `over` of it (none: the box round what it paints); `renders` the render's number.
    pub(crate) fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        (texture, view): (&wgpu::Texture, &wgpu::TextureView),
        (effects, over): (&[EffectKind], Option<IRect>),
        renders: u64,
    ) {
        let steps = steps(effects);
        if steps.is_empty() {
            return;
        }
        let (w, h) = (texture.width(), texture.height());
        self.used = renders;
        // (the box round what the frame paints, for the effects laid from it)
        let told = over.map_or([0.0; 4], |b| [b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32]);
        let boxed = over.is_none() && steps.iter().any(|s| matches!(s, Step::Pixelate(_) | Step::Bend(_)));
        let found = boxed.then(|| (self.pipeline(device, Pass::Rows), self.pipeline(device, Pass::Bounds)));
        let pipelines: Vec<wgpu::RenderPipeline> = steps
            .iter()
            .map(|step| {
                let pass = match step {
                    Step::Pixelate(_) => Pass::Pixelate,
                    Step::Adjust(_) => Pass::Adjust,
                    Step::Bend(_) => Pass::Bend,
                };
                self.pipeline(device, pass)
            })
            .collect();
        self.ready((device, queue), (w, h), steps.len() as u64 + 2);
        let (Some(scratch), Some(spans)) = (self.scratch.as_ref(), self.spans.as_ref()) else { return };
        let size = [w as f32, h as f32, 0.0, 0.0];
        let mut next = self.next;
        let mut pass = |encoder: &mut wgpu::CommandEncoder,
                        pipeline: &wgpu::RenderPipeline,
                        (src, bounds, dst): (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView),
                        (a, corners): ([f32; 4], Option<&[BendVertex]>),
                        (pw, ph): (u32, u32)| {
            queue.write_buffer(&self.params, next * PARAMS_STRIDE, bytemuck::bytes_of(&Fx { a, size, over: told }));
            // a bend's corners, in a buffer of their own (none where it has no triangle to draw)
            let corners = corners.map(|c| {
                (!c.is_empty()).then(|| {
                    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("bend"),
                        size: size_of_val(c) as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    queue.write_buffer(&buffer, 0, bytemuck::cast_slice(c));
                    (buffer, c.len() as u32)
                })
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("effect"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(bounds) },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.params,
                            offset: 0,
                            size: NonZeroU64::new(size_of::<Fx>() as u64),
                        }),
                    },
                ],
            });
            let mut rp = crate::begin(encoder, "effect", dst, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
            rp.set_viewport(0.0, 0.0, pw as f32, ph as f32, 0.0, 1.0);
            rp.set_scissor_rect(0, 0, pw, ph);
            rp.set_pipeline(pipeline);
            rp.set_bind_group(0, &group, &[(next * PARAMS_STRIDE) as u32]);
            match &corners {
                Some(Some((buffer, n))) => {
                    rp.set_vertex_buffer(0, buffer.slice(..));
                    rp.draw(0..*n, 0..1);
                }
                // (a bend without a triangle: nothing shows, as the processor draws nothing)
                Some(None) => {}
                None => rp.draw(0..3, 0..1),
            }
            next += 1;
        };
        // the box round what the frame paints, for the effects laid from it
        if let Some((rows, bounds)) = &found {
            pass(encoder, rows, (view, &self.corners.view, &spans.view), ([0.0; 4], None), (1, h));
            pass(encoder, bounds, (&spans.view, &spans.view, &self.corners.view), ([0.0; 4], None), (2, 1));
        }
        // each effect from one texture into the other, the last into the frame's own: an odd
        // count starts from a copy of it
        let mut from_scratch = steps.len() % 2 == 1;
        if from_scratch {
            self.new.copy(encoder, texture.as_image_copy(), scratch.texture.as_image_copy(), extent(w, h));
        }
        for (step, pipeline) in steps.iter().zip(&pipelines) {
            let (src, dst) = if from_scratch { (&scratch.view, view) } else { (view, &scratch.view) };
            let numbers = match step {
                Step::Pixelate(a) | Step::Adjust(a) => (*a, None),
                Step::Bend(corners) => ([0.0; 4], Some(corners.as_slice())),
            };
            pass(encoder, pipeline, (src, &self.corners.view, dst), numbers, (w, h));
            from_scratch = !from_scratch;
        }
        self.next = next;
    }
}

/// The pipeline laying a bend's triangles (see [`BendVertex`]) into a frame's picture, each over
/// those laid before it.
fn bend_pipeline(
    device: &wgpu::Device,
    (module, layout): (&wgpu::ShaderModule, &wgpu::PipelineLayout),
    (vs, fs): (&str, &str),
    format: wgpu::TextureFormat,
    made: &mut ShadersMade,
) -> wgpu::RenderPipeline {
    made.pipelines += 1;
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bend"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<BendVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x3, 2 => Float32x3],
            })],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn params(device: &wgpu::Device, capacity: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("effect params"),
        size: PARAMS_STRIDE * capacity.max(1),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
