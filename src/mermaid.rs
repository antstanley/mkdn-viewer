use anyhow::{Result, anyhow};
use merman::svg::{
    DeterministicTextMeasurer, HostMeasurementResult, HostTextMeasurement,
    HostTextMeasurementRequest, HostTextMeasurer, MeasurementProfileId, TextMeasurementOperation,
    TextMeasurementPhase, TextMeasurementPolicy, TextMeasurementProfileIdentity, TextMeasurer,
};
use merman::theme::{Appearance, BuiltinPreset, Color, ThemeDocument, ThemeSelection};
use merman::{OperationControl, RenderOutput, RenderRequest, Renderer};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use crate::svg_render::{RenderedSvg, render_svg_bytes};
use crate::theme::ThemeMode;

/// Bespoke Merman Theme v2 document matching our Paper & Pencil HB2 (Light)
/// and Blackboard & Chalk (Dark) aesthetics with crisp, high-legibility SF Pro typography.
const PAPER_CHALK_THEME_JSON: &str = r##"{
  "schema_version": 2,
  "id": "mkdn-paper-chalk",
  "name": "Paper & Chalkboard",
  "description": "Warm rag paper with crisp HB2 graphite ink in light mode and dark slate blackboard with high-contrast chalk in dark mode.",
  "category": "art",
  "default_appearance": "light",
  "typography": {
    "sans": [
      "System Font",
      "SF Pro Text",
      "Helvetica Neue",
      "sans-serif"
    ],
    "mono": [
      "Nordwand Mono",
      "SF Mono",
      "Menlo",
      "monospace"
    ],
    "serif": [
      "System Font",
      "SF Pro Text",
      "Helvetica Neue",
      "sans-serif"
    ],
    "body_family": "sans",
    "title_family": "sans",
    "code_family": "mono",
    "base_size_px": 16.0,
    "title_weight": 700,
    "label_weight": 600
  },
  "form": {
    "density": "airy",
    "radius": 10,
    "container_radius": 14,
    "stroke_width": 1.75,
    "connector_width": 1.8,
    "edge_style": "sketch",
    "marker_style": "open",
    "edge_label_bg": "pill",
    "chart": {
      "gridlines": true,
      "bar_radius": 6,
      "line_markers": true,
      "pie_gap_px": 2,
      "pie_opacity": 0.94
    }
  },
  "appearances": {
    "light": {
      "seed": {
        "canvas": "#FAF7F0",
        "surface": "#F3EEE2",
        "ink": "#252420",
        "accent": "#1F5478",
        "callout": "#F6ECCF"
      },
      "roles": {
        "surface.container": "#ECE6D5",
        "surface.emphasis": "#E2EDF4",
        "stroke.border": "#48453E",
        "stroke.connector": "#2B2A26",
        "stroke.guide": "#C4BA9F",
        "text.muted": "#524E46",
        "text.callout": "#5A3A09"
      },
      "canvas": {
        "textures": [
          {
            "kind": "dots",
            "step_px": 22,
            "radius_px": 0.75,
            "color": "#B8B09E",
            "opacity": 0.22
          }
        ]
      },
      "elevation": {
        "kind": "layered_stack",
        "layers": [
          {
            "dx": 2.0,
            "dy": 2.0,
            "blur": 0,
            "color": "#D4CCBA",
            "opacity": 0.7
          }
        ]
      },
      "data": {
        "ink": [
          "#1F5478",
          "#825114",
          "#2C6242",
          "#8E342D",
          "#5A416D",
          "#3B3934",
          "#1F6270",
          "#74511D"
        ],
        "fill": [
          "#D2E4F0",
          "#F4E2B0",
          "#CDE6D3",
          "#F0CFCB",
          "#E1D5EB",
          "#E4DEC8",
          "#CBE4E8",
          "#F2DCBE"
        ],
        "fill_ink": "#201F1C"
      }
    },
    "dark": {
      "seed": {
        "canvas": "#1B231F",
        "surface": "#27352E",
        "ink": "#F4F7F0",
        "accent": "#95D4F0",
        "callout": "#3C351E"
      },
      "roles": {
        "surface.container": "#151C18",
        "surface.emphasis": "#223A44",
        "stroke.border": "#A5B8AC",
        "stroke.connector": "#DFE6DE",
        "stroke.guide": "#45594E",
        "text.muted": "#C5D0C8",
        "text.callout": "#FDE9A6"
      },
      "canvas": {
        "textures": [
          {
            "kind": "dots",
            "step_px": 22,
            "radius_px": 0.75,
            "color": "#5C6D63",
            "opacity": 0.18
          }
        ]
      },
      "elevation": {
        "kind": "layered_stack",
        "layers": [
          {
            "dx": 2.0,
            "dy": 2.0,
            "blur": 0,
            "color": "#0B100D",
            "opacity": 0.75
          }
        ]
      },
      "data": {
        "ink": [
          "#95D4F0",
          "#F7D882",
          "#9DE0AF",
          "#F5A49C",
          "#D1B8F2",
          "#DCE3DC",
          "#82DBE0",
          "#F7C699"
        ],
        "fill": [
          "#213C4A",
          "#4E4322",
          "#203E2C",
          "#4D2727",
          "#3A2C4D",
          "#303E36",
          "#1F4042",
          "#4D3724"
        ],
        "fill_ink": "#F7FAF3"
      }
    }
  }
}"##;

#[derive(Clone)]
pub struct RenderedMermaid {
    #[allow(dead_code)]
    pub svg_markup: String,
    pub graphic: Arc<RenderedSvg>,
    pub diagram_kind: String,
}

static LIGHT_RENDERER: OnceLock<Renderer> = OnceLock::new();
static DARK_RENDERER: OnceLock<Renderer> = OnceLock::new();
static MERMAID_CACHE: OnceLock<Mutex<HashMap<u64, Result<Arc<RenderedMermaid>, String>>>> =
    OnceLock::new();

/// Operation-aware width measurer calibrated for SF Pro Semibold (`System Font` @ weight 600).
///
/// Scales ONLY horizontal width measurements so labels never overflow actor boxes, note boxes,
/// or edge-label pills, while declining vertical height / y-offset operations (`Ok(None)`) so
/// Merman's built-in deterministic measurer computes exact proportional box heights.
struct SfProTextMeasurer {
    width_scale: f64,
}

impl HostTextMeasurer for SfProTextMeasurer {
    fn measure(&self, req: HostTextMeasurementRequest<'_>) -> HostMeasurementResult {
        let base = DeterministicTextMeasurer::default();
        let scale = self.width_scale;
        match req.operation {
            TextMeasurementOperation::ComputedLength
            | TextMeasurementOperation::SimpleBBoxWidth
            | TextMeasurementOperation::RawBBoxWidth
            | TextMeasurementOperation::TspanBBoxWidth
            | TextMeasurementOperation::WrapProbeBBoxWidth
            | TextMeasurementOperation::BoundingClientRectWidth
            | TextMeasurementOperation::CanvasMeasureTextWidth => {
                let m = base.measure(req.text, req.style);
                Ok(Some(HostTextMeasurement::Length(m.width * scale)))
            }
            TextMeasurementOperation::Measure
            | TextMeasurementOperation::Wrapped
            | TextMeasurementOperation::MermaidCalculateTextDimensions => {
                let mut m = base.measure_wrapped(
                    req.text,
                    req.style,
                    req.max_width.map(|w| (w / scale).max(16.0)),
                    req.wrap_mode,
                );
                m.width *= scale;
                Ok(Some(HostTextMeasurement::Metrics(m)))
            }
            TextMeasurementOperation::WrappedWithRawWidth => {
                let raw = base.measure(req.text, req.style).width * scale;
                let mut m = base.measure_wrapped(
                    req.text,
                    req.style,
                    req.max_width.map(|w| (w / scale).max(16.0)),
                    req.wrap_mode,
                );
                m.width *= scale;
                Ok(Some(HostTextMeasurement::WrappedWithRawWidth {
                    metrics: m,
                    raw_width: Some(raw),
                }))
            }
            // Delegate vertical heights, baseline y-offsets, and horizontal overhang extents
            // directly to Merman's built-in deterministic fallback.
            TextMeasurementOperation::TspanBBoxHeight
            | TextMeasurementOperation::SimpleBBoxHeight
            | TextMeasurementOperation::RawBBoxHeight
            | TextMeasurementOperation::HtmlLineHeight
            | TextMeasurementOperation::CreateTextBBoxYOffset
            | TextMeasurementOperation::CreateTextMiddleBBoxYOffset
            | TextMeasurementOperation::RawBBoxYOffset
            | TextMeasurementOperation::RawMiddleBBoxYOffset
            | TextMeasurementOperation::RawHangingBBoxYOffset
            | TextMeasurementOperation::BBoxX
            | TextMeasurementOperation::BBoxXWithAsciiOverhang
            | TextMeasurementOperation::TitleBBoxX => Ok(None),
        }
    }
}

fn build_renderer(mode: ThemeMode) -> Renderer {
    let appearance = match mode {
        ThemeMode::Light => Appearance::Light,
        ThemeMode::Dark => Appearance::Dark,
    };
    let bg = match mode {
        ThemeMode::Light => Color::rgba(0xFA, 0xF7, 0xF0, 0xFF),
        ThemeMode::Dark => Color::rgba(0x1B, 0x23, 0x1F, 0xFF),
    };

    let theme_selection = serde_json::from_str::<ThemeDocument>(PAPER_CHALK_THEME_JSON)
        .ok()
        .and_then(|doc| ThemeSelection::document(doc, Some(appearance)).ok())
        .unwrap_or_else(|| ThemeSelection::preset(BuiltinPreset::Sketch, Some(appearance)))
        .with_background(bg);

    let mut builder = Renderer::builder()
        .with_native_theme(theme_selection)
        .with_background(bg);

    if let Ok(profile_id) = MeasurementProfileId::new("mkdn-sfpro-semibold") {
        if let Ok(identity) = TextMeasurementProfileIdentity::new(profile_id, "2") {
            let measurer = Arc::new(SfProTextMeasurer { width_scale: 1.24 });
            let policy =
                TextMeasurementPolicy::host_display(identity, measurer, TextMeasurementPhase::ALL);
            builder = builder.with_text_measurement_policy(policy);
        }
    }

    builder.build().unwrap_or_else(|_| Renderer::new())
}

fn renderer_for(mode: ThemeMode) -> &'static Renderer {
    match mode {
        ThemeMode::Light => LIGHT_RENDERER.get_or_init(|| build_renderer(ThemeMode::Light)),
        ThemeMode::Dark => DARK_RENDERER.get_or_init(|| build_renderer(ThemeMode::Dark)),
    }
}

fn mermaid_cache() -> &'static Mutex<HashMap<u64, Result<Arc<RenderedMermaid>, String>>> {
    MERMAID_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_key(source: &str, mode: ThemeMode) -> u64 {
    let mut h = DefaultHasher::new();
    source.hash(&mut h);
    mode.hash(&mut h);
    h.finish()
}

/// Detects the Mermaid diagram type label from its source header for display badges.
pub fn detect_diagram_label(source: &str) -> String {
    for line in source.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        let first = t.split_whitespace().next().unwrap_or("mermaid");
        return match first {
            "flowchart" | "graph" => "Flowchart".to_string(),
            "sequenceDiagram" => "Sequence Diagram".to_string(),
            "classDiagram" | "classDiagram-v2" => "Class Diagram".to_string(),
            "stateDiagram" | "stateDiagram-v2" => "State Diagram".to_string(),
            "erDiagram" => "ER Diagram".to_string(),
            "gantt" => "Gantt Chart".to_string(),
            "pie" => "Pie Chart".to_string(),
            "gitGraph" => "Git Graph".to_string(),
            "mindmap" => "Mindmap".to_string(),
            "timeline" => "Timeline".to_string(),
            "journey" => "User Journey".to_string(),
            "quadrantChart" => "Quadrant Chart".to_string(),
            "xychart-beta" | "xychart" => "XY Chart".to_string(),
            "sankey-beta" | "sankey" => "Sankey Diagram".to_string(),
            "kanban" => "Kanban Board".to_string(),
            "packet-beta" | "packet" => "Packet Diagram".to_string(),
            "architecture-beta" | "architecture" => "Architecture".to_string(),
            "block-beta" | "block" => "Block Diagram".to_string(),
            "C4Context" | "C4Container" | "C4Component" | "C4Dynamic" | "C4Deployment" => {
                "C4 Diagram".to_string()
            }
            "requirementDiagram" => "Requirements".to_string(),
            "radar-beta" | "radar" => "Radar Chart".to_string(),
            "treemap-beta" | "treemap" => "Treemap".to_string(),
            "venn-beta" | "venn" => "Venn Diagram".to_string(),
            other => format!("Mermaid ({other})"),
        };
    }
    "Mermaid Diagram".to_string()
}

/// Renders a Mermaid diagram source block into a theme-matched resvg-compatible SVG and HiDPI
/// `RenderImage`, cached by `(source, theme_mode)`.
pub fn render_mermaid(source: &str, mode: ThemeMode) -> Result<Arc<RenderedMermaid>> {
    let key = cache_key(source, mode);
    if let Ok(guard) = mermaid_cache().lock() {
        if let Some(entry) = guard.get(&key) {
            return match entry {
                Ok(val) => Ok(val.clone()),
                Err(msg) => Err(anyhow!("{msg}")),
            };
        }
    }

    let result = render_mermaid_uncached(source, mode);
    let cache_entry = match &result {
        Ok(val) => Ok(val.clone()),
        Err(err) => Err(err.to_string()),
    };

    if let Ok(mut guard) = mermaid_cache().lock() {
        if guard.len() > 128 {
            guard.clear();
        }
        guard.insert(key, cache_entry);
    }

    result
}

fn render_with_renderer(renderer: &Renderer, source: &str) -> Result<String> {
    let req = RenderRequest::document(
        source,
        OperationControl::new(),
        renderer.default_svg_request(),
    );
    match renderer.render(req) {
        Ok(RenderOutput::Document(Some(doc))) => Ok(doc.svg().to_string()),
        Ok(_) => Err(anyhow!("no Mermaid diagram detected")),
        Err(err) => Err(anyhow!("{err}")),
    }
}

fn render_mermaid_uncached(source: &str, mode: ThemeMode) -> Result<Arc<RenderedMermaid>> {
    let renderer = renderer_for(mode);
    // Use RenderRequest::document so merman emits a resvg-compatible SVG (converting HTML labels to native SVG <text>!)
    let svg_markup = render_with_renderer(renderer, source)
        .or_else(|_| render_with_renderer(&Renderer::new(), source))
        .map_err(|err| anyhow!("Mermaid render error: {err}"))?;

    let graphic = render_svg_bytes(svg_markup.as_bytes(), mode, None)?;
    let diagram_kind = detect_diagram_label(source);

    Ok(Arc::new(RenderedMermaid {
        svg_markup,
        graphic,
        diagram_kind,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_flowchart_sequence_and_er_diagrams_in_both_themes() {
        let diagrams = [
            "flowchart LR\n  A[Paper] -->|Pencil HB2| B{GPUI}\n  B --> C[Blackboard]",
            "sequenceDiagram\n  User->>App: Open Markdown\n  App-->>User: Render at 120fps",
            "erDiagram\n  NOTE ||--o{ TAG : has\n  NOTE { string title }",
            "stateDiagram-v2\n  [*] --> Light\n  Light --> Dark : Cmd+Shift+T",
            "pie title Widths\n  \"80ch\" : 25\n  \"100ch\" : 40\n  \"120ch\" : 20\n  \"Full\" : 15",
        ];

        for src in diagrams {
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                let rendered = render_mermaid(src, mode)
                    .unwrap_or_else(|e| panic!("failed for {mode:?} / {src}: {e}"));
                assert!(rendered.svg_markup.contains("<svg"));
                assert!(rendered.graphic.logical_width > 10.0);
                assert!(rendered.graphic.logical_height > 10.0);
            }
        }
    }

    #[test]
    fn sequence_diagram_notes_keep_compact_proportional_height() {
        let seq = r#"sequenceDiagram
    participant Client as Client Browser
    participant Edge as CloudFront Edge
    participant Auth as Auth Service
    participant Store as Object Store
    Note over Client,Edge: Long single-line note spanning multiple participants to verify note height stays proportional
    Client->>Edge: GET /api/v1/session
    Edge->>Auth: Validate bearer JWT token
    Note right of Auth: Token signature verified against cached JWKS keyset
    Auth-->>Edge: 200 OK (claims)
    Edge->>Store: Fetch encrypted object
    Store-->>Client: Stream response payload"#;

        let rendered = render_mermaid(seq, ThemeMode::Dark).expect("sequence diagram");
        // Previously a text-measurer bug returned text width for vertical height queries,
        // inflating this 6-step diagram past 1800px tall. Proper layout stays well under 900px.
        assert!(
            rendered.graphic.logical_height < 900.0,
            "unexpectedly inflated sequence height: {} x {}",
            rendered.graphic.logical_width,
            rendered.graphic.logical_height
        );
    }
}
