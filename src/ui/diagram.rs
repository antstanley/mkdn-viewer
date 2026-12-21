use gpui::{
    AnyElement, Bounds, Context, Corners, CursorStyle, FontWeight, MouseButton, MouseDownEvent,
    PinchEvent, Pixels, Point, ScrollEvent, SharedString, canvas, div, img, point,
    prelude::*, px, size,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use crate::svg_render::{RenderedSvg, take_evicted_tile_images};
use crate::theme::{ThemeMode, ThemePalette, TypeScale};
use crate::ui::ViewerView;

pub const MIN_ZOOM: f32 = 0.10;
pub const MAX_ZOOM: f32 = 4.0;
pub const ZOOM_STEP: f32 = 1.25;
/// Zoom levels that ⌘+ / ⌘- step through in the standalone SVG and image viewer.
pub const ZOOM_PRESETS: [f32; 12] = [
    0.10, 0.25, 0.33, 0.50, 0.67, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0,
];
/// Preset buttons shown in the standalone viewer header.
const PRESET_BUTTONS: [f32; 4] = [0.25, 0.5, 1.0, 2.0];
pub const STANDALONE_SVG: &str = "standalone-svg";
pub const STANDALONE_IMAGE: &str = "standalone-image";
const COMPACT_LARGE_H: f32 = 540.0;
const EXPANDED_H: f32 = 760.0;
const MIN_CANVAS_H: f32 = 180.0;
const INITIAL_PAD: f32 = 24.0;

#[derive(Clone, Debug)]
pub struct DiagramViewportState {
    /// Explicit zoom level (`None` = smart automatic initial zoom).
    pub zoom: Option<f32>,
    /// Translation of diagram origin `(0, 0)` in viewport CSS pixels.
    pub pan: Point<f32>,
    /// True once the user has interacted (zoomed, panned, or clicked Fit/100%).
    pub user_controlled: bool,
    /// Taller workspace height toggle for deep diagram inspection.
    pub expanded: bool,
    /// Last prepainted screen bounds of the viewport canvas for cursor-centered zooming.
    pub last_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The viewport fills the whole content pane (standalone SVG and image files) and
    /// opens fitted to it.
    pub fill: bool,
}

impl DiagramViewportState {
    pub fn filling() -> Self {
        Self {
            fill: true,
            ..Self::default()
        }
    }
}

impl Default for DiagramViewportState {
    fn default() -> Self {
        Self {
            zoom: None,
            pan: Point { x: 0.0, y: 0.0 },
            user_controlled: false,
            expanded: false,
            last_bounds: Rc::new(Cell::new(Bounds::default())),
            fill: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ActiveDiagramDrag {
    pub diagram_id: String,
    pub start_mouse: Point<Pixels>,
    pub start_pan: Point<f32>,
    pub diagram_w: f32,
    pub diagram_h: f32,
    pub viewport_w: f32,
    pub viewport_h: f32,
    pub zoom: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct EffectiveViewport {
    pub zoom: f32,
    pub pan: Point<f32>,
    pub viewport_w: f32,
    pub viewport_h: f32,
    pub fit_zoom: f32,
}

/// Computes the natural initial zoom, viewport height, and initial pan for a diagram.
///
/// Small/medium diagrams fit cleanly centered; large diagrams (such as wide sequence diagrams)
/// open at crisp 100% readable scale anchored at top-left so text is immediately legible.
pub fn compute_initial_layout(
    dw: f32,
    dh: f32,
    vw: f32,
    expanded: bool,
) -> (f32, f32, Point<f32>) {
    let dw = dw.max(1.0);
    let dh = dh.max(1.0);
    let vw = vw.max(260.0);
    let inner_w = (vw - INITIAL_PAD * 2.0).max(180.0);
    let fit_w = (inner_w / dw).min(1.0);

    // Case 1: fits comfortably at 1:1
    if dw <= inner_w && dh <= COMPACT_LARGE_H - INITIAL_PAD * 2.0 {
        let vh = if expanded {
            EXPANDED_H
        } else {
            (dh + INITIAL_PAD * 2.0).clamp(MIN_CANVAS_H, COMPACT_LARGE_H)
        };
        let pan = Point {
            x: (vw - dw) * 0.5,
            y: (vh - dh) * 0.5,
        };
        return (1.0, vh, pan);
    }

    // Case 2: moderately wide — gentle downscale (>= 72%) keeps text crisp & whole diagram visible
    if fit_w >= 0.72 && dh * fit_w <= COMPACT_LARGE_H - INITIAL_PAD * 2.0 {
        let vh = if expanded {
            EXPANDED_H
        } else {
            (dh * fit_w + INITIAL_PAD * 2.0).clamp(220.0, COMPACT_LARGE_H)
        };
        let pan = Point {
            x: (vw - dw * fit_w) * 0.5,
            y: (vh - dh * fit_w) * 0.5,
        };
        return (fit_w, vh, pan);
    }

    // Case 3: large/wide/tall diagram — open at 100% native readable size, hugging short
    // horizontal diagrams vertically so wide flowcharts don't have wasted vertical void.
    let vh = if expanded {
        EXPANDED_H
    } else {
        (dh + INITIAL_PAD * 2.0 + 36.0).clamp(240.0, COMPACT_LARGE_H)
    };
    let pan = Point {
        x: if dw <= vw {
            (vw - dw) * 0.5
        } else {
            INITIAL_PAD
        },
        y: if dh <= vh - 32.0 {
            (vh - 24.0 - dh) * 0.5
        } else {
            INITIAL_PAD
        },
    };
    (1.0, vh, pan)
}

/// The next preset zoom level above (or below) `zoom`.
pub fn next_preset(zoom: f32, zoom_in: bool) -> f32 {
    let next = if zoom_in {
        ZOOM_PRESETS.iter().copied().find(|&z| z > zoom * 1.01)
    } else {
        ZOOM_PRESETS.iter().rev().copied().find(|&z| z < zoom * 0.99)
    };
    next.unwrap_or(if zoom_in { MAX_ZOOM } else { MIN_ZOOM })
}

/// Viewport height used before a filling viewport has been measured.
const FILL_FALLBACK_H: f32 = 600.0;

fn resolve_fill_viewport(
    state: &DiagramViewportState,
    dw: f32,
    dh: f32,
    fallback_vw: f32,
) -> EffectiveViewport {
    let measured = state.last_bounds.get();
    let vw = Some(f32::from(measured.size.width))
        .filter(|w| *w > 120.0)
        .unwrap_or(fallback_vw.max(320.0));
    let vh = Some(f32::from(measured.size.height))
        .filter(|h| *h > 120.0)
        .unwrap_or(FILL_FALLBACK_H);
    let fit_zoom = compute_fit_zoom(dw, dh, vw, vh);
    // Open fitted to the pane, but never enlarge a small graphic beyond 100%.
    let zoom = state
        .zoom
        .unwrap_or(fit_zoom.min(1.0))
        .clamp(MIN_ZOOM, MAX_ZOOM);
    let pan = if state.user_controlled {
        clamp_pan(state.pan, dw, dh, zoom, vw, vh)
    } else {
        Point {
            x: (vw - dw * zoom) * 0.5,
            y: (vh - dh * zoom) * 0.5,
        }
    };
    EffectiveViewport {
        zoom,
        pan,
        viewport_w: vw,
        viewport_h: vh,
        fit_zoom,
    }
}

pub fn compute_fit_zoom(dw: f32, dh: f32, vw: f32, vh: f32) -> f32 {
    let inner_w = (vw - INITIAL_PAD * 2.0).max(120.0);
    let inner_h = (vh - INITIAL_PAD * 2.0).max(120.0);
    let zx = inner_w / dw.max(1.0);
    let zy = inner_h / dh.max(1.0);
    zx.min(zy).clamp(MIN_ZOOM, 2.0)
}

pub fn clamp_pan(
    pan: Point<f32>,
    dw: f32,
    dh: f32,
    zoom: f32,
    vw: f32,
    vh: f32,
) -> Point<f32> {
    let sw = dw * zoom;
    let sh = dh * zoom;
    let pad = 48.0;

    let x = if sw + 32.0 <= vw {
        let min_x = 16.0;
        let max_x = (vw - sw - 16.0).max(min_x);
        pan.x.clamp(min_x, max_x)
    } else {
        let min_x = vw - sw - pad;
        let max_x = pad;
        pan.x.clamp(min_x, max_x)
    };

    let y = if sh + 32.0 <= vh {
        let min_y = 16.0;
        let max_y = (vh - sh - 16.0).max(min_y);
        pan.y.clamp(min_y, max_y)
    } else {
        let min_y = vh - sh - pad;
        let max_y = pad;
        pan.y.clamp(min_y, max_y)
    };

    Point { x, y }
}

pub fn resolve_effective_viewport(
    state: Option<&DiagramViewportState>,
    dw: f32,
    dh: f32,
    fallback_vw: f32,
) -> EffectiveViewport {
    if let Some(state) = state.filter(|s| s.fill) {
        return resolve_fill_viewport(state, dw, dh, fallback_vw);
    }
    let expanded = state.is_some_and(|s| s.expanded);
    let measured_vw = state
        .map(|s| f32::from(s.last_bounds.get().size.width))
        .filter(|w| *w > 120.0)
        .unwrap_or(fallback_vw.max(320.0));

    let (initial_zoom, base_vh, initial_pan) = compute_initial_layout(dw, dh, measured_vw, expanded);
    let zoom = state
        .and_then(|s| s.zoom)
        .unwrap_or(initial_zoom)
        .clamp(MIN_ZOOM, MAX_ZOOM);

    // If the user zooms into a compact diagram, smoothly expand its viewport up to 540px
    let viewport_h = if expanded {
        EXPANDED_H
    } else if zoom > initial_zoom * 1.04 {
        base_vh.max((dh * zoom + INITIAL_PAD * 2.0).min(COMPACT_LARGE_H))
    } else {
        base_vh
    };

    let raw_pan = match state {
        Some(s) if s.user_controlled => s.pan,
        _ => initial_pan,
    };
    let pan = clamp_pan(raw_pan, dw, dh, zoom, measured_vw, viewport_h);
    let fit_zoom = compute_fit_zoom(dw, dh, measured_vw, viewport_h);

    EffectiveViewport {
        zoom,
        pan,
        viewport_w: measured_vw,
        viewport_h,
        fit_zoom,
    }
}

pub fn canvas_backdrop_color(mode: ThemeMode, is_mermaid: bool, pal: &ThemePalette) -> gpui::Hsla {
    if is_mermaid {
        match mode {
            ThemeMode::Light => gpui::rgb(0xFAF7F0).into(),
            ThemeMode::Dark => gpui::rgb(0x1B231F).into(),
        }
    } else {
        pal.surface_card
    }
}

/// Renders the compact zoom/fit/expand control bar placed on the right side of a diagram header.
#[allow(clippy::too_many_arguments)]
pub fn render_zoom_controls(
    diagram_id: &str,
    dw: f32,
    dh: f32,
    fallback_vw: f32,
    eff: EffectiveViewport,
    is_expanded: bool,
    fill: bool,
    pal: &ThemePalette,
    sc: TypeScale,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let btn_font = (sc.sm - 1.5).max(11.5);
    let pct_label = format!("{:.0}%", eff.zoom * 100.0);

    let id_out = diagram_id.to_string();
    let id_reset = diagram_id.to_string();
    let id_in = diagram_id.to_string();
    let id_fit = diagram_id.to_string();
    let id_exp = diagram_id.to_string();

    let is_fit = (eff.zoom - eff.fit_zoom).abs() < 0.025 && eff.fit_zoom < 0.99;
    let is_100 = (eff.zoom - 1.0).abs() < 0.025;

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        // Segmented [ - | 100% | + ] zoom pill
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .rounded(px(5.0))
                .border_1()
                .border_color(pal.border)
                .bg(pal.surface_card)
                .overflow_hidden()
                .child(
                    div()
                        .id(SharedString::from(format!("diag-zout-{diagram_id}")))
                        .cursor_pointer()
                        .px(px(7.0))
                        .py(px(3.0))
                        .border_r_1()
                        .border_color(pal.border_subtle)
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_size(px(btn_font))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_secondary)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.diagram_zoom_by(
                                &id_out,
                                1.0 / ZOOM_STEP,
                                None,
                                None,
                                dw,
                                dh,
                                fallback_vw,
                                cx,
                            );
                        }))
                        .child("−"),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("diag-z100-{diagram_id}")))
                        .cursor_pointer()
                        .min_w(px(44.0))
                        .text_center()
                        .px(px(6.0))
                        .py(px(3.0))
                        .border_r_1()
                        .border_color(pal.border_subtle)
                        .bg(if is_100 {
                            pal.surface_active
                        } else {
                            pal.surface_card
                        })
                        .hover(|s| s.bg(pal.surface_hover))
                        .font_family(pal.mono_font)
                        .text_size(px((btn_font - 0.5).max(11.0)))
                        .text_color(if is_100 {
                            pal.text_heading
                        } else {
                            pal.text_secondary
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.diagram_reset_100(&id_reset, dw, dh, fallback_vw, cx);
                        }))
                        .child(pct_label),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("diag-zin-{diagram_id}")))
                        .cursor_pointer()
                        .px(px(7.0))
                        .py(px(3.0))
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_size(px(btn_font))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_secondary)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.diagram_zoom_by(
                                &id_in,
                                ZOOM_STEP,
                                None,
                                None,
                                dw,
                                dh,
                                fallback_vw,
                                cx,
                            );
                        }))
                        .child("+"),
                ),
        )
        // Fit button
        .child(
            div()
                .id(SharedString::from(format!("diag-fit-{diagram_id}")))
                .cursor_pointer()
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(if is_fit {
                    pal.border_strong
                } else {
                    pal.border
                })
                .bg(if is_fit {
                    pal.surface_active
                } else {
                    pal.surface_card
                })
                .hover(|s| s.bg(pal.surface_hover))
                .text_size(px(btn_font))
                .text_color(if is_fit {
                    pal.text_heading
                } else {
                    pal.text_secondary
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.diagram_fit(&id_fit, dw, dh, fallback_vw, cx);
                }))
                .child("Fit"),
        )
        // Preset zoom levels (standalone viewer)
        .when(fill, |el| {
            el.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(pal.border)
                    .bg(pal.surface_card)
                    .overflow_hidden()
                    .children(PRESET_BUTTONS.iter().enumerate().map(|(i, &level)| {
                        let id = diagram_id.to_string();
                        let active = (eff.zoom - level).abs() < 0.005;
                        div()
                            .id(SharedString::from(format!("diag-preset-{i}-{diagram_id}")))
                            .cursor_pointer()
                            .px(px(7.0))
                            .py(px(3.0))
                            .when(i + 1 < PRESET_BUTTONS.len(), |el| {
                                el.border_r_1().border_color(pal.border_subtle)
                            })
                            .bg(if active {
                                pal.surface_active
                            } else {
                                pal.surface_card
                            })
                            .hover(|s| s.bg(pal.surface_hover))
                            .text_size(px(btn_font))
                            .text_color(if active {
                                pal.text_heading
                            } else {
                                pal.text_secondary
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.diagram_set_zoom(&id, level, dw, dh, fallback_vw, cx);
                            }))
                            .child(format!("{:.0}%", level * 100.0))
                    })),
            )
        })
        // Expand / Compact workspace button
        .when(!fill, |el| el.child(
            div()
                .id(SharedString::from(format!("diag-exp-{diagram_id}")))
                .cursor_pointer()
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(if is_expanded {
                    pal.border_strong
                } else {
                    pal.border
                })
                .bg(if is_expanded {
                    pal.surface_active
                } else {
                    pal.surface_card
                })
                .hover(|s| s.bg(pal.surface_hover))
                .text_size(px(btn_font))
                .text_color(if is_expanded {
                    pal.text_heading
                } else {
                    pal.text_secondary
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.diagram_toggle_expand(&id_exp, cx);
                }))
                .child(if is_expanded { "Compact" } else { "Expand" }),
        ))
        .into_any_element()
}

/// What a zoom viewport displays.
pub enum ViewportContent {
    /// A vector graphic, rasterized per viewport tile at the current zoom.
    Svg(Arc<RenderedSvg>),
    /// A raster image file with its natural size in pixels.
    Image(std::path::PathBuf),
}

/// Renders an interactive, Retina-sharp vector SVG/Mermaid viewport supporting:
/// - Click-and-drag 2D panning
/// - Trackpad pinch-to-zoom & ⌘+Scroll zoom centered on the cursor
/// - Double-click toggle between 100% and Fit
#[allow(clippy::too_many_arguments)]
pub fn render_zoomable_svg_canvas(
    diagram_id: &str,
    graphic: Arc<RenderedSvg>,
    state: Option<&DiagramViewportState>,
    is_dragging: bool,
    fallback_vw: f32,
    is_mermaid: bool,
    pal: &ThemePalette,
    sc: TypeScale,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let (dw, dh) = (graphic.logical_width, graphic.logical_height);
    render_zoom_viewport(
        diagram_id,
        dw,
        dh,
        ViewportContent::Svg(graphic),
        state,
        is_dragging,
        fallback_vw,
        canvas_backdrop_color(pal.mode, is_mermaid, pal),
        pal,
        sc,
        cx,
    )
}

/// A pannable, zoomable viewport for an SVG or raster image of logical size `dw × dh`.
///
/// A filling viewport (see [`DiagramViewportState::fill`]) takes all remaining height in
/// its flex column, and plain scrolling pans the graphic instead of the page.
#[allow(clippy::too_many_arguments)]
pub fn render_zoom_viewport(
    diagram_id: &str,
    dw: f32,
    dh: f32,
    content: ViewportContent,
    state: Option<&DiagramViewportState>,
    is_dragging: bool,
    fallback_vw: f32,
    backdrop: gpui::Hsla,
    pal: &ThemePalette,
    sc: TypeScale,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let eff = resolve_effective_viewport(state, dw, dh, fallback_vw);
    let fill = state.is_some_and(|s| s.fill);
    let bounds_cell = state
        .map(|s| s.last_bounds.clone())
        .unwrap_or_else(|| Rc::new(Cell::new(Bounds::default())));

    let can_pan = dw * eff.zoom > eff.viewport_w - 8.0 || dh * eff.zoom > eff.viewport_h - 8.0;

    let id_down = diagram_id.to_string();
    let id_scroll = diagram_id.to_string();
    let id_pinch = diagram_id.to_string();
    let bounds_measure = bounds_cell.clone();
    let bounds_down = bounds_cell.clone();
    let bounds_scroll = bounds_cell.clone();
    let bounds_pinch = bounds_cell;

    let pan = eff.pan;
    let zoom = eff.zoom;

    // Records the viewport's screen bounds for cursor-anchored zooming. A filling
    // viewport sizes its graphic from these, so it redraws once when they change.
    let measure = canvas(
        move |bounds, window, _cx| {
            let previous = bounds_measure.replace(bounds);
            if fill && previous.size != bounds.size {
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();

    let graphic: AnyElement = match content {
        ViewportContent::Svg(graphic) => canvas(
            |bounds, _window, _cx| bounds,
            move |bounds, _, window, _cx| {
                // Reclaim any evicted tile textures from the GPU sprite atlas
                for stale in take_evicted_tile_images() {
                    let _ = window.drop_image(stale);
                }

                let vw = f32::from(bounds.size.width).max(1.0);
                let vh = f32::from(bounds.size.height).max(1.0);
                let dpr = window.scale_factor();

                if let Ok(Some(tile)) = graphic.render_viewport(vw, vh, pan.x, pan.y, zoom, dpr) {
                    let img_bounds = Bounds {
                        origin: bounds.origin
                            + point(px(pan.x + tile.origin_x), px(pan.y + tile.origin_y)),
                        size: size(px(tile.width), px(tile.height)),
                    };
                    let _ = window.paint_image(
                        bounds,
                        img_bounds,
                        Corners::default(),
                        tile.image,
                        0,
                        false,
                    );
                }
            },
        )
        .size_full()
        .into_any_element(),
        ViewportContent::Image(path) => div()
            .absolute()
            .left(px(pan.x))
            .top(px(pan.y))
            .w(px(dw * zoom))
            .h(px(dh * zoom))
            .child(img(path).size_full())
            .into_any_element(),
    };

    let mut container = div()
        .id(SharedString::from(format!("diag-viewport-{diagram_id}")))
        .relative()
        .w_full()
        .map(|el| {
            if fill {
                el.flex_1().min_h(px(0.0))
            } else {
                el.h(px(eff.viewport_h))
            }
        })
        .bg(backdrop)
        .overflow_hidden()
        .cursor(if is_dragging {
            CursorStyle::ClosedHand
        } else {
            CursorStyle::OpenHand
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                let cur_bounds = bounds_down.get();
                this.diagram_mouse_down(
                    &id_down,
                    event,
                    cur_bounds,
                    dw,
                    dh,
                    fallback_vw,
                    cx,
                );
            }),
        )
        .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
            let delta = event.delta.pixel_delta(px(24.0));
            if event.modifiers.platform || event.modifiers.control {
                let dy = f32::from(delta.y);
                if dy.abs() > 0.01 {
                    let factor = (1.0 + dy * 0.0045).clamp(0.75, 1.35);
                    let cur_bounds = bounds_scroll.get();
                    let anchor = Some(point(
                        f32::from(event.position.x - cur_bounds.origin.x),
                        f32::from(event.position.y - cur_bounds.origin.y),
                    ));
                    this.diagram_zoom_by(
                        &id_scroll,
                        factor,
                        anchor,
                        Some(cur_bounds),
                        dw,
                        dh,
                        fallback_vw,
                        cx,
                    );
                    cx.stop_propagation();
                }
            } else if fill {
                this.diagram_pan_by(
                    &id_scroll,
                    point(f32::from(delta.x), f32::from(delta.y)),
                    dw,
                    dh,
                    fallback_vw,
                    cx,
                );
                cx.stop_propagation();
            }
        }))
        .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
            if event.delta.abs() > 0.0005 {
                let factor = (1.0 + event.delta).clamp(0.65, 1.5);
                let cur_bounds = bounds_pinch.get();
                let anchor = Some(point(
                    f32::from(event.position.x - cur_bounds.origin.x),
                    f32::from(event.position.y - cur_bounds.origin.y),
                ));
                this.diagram_zoom_by(
                    &id_pinch,
                    factor,
                    anchor,
                    Some(cur_bounds),
                    dw,
                    dh,
                    fallback_vw,
                    cx,
                );
                cx.stop_propagation();
            }
        }))
        .child(measure)
        .child(graphic);

    // Subtle bottom-right interaction hint pill
    let hint_text = if fill {
        "Scroll or drag to pan · Pinch, ⌘+Scroll or ⌘+/⌘− to zoom · ⌘0 100% · ⌘9 Fit"
    } else if can_pan {
        "Drag to pan · Pinch or ⌘+Scroll to zoom · Double-click Fit / 100%"
    } else {
        "Pinch or ⌘+Scroll to zoom · Drag to pan"
    };
    container = container.child(
        div()
            .absolute()
            .bottom(px(8.0))
            .right(px(10.0))
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(5.0))
            .bg(pal.surface_code_header)
            .border_1()
            .border_color(pal.border_subtle)
            .font_family(pal.ui_font)
            .text_size(px((sc.sm - 2.5).max(10.5)))
            .text_color(pal.text_muted)
            .child(hint_text),
    );

    container.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huge_diagram_opens_at_readable_100_percent_anchored_top_left() {
        let (zoom, vh, pan) = compute_initial_layout(3200.0, 1800.0, 880.0, false);
        assert_eq!(zoom, 1.0);
        assert_eq!(vh, COMPACT_LARGE_H);
        assert_eq!(pan.x, INITIAL_PAD);
        assert_eq!(pan.y, INITIAL_PAD);

        // Wide but short horizontal flowchart hugs height cleanly instead of leaving tall empty space
        let (f_zoom, f_vh, f_pan) = compute_initial_layout(1477.0, 199.0, 880.0, false);
        assert_eq!(f_zoom, 1.0);
        assert!(f_vh < 310.0 && f_vh >= 240.0);
        assert_eq!(f_pan.x, INITIAL_PAD);
    }

    #[test]
    fn small_diagram_opens_centered_at_100_percent() {
        let (zoom, vh, pan) = compute_initial_layout(500.0, 240.0, 880.0, false);
        assert_eq!(zoom, 1.0);
        assert!((vh - 288.0).abs() < 1.0);
        assert!((pan.x - 190.0).abs() < 1.0);
        assert!((pan.y - 24.0).abs() < 1.0);
    }

    #[test]
    fn pan_clamping_keeps_large_diagram_accessible_without_losing_edges() {
        let far_left = clamp_pan(Point { x: -10000.0, y: -10000.0 }, 2000.0, 1400.0, 1.5, 800.0, 540.0);
        assert!((far_left.x - (800.0 - 3000.0 - 48.0)).abs() < 0.5);
        assert!((far_left.y - (540.0 - 2100.0 - 48.0)).abs() < 0.5);

        let far_right = clamp_pan(Point { x: 10000.0, y: 10000.0 }, 2000.0, 1400.0, 1.5, 800.0, 540.0);
        assert!((far_right.x - 48.0).abs() < 0.5);
        assert!((far_right.y - 48.0).abs() < 0.5);
    }
}
