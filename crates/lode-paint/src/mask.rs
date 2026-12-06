//! `mask-image` groups (CSS Masking 1 §6): the layers of a mask are rasterized one by one,
//! turned into coverage (the alpha, or the luminance times the alpha), combined with
//! `mask-composite` from the bottom layer up, and the result multiplies the masked group.
//!
//! Lodestone has gradient sources only; a `none` layer is a transparent black layer. Painting
//! areas (`mask-clip`) and image placement (`mask-origin`, `-size`, `-position`, `-repeat`) are
//! resolved when the display list is built, with the background code. Memory and time are
//! bounded: a group over [`MAX_MASK_PIXELS`] pixels, or one that would take the frame's mask
//! work past [`MAX_MASK_WORK`], paints nothing (never unmasked content), and a layer paints at
//! most [`MAX_MASK_TILES`] tiles of its image.

use lode_css::MaskComposite;
use tiny_skia::{Pixmap, Transform};

use crate::{ColorStop, CornerRadii, GradientDraw, GradientShape, Rect, Tiling};

/// Largest masked group, in pixels (4096 x 4096): coverage needs 4 bytes per pixel and every
/// layer is rasterized into one scratch surface of the same size.
pub const MAX_MASK_PIXELS: u64 = 1 << 24;

/// Pixel passes (group pixels times mask layers with an image) one frame may spend on masks.
pub const MAX_MASK_WORK: u64 = 1 << 28;

/// Most tiles of one mask layer's image that are painted; beyond it only the first tile paints.
pub const MAX_MASK_TILES: usize = 4096;

/// The gradient image of one mask layer, placed like a background gradient layer.
#[derive(Clone, Debug, PartialEq)]
pub struct MaskGradient {
    /// The painting area (`mask-clip`), rounded by `radii`; `None` is `no-clip`: the whole
    /// group.
    pub rect: Option<Rect>,
    pub radii: CornerRadii,
    /// The first tile and how it repeats.
    pub tile: Rect,
    pub tiling: Tiling,
    pub shape: GradientShape,
    pub repeat: bool,
    pub stops: Vec<ColorStop>,
}

/// One mask layer, in a [`crate::DisplayItem::PushMask`] top-most first.
#[derive(Clone, Debug, PartialEq)]
pub struct MaskLayer {
    /// `mask-mode: luminance` (else the alpha is used).
    pub luminance: bool,
    /// How the layer combines with the ones below it; ignored for the last layer.
    pub composite: MaskComposite,
    /// `None` is a transparent black layer.
    pub gradient: Option<MaskGradient>,
}

/// Luminance-to-alpha coefficients (`feColorMatrix` `luminanceToAlpha`).
const LUMA: [f32; 3] = [0.2125, 0.7154, 0.0721];

/// Fills `cov` with the coverage (0 to 1) of `layer`; `scratch` is a transparent pixmap the size
/// of the group that is used (and left dirty). `view` is the group's rectangle in document px.
fn layer_coverage(
    layer: &MaskLayer,
    scratch: &mut Pixmap,
    ts: Transform,
    view: Rect,
    cov: &mut [f32],
) {
    let Some(g) = &layer.gradient else {
        cov.fill(0.0);
        return;
    };
    scratch.fill(tiny_skia::Color::TRANSPARENT);
    GradientDraw {
        rect: g.rect.unwrap_or(view),
        tile: g.tile,
        tiling: g.tiling,
        radii: &g.radii,
        shape: g.shape,
        repeat: g.repeat,
        stops: &g.stops,
        flat: 1.0,
        max_tiles: MAX_MASK_TILES,
    }
    .draw(scratch, ts);
    for (c, px) in cov.iter_mut().zip(scratch.data().chunks_exact(4)) {
        // Premultiplied: the luminance of the premultiplied colour is luminance times alpha.
        *c = if layer.luminance {
            (LUMA[0] * f32::from(px[0]) + LUMA[1] * f32::from(px[1]) + LUMA[2] * f32::from(px[2]))
                / 255.0
        } else {
            f32::from(px[3]) / 255.0
        }
        .clamp(0.0, 1.0);
    }
}

/// `source` combined with the already composed layers `dest` (Compositing 1 §5.1 on the
/// coverage values).
fn combine(op: MaskComposite, source: f32, dest: f32) -> f32 {
    match op {
        MaskComposite::Add => source + dest - source * dest,
        MaskComposite::Subtract => source * (1.0 - dest),
        MaskComposite::Intersect => source * dest,
        MaskComposite::Exclude => source * (1.0 - dest) + dest * (1.0 - source),
    }
}

/// Multiplies every pixel of `pm` by the mask made of `layers`. `ts` maps document px to the
/// pixels of `pm`, `view` is the pixmap's rectangle in document px. A mask that cannot be
/// allocated clears the pixmap (nothing is painted unmasked).
pub(crate) fn apply(pm: &mut Pixmap, layers: &[MaskLayer], ts: Transform, view: Rect) {
    let n = pm.width() as usize * pm.height() as usize;
    let scratch = Pixmap::new(pm.width(), pm.height());
    let (Some(mut scratch), true) = (scratch, !layers.is_empty()) else {
        pm.fill(tiny_skia::Color::TRANSPARENT);
        return;
    };
    let mut acc = vec![0.0f32; n];
    let mut cov = vec![0.0f32; n];
    // The bottom layer first; each layer above combines with what is below it.
    for (i, layer) in layers.iter().enumerate().rev() {
        layer_coverage(layer, &mut scratch, ts, view, &mut cov);
        if i + 1 == layers.len() {
            acc.copy_from_slice(&cov);
        } else {
            for (a, &s) in acc.iter_mut().zip(&cov) {
                *a = combine(layer.composite, s, *a);
            }
        }
    }
    for (px, &m) in pm.data_mut().chunks_exact_mut(4).zip(&acc) {
        let m = (m.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        match m {
            255 => {}
            0 => px.copy_from_slice(&[0; 4]),
            m => {
                for c in px.iter_mut() {
                    *c = ((u32::from(*c) * m + 127) / 255) as u8;
                }
            }
        }
    }
}
