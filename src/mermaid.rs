use anyhow::{Result, anyhow};
use merman::svg::{
    DeterministicTextMeasurer, HostMeasurementResult, HostTextMeasurement,
    HostTextMeasurementRequest, HostTextMeasurer, MeasurementProfileId, TextMeasurementPhase,
    TextMeasurementPolicy, TextMeasurementProfileIdentity, TextMeasurementResultKind, TextMeasurer,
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
/// and Blackboard & Chalk (Dark) aesthetics with hand-drawn sketch connectors.
const PAPER_CHALK_THEME_JSON: &str = r##"{
  "schema_version": 2,
  "id": "mkdn-paper-chalk",
  "name": "Paper & Chalkboard",
  "description": "Warm rag paper with HB2 graphite pencil in light mode and classroom slate blackboard with pastel chalk in dark mode.",
  "category": "art",
  "default_appearance": "light",
  "typography": {
    "sans": [
      "Shantell Sans Normal",
      "Chalkboard SE",
      "Helvetica Neue",
      "sans-serif"
    ],
    "mono": [
      "Menlo",
      "SF Mono",
      "monospace"
    ],
    "serif": [
      "Iowan Old Style",
      "Georgia",
      "serif"
    ],
    "body_family": "sans",
    "title_family": "sans",
    "code_family": "mono",
    "base_size_px": 14.5,
    "title_weight": 700,
    "label_weight": 500
  },
  "form": {
    "density": "airy",
    "radius": 10,
    "container_radius": 14,
    "stroke_width": 1.6,
    "connector_width": 1.65,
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
        "surface": "#F6F2E8",
        "ink": "#3B3A36",
        "accent": "#2A5B7C",
        "callout": "#F6EEDD"
      },
      "roles": {
        "surface.container": "#EFEAD9",
        "surface.emphasis": "#E7EFF4",
        "stroke.border": "#57544D",
        "stroke.connector": "#3B3A36",
        "stroke.guide": "#D2C9B6",
        "text.muted": "#6E6A60",
        "text.callout": "#7A5312"
      },
      "canvas": {
        "textures": [
          {
            "kind": "dots",
            "step_px": 20,
            "radius_px": 0.85,
            "color": "#B8B09E",
            "opacity": 0.32
          }
        ]
      },
      "elevation": {
        "kind": "layered_stack",
        "layers": [
          {
            "dx": 2.5,
            "dy": 2.5,
            "blur": 0,
            "color": "#D4CCBA",
            "opacity": 0.8
          }
        ]
      },
      "data": {
        "ink": [
          "#2A5B7C",
          "#8B5A1B",
          "#366B4C",
          "#943D36",
          "#634A75",
          "#4A4842",
          "#286B78",
          "#7E5B24"
        ],
        "fill": [
          "#D4E4EE",
          "#F4E3B4",
          "#D1E6D6",
          "#F0D2CE",
          "#E3D8EC",
          "#E6E0D1",
          "#CFE5E8",
          "#F2DEC2"
        ],
        "fill_ink": "#2B2A26"
      }
    },
    "dark": {
      "seed": {
        "canvas": "#212A25",
        "surface": "#27322C",
        "ink": "#E7EAE3",
        "accent": "#8ECAE6",
        "callout": "#2D2A1D"
      },
      "roles": {
        "surface.container": "#19201C",
        "surface.emphasis": "#23343A",
        "stroke.border": "#9AA89F",
        "stroke.connector": "#CFD6CE",
        "stroke.guide": "#334139",
        "text.muted": "#9AA69D",
        "text.callout": "#F6DE99"
      },
      "canvas": {
        "textures": [
          {
            "kind": "dots",
            "step_px": 20,
            "radius_px": 0.85,
            "color": "#5C6D63",
            "opacity": 0.28
          }
        ]
      },
      "elevation": {
        "kind": "layered_stack",
        "layers": [
          {
            "dx": 2.5,
            "dy": 2.5,
            "blur": 0,
            "color": "#0D120F",
            "opacity": 0.78
          }
        ]
      },
      "data": {
        "ink": [
          "#8ECAE6",
          "#F2D27A",
          "#95D5A6",
          "#F09B93",
          "#C7AEE8",
          "#D0D8D1",
          "#7AD2D6",
          "#F2BE91"
        ],
        "fill": [
          "#223A46",
          "#483F22",
          "#213B2B",
          "#472626",
          "#362A47",
          "#2E3A33",
          "#203C3E",
          "#473423"
        ],
        "fill_ink": "#F2F5EE"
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

/// Scales deterministic width estimates slightly upward so hand-lettered fonts
/// (`Shantell Sans Normal` and `Chalkboard SE`) sit comfortably inside nodes and edge-label pills.
struct HandcraftedTextMeasurer {
    width_scale: f64,
}

impl HostTextMeasurer for HandcraftedTextMeasurer {
    fn measure(&self, req: HostTextMeasurementRequest<'_>) -> HostMeasurementResult {
        let base = DeterministicTextMeasurer::default();
        let scale = self.width_scale;
        match req.operation.required_result_kind() {
            TextMeasurementResultKind::Length => {
                let m = base.measure(req.text, req.style);
                Ok(Some(HostTextMeasurement::Length(m.width * scale)))
            }
            TextMeasurementResultKind::Metrics => {
                let mut m = base.measure_wrapped(
                    req.text,
                    req.style,
                    req.max_width.map(|w| (w / scale).max(16.0)),
                    req.wrap_mode,
                );
                m.width *= scale;
                Ok(Some(HostTextMeasurement::Metrics(m)))
            }
            TextMeasurementResultKind::WrappedWithRawWidth => {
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
            TextMeasurementResultKind::HorizontalExtents => Ok(None),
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
        ThemeMode::Dark => Color::rgba(0x21, 0x2A, 0x25, 0xFF),
    };

    let theme_json = match mode {
        ThemeMode::Light => PAPER_CHALK_THEME_JSON.to_string(),
        ThemeMode::Dark => PAPER_CHALK_THEME_JSON.replace(
            "\"Shantell Sans Normal\",\n      \"Chalkboard SE\"",
            "\"Chalkboard SE\",\n      \"Shantell Sans Normal\"",
        ),
    };

    let theme_selection = serde_json::from_str::<ThemeDocument>(&theme_json)
        .ok()
        .and_then(|doc| ThemeSelection::document(doc, Some(appearance)).ok())
        .unwrap_or_else(|| ThemeSelection::preset(BuiltinPreset::Sketch, Some(appearance)))
        .with_background(bg);

    let mut builder = Renderer::builder()
        .with_native_theme(theme_selection)
        .with_background(bg);

    if let Ok(profile_id) = MeasurementProfileId::new("mkdn-handcrafted") {
        if let Ok(identity) = TextMeasurementProfileIdentity::new(profile_id, "1") {
            let measurer = Arc::new(HandcraftedTextMeasurer { width_scale: 1.26 });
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
}
