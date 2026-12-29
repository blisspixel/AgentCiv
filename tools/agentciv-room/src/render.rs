//! Deterministic, self-contained ASCII and SVG room stills (#492).
//!
//! Renders the shared 20m x 20m room geometry, exit clearance, named landmarks,
//! worktable, authorized workshop props, and caller-visible personal drafts at
//! the exact `scene_version` without external URLs, scripts, or camera/presence state.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::{
    EXIT_CLEARANCE_X, EXIT_CLEARANCE_Y, ObjectScope, PrimitiveKind, ROOM_FORMAT, RoomError,
    RoomObject, RoomState, ThemeId, can_access_draft, validate_identifier, validate_tint,
};

const URL_SCHEMES: [&str; 5] = ["http://", "https://", "ftp://", "data:", "file://"];
const SVG_WIDTH: usize = 860;
const SVG_BASE_HEIGHT: usize = 620;
const MAP_X: f64 = 40.0;
const MAP_Y: f64 = 70.0;
const MAP_PX_PER_M: f64 = 24.0;

/// Supported still output formats for `RoomState::render` and the CLI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderFormat {
    Ascii,
    Svg,
}

impl RenderFormat {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ascii => "ascii",
            Self::Svg => "svg",
        }
    }

    pub fn from_str_id(raw: &str) -> Option<Self> {
        match raw {
            "ascii" => Some(Self::Ascii),
            "svg" => Some(Self::Svg),
            _ => None,
        }
    }
}

/// Deterministic, self-contained still produced at an exact room revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RenderedStill {
    pub format: RenderFormat,
    pub room_format: &'static str,
    pub theme: ThemeId,
    pub scene_version: u64,
    pub principal: String,
    pub descriptions_are_content_not_authority: bool,
    pub self_contained: bool,
    pub visible_object_ids: Vec<String>,
    pub content: String,
}

struct ThemePalette {
    bg: &'static str,
    floor: &'static str,
    grid: &'static str,
    panel: &'static str,
    border: &'static str,
    text: &'static str,
    muted: &'static str,
    exit_fill: &'static str,
    exit_stroke: &'static str,
    object_stroke: &'static str,
    ascii_floor: char,
}

fn palette_for(theme: ThemeId) -> ThemePalette {
    match theme {
        ThemeId::RainLitStation => ThemePalette {
            bg: "#0B132B",
            floor: "#1C2541",
            grid: "#2A3B63",
            panel: "#111C38",
            border: "#3A506B",
            text: "#F8FAFC",
            muted: "#CBD5E1",
            exit_fill: "#1E3A8A",
            exit_stroke: "#60A5FA",
            object_stroke: "#E2E8F0",
            ascii_floor: '.',
        },
        ThemeId::QuietObservatory => ThemePalette {
            bg: "#1C1917",
            floor: "#292524",
            grid: "#44403C",
            panel: "#231F1D",
            border: "#57534E",
            text: "#FAF5F0",
            muted: "#D6D3D1",
            exit_fill: "#365314",
            exit_stroke: "#A3E635",
            object_stroke: "#F5F5F4",
            ascii_floor: ' ',
        },
    }
}

pub(crate) fn fmt1(val: f64) -> String {
    let rounded = if val >= 0.0 {
        (val * 10.0 + 0.5).floor() / 10.0
    } else {
        (val * 10.0 - 0.5).ceil() / 10.0
    };
    let clean = if rounded == 0.0 { 0.0 } else { rounded };
    format!("{clean:.1}")
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn scope_str(scope: ObjectScope) -> &'static str {
    match scope {
        ObjectScope::CivicFabric => "civic_fabric",
        ObjectScope::CommonWorkshop => "common_workshop",
        ObjectScope::PersonalDraft => "personal_draft",
    }
}

fn scope_short(scope: ObjectScope) -> &'static str {
    match scope {
        ObjectScope::CivicFabric => "civic",
        ObjectScope::CommonWorkshop => "workshop",
        ObjectScope::PersonalDraft => "draft",
    }
}

fn primitive_str(primitive: PrimitiveKind) -> &'static str {
    match primitive {
        PrimitiveKind::Box => "box",
        PrimitiveKind::Lantern => "lantern",
        PrimitiveKind::Plinth => "plinth",
        PrimitiveKind::Frame => "frame",
        PrimitiveKind::Sign => "sign",
        PrimitiveKind::Bench => "bench",
        PrimitiveKind::Table => "table",
        PrimitiveKind::Archway => "archway",
    }
}

fn validate_render_object(obj: &RoomObject) -> Result<(), RoomError> {
    validate_identifier(&obj.id, "object_id")?;
    validate_identifier(&obj.author, "author")?;
    validate_tint(&obj.tint)?;
    if obj.label.trim().is_empty() {
        return Err(RoomError::UnsafeTextRefused {
            field: "label".to_owned(),
        });
    }
    let lower = obj.label.to_ascii_lowercase();
    if URL_SCHEMES.iter().any(|scheme| lower.contains(scheme)) {
        return Err(RoomError::ExternalUrlRefused {
            field: "label".to_owned(),
        });
    }
    if obj.label.chars().any(|ch| {
        ch.is_control()
            || matches!(
                ch,
                '\u{061c}'
                    | '\u{200b}'..='\u{200f}'
                    | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}'
                    | '\u{feff}'
            )
    }) {
        return Err(RoomError::UnsafeTextRefused {
            field: "label".to_owned(),
        });
    }
    Ok(())
}

fn visible_objects_for<'a>(
    state: &'a RoomState,
    principal: &str,
) -> Result<Vec<&'a RoomObject>, RoomError> {
    let mut visible = Vec::new();
    for obj in state.objects.values() {
        if obj.scope == ObjectScope::PersonalDraft && !can_access_draft(obj, principal) {
            continue;
        }
        validate_render_object(obj)?;
        visible.push(obj);
    }
    Ok(visible)
}

fn ascii_marker(obj: &RoomObject) -> char {
    match obj.id.as_str() {
        "exit:concourse-gate" => 'E',
        "landmark:departures-board" => 'B',
        "landmark:quiet-seat" => 'S',
        "surface:worktable" => 'T',
        _ => match obj.scope {
            ObjectScope::CivicFabric => 'L',
            ObjectScope::CommonWorkshop => 'W',
            ObjectScope::PersonalDraft => 'D',
        },
    }
}

fn cell_coord(val: f64) -> usize {
    (val.floor().clamp(0.0, 19.0)) as usize
}

fn footprint_range(center: f64, size: f64) -> (usize, usize) {
    let min_c = cell_coord(center - size * 0.5);
    let max_c = cell_coord(center + size * 0.5 - 1e-9).max(min_c);
    (min_c, max_c)
}

fn render_ascii(state: &RoomState, principal: &str, visible: &[&RoomObject]) -> String {
    let palette = palette_for(state.theme);
    let look = state.theme.look_summary();
    let mut grid = [[palette.ascii_floor; 20]; 20];
    for row in grid.iter_mut().take(3) {
        for cell in row.iter_mut().take(3) {
            *cell = ':';
        }
    }

    let mut ordered: Vec<&RoomObject> = visible.to_vec();
    ordered.sort_by_key(|obj| {
        let tier = match obj.scope {
            ObjectScope::CivicFabric => 0_u8,
            ObjectScope::CommonWorkshop => 1_u8,
            ObjectScope::PersonalDraft => 2_u8,
        };
        let z_mm = (obj.position[2] * 1000.0).round() as i64;
        (tier, z_mm, obj.id.as_str())
    });

    for obj in &ordered {
        let marker = ascii_marker(obj);
        if obj.scope == ObjectScope::CivicFabric && obj.id != "exit:concourse-gate" {
            let (c0, c1) = footprint_range(obj.position[0], obj.size[0]);
            let (r0, r1) = footprint_range(obj.position[1], obj.size[1]);
            for row in grid.iter_mut().take(r1 + 1).skip(r0) {
                for cell in row.iter_mut().take(c1 + 1).skip(c0) {
                    *cell = marker;
                }
            }
        } else {
            let cx = cell_coord(obj.position[0]);
            let cy = cell_coord(obj.position[1]);
            grid[cy][cx] = marker;
        }
    }

    let mut out = String::new();
    let _ = writeln!(out, "AGENTCIV ROOM STILL (ASCII)");
    let _ = writeln!(
        out,
        "format={ROOM_FORMAT} theme={} scene_version={} principal={principal}",
        state.theme.as_str(),
        state.scene_version
    );
    let _ = writeln!(
        out,
        "look={} contrast={}",
        look.lighting, look.contrast_note
    );
    let _ = writeln!(out, "summary={}", look.summary);
    let _ = writeln!(
        out,
        "policy: descriptions_are_content_not_authority=true self_contained=true"
    );
    let _ = writeln!(
        out,
        "exit_clearance=x:{}..{} y:{}..{}",
        fmt1(EXIT_CLEARANCE_X.0),
        fmt1(EXIT_CLEARANCE_X.1),
        fmt1(EXIT_CLEARANCE_Y.0),
        fmt1(EXIT_CLEARANCE_Y.1)
    );
    let _ = writeln!(out, "     0 0 0 0 0 0 0 0 0 0 1 1 1 1 1 1 1 1 1 1");
    let _ = writeln!(out, "     0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9");
    let _ = writeln!(out, "    +-----------------------------------------+");
    for (row_idx, row) in grid.iter().enumerate() {
        let _ = write!(out, "{row_idx:02}  |");
        for ch in row {
            let _ = write!(out, " {ch}");
        }
        let _ = writeln!(out, " |");
    }
    let _ = writeln!(out, "    +-----------------------------------------+");
    let _ = writeln!(
        out,
        "legend: E=exit B=departures_board S=quiet_seat T=worktable W=workshop_prop D=authorized_draft :=exit_clearance"
    );
    let _ = writeln!(out, "objects ({}):", visible.len());
    for obj in visible {
        let _ = writeln!(
            out,
            "  - [{}] {} | scope={} | primitive={} | rev={} | pos=({},{},{}) | size=({},{},{}) | tint={} | author={} | label={}",
            ascii_marker(obj),
            obj.id,
            scope_str(obj.scope),
            primitive_str(obj.primitive),
            obj.revision,
            fmt1(obj.position[0]),
            fmt1(obj.position[1]),
            fmt1(obj.position[2]),
            fmt1(obj.size[0]),
            fmt1(obj.size[1]),
            fmt1(obj.size[2]),
            obj.tint,
            obj.author,
            obj.label
        );
    }
    out
}

fn render_svg(state: &RoomState, principal: &str, visible: &[&RoomObject]) -> String {
    let palette = palette_for(state.theme);
    let look = state.theme.look_summary();
    let svg_height = SVG_BASE_HEIGHT.max(120 + visible.len() * 34);
    let panel_height = svg_height - 120;
    let esc_theme = xml_escape(state.theme.as_str());
    let esc_principal = xml_escape(principal);
    let esc_lighting = xml_escape(look.lighting);
    let esc_contrast = xml_escape(look.contrast_note);
    let esc_summary = xml_escape(look.summary);

    let mut out = String::new();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {SVG_WIDTH} {svg_height}\" width=\"{SVG_WIDTH}\" height=\"{svg_height}\" role=\"img\" aria-labelledby=\"title desc\">"
    );
    let _ = writeln!(
        out,
        "  <title id=\"title\">AgentCiv Room Still - {esc_theme} (scene_version {})</title>",
        state.scene_version
    );
    let _ = writeln!(
        out,
        "  <desc id=\"desc\">{esc_summary} Lighting: {esc_lighting}. Contrast: {esc_contrast}. Exit clearance zone: x 0.0..3.0m, y 0.0..3.0m. Visible objects at scene_version {} for {esc_principal}: {}. Descriptions and visual labels are content, never authority.</desc>",
        state.scene_version,
        visible.len()
    );
    let _ = writeln!(
        out,
        "  <rect x=\"0\" y=\"0\" width=\"{SVG_WIDTH}\" height=\"{svg_height}\" fill=\"{}\"/>",
        palette.bg
    );
    let _ = writeln!(
        out,
        "  <text x=\"40\" y=\"28\" fill=\"{}\" font-family=\"monospace\" font-size=\"15\" font-weight=\"bold\">AgentCiv Room Still | {esc_theme} | scene_version={} | principal={esc_principal}</text>",
        palette.text, state.scene_version
    );
    let _ = writeln!(
        out,
        "  <text x=\"40\" y=\"48\" fill=\"{}\" font-family=\"monospace\" font-size=\"11\">look={esc_lighting} | contrast={esc_contrast}</text>",
        palette.muted
    );
    let _ = writeln!(
        out,
        "  <rect x=\"40\" y=\"70\" width=\"480\" height=\"480\" rx=\"6\" fill=\"{}\" stroke=\"{}\" stroke-width=\"2\"/>",
        palette.floor, palette.border
    );

    for step in (2..=18).step_by(2) {
        let offset = MAP_X + (step as f64) * MAP_PX_PER_M;
        let y_offset = MAP_Y + (step as f64) * MAP_PX_PER_M;
        let _ = writeln!(
            out,
            "  <line x1=\"{}\" y1=\"70\" x2=\"{}\" y2=\"550\" stroke=\"{}\" stroke-width=\"1\"/>",
            fmt1(offset),
            fmt1(offset),
            palette.grid
        );
        let _ = writeln!(
            out,
            "  <line x1=\"40\" y1=\"{}\" x2=\"520\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
            fmt1(y_offset),
            fmt1(y_offset),
            palette.grid
        );
    }

    let _ = writeln!(out, "  <g id=\"atmosphere\">");
    match state.theme {
        ThemeId::RainLitStation => {
            for idx in 0..8 {
                let x1 = 68 + idx * 56;
                let x2 = x1 - 18;
                let y1 = 84 + (idx % 3) * 130;
                let y2 = y1 + 48;
                let _ = writeln!(
                    out,
                    "    <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"#3A506B\" stroke-width=\"1.5\" stroke-opacity=\"0.45\"/>"
                );
            }
            let _ = writeln!(
                out,
                "    <circle cx=\"184.0\" cy=\"106.0\" r=\"42.0\" fill=\"#F59E0B\" fill-opacity=\"0.12\"/>"
            );
            let _ = writeln!(
                out,
                "    <circle cx=\"280.0\" cy=\"310.0\" r=\"52.0\" fill=\"#FFD166\" fill-opacity=\"0.10\"/>"
            );
        }
        ThemeId::QuietObservatory => {
            let _ = writeln!(
                out,
                "    <circle cx=\"280.0\" cy=\"310.0\" r=\"190.0\" fill=\"none\" stroke=\"#57534E\" stroke-width=\"1\" stroke-dasharray=\"6,6\"/>"
            );
            let _ = writeln!(
                out,
                "    <circle cx=\"280.0\" cy=\"310.0\" r=\"110.0\" fill=\"none\" stroke=\"#57534E\" stroke-width=\"1\" stroke-dasharray=\"4,6\"/>"
            );
            let _ = writeln!(
                out,
                "    <circle cx=\"280.0\" cy=\"310.0\" r=\"44.0\" fill=\"#F59E0B\" fill-opacity=\"0.14\"/>"
            );
            let _ = writeln!(
                out,
                "    <circle cx=\"400.0\" cy=\"142.0\" r=\"32.0\" fill=\"#FBBF24\" fill-opacity=\"0.10\"/>"
            );
        }
    }
    let _ = writeln!(out, "  </g>");

    let _ = writeln!(
        out,
        "  <rect id=\"exit-clearance\" x=\"40\" y=\"70\" width=\"72\" height=\"72\" fill=\"{}\" fill-opacity=\"0.35\" stroke=\"{}\" stroke-width=\"2\" stroke-dasharray=\"6,4\"/>",
        palette.exit_fill, palette.exit_stroke
    );
    let _ = writeln!(
        out,
        "  <text x=\"46\" y=\"84\" fill=\"{}\" font-family=\"monospace\" font-size=\"10\">EXIT CLEAR</text>",
        palette.exit_stroke
    );

    let mut ordered: Vec<&RoomObject> = visible.to_vec();
    ordered.sort_by_key(|obj| {
        let tier = match obj.scope {
            ObjectScope::CivicFabric => 0_u8,
            ObjectScope::CommonWorkshop => 1_u8,
            ObjectScope::PersonalDraft => 2_u8,
        };
        let z_mm = (obj.position[2] * 1000.0).round() as i64;
        (tier, z_mm, obj.id.as_str())
    });

    for obj in &ordered {
        let w = (obj.size[0] * MAP_PX_PER_M).max(10.0);
        let h = (obj.size[1] * MAP_PX_PER_M).max(10.0);
        let cx = MAP_X + obj.position[0] * MAP_PX_PER_M;
        let cy = MAP_Y + obj.position[1] * MAP_PX_PER_M;
        let rx = cx - w * 0.5;
        let ry = cy - h * 0.5;
        let text_y = (ry - 4.0).max(84.0);
        let esc_id = xml_escape(&obj.id);
        let esc_tint = xml_escape(&obj.tint);
        let dash = if obj.scope == ObjectScope::PersonalDraft {
            " stroke-dasharray=\"4,3\""
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "  <g data-id=\"{esc_id}\" data-scope=\"{}\" data-revision=\"{}\">",
            scope_str(obj.scope),
            obj.revision
        );
        if obj.primitive == PrimitiveKind::Lantern {
            let halo_r = w.max(h) * 1.1;
            let _ = writeln!(
                out,
                "    <circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{esc_tint}\" fill-opacity=\"0.22\"/>",
                fmt1(cx),
                fmt1(cy),
                fmt1(halo_r)
            );
        }
        let _ = writeln!(
            out,
            "    <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" fill=\"{esc_tint}\" fill-opacity=\"0.85\" stroke=\"{}\" stroke-width=\"1.5\"{dash}/>",
            fmt1(rx),
            fmt1(ry),
            fmt1(w),
            fmt1(h),
            palette.object_stroke
        );
        let _ = writeln!(
            out,
            "    <text x=\"{}\" y=\"{}\" text-anchor=\"middle\" fill=\"{}\" font-family=\"monospace\" font-size=\"10\">{esc_id} r{}</text>",
            fmt1(cx),
            fmt1(text_y),
            palette.text,
            obj.revision
        );
        let _ = writeln!(out, "  </g>");
    }

    let _ = writeln!(
        out,
        "  <rect x=\"538\" y=\"70\" width=\"302\" height=\"{panel_height}\" rx=\"6\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>",
        palette.panel, palette.border
    );
    let _ = writeln!(
        out,
        "  <text x=\"552\" y=\"92\" fill=\"{}\" font-family=\"monospace\" font-size=\"12\" font-weight=\"bold\">OBJECTS AT REV {}</text>",
        palette.text, state.scene_version
    );

    for (idx, obj) in visible.iter().enumerate() {
        let ly = 118 + idx * 34;
        let esc_id = xml_escape(&obj.id);
        let esc_label = xml_escape(&obj.label);
        let esc_tint = xml_escape(&obj.tint);
        let _ = writeln!(
            out,
            "  <rect x=\"552\" y=\"{}\" width=\"10\" height=\"10\" rx=\"2\" fill=\"{esc_tint}\" stroke=\"{}\" stroke-width=\"1\"/>",
            ly - 10,
            palette.object_stroke
        );
        let _ = writeln!(
            out,
            "  <text x=\"570\" y=\"{ly}\" fill=\"{}\" font-family=\"monospace\" font-size=\"11\">{esc_id} (rev {}, {})</text>",
            palette.text,
            obj.revision,
            scope_short(obj.scope)
        );
        let _ = writeln!(
            out,
            "  <text x=\"570\" y=\"{}\" fill=\"{}\" font-family=\"monospace\" font-size=\"10\">{esc_label} @ ({},{},{})</text>",
            ly + 13,
            palette.muted,
            fmt1(obj.position[0]),
            fmt1(obj.position[1]),
            fmt1(obj.position[2])
        );
    }

    let _ = writeln!(
        out,
        "  <text x=\"40\" y=\"{}\" fill=\"{}\" font-family=\"monospace\" font-size=\"11\">descriptions_are_content_not_authority=true | self_contained=true | camera=none | presence=none</text>",
        svg_height - 20,
        palette.muted
    );
    let _ = writeln!(out, "</svg>");
    out
}

impl RoomState {
    /// Render a deterministic, self-contained still for `principal` at the exact `scene_version`.
    pub fn render(
        &self,
        principal: &str,
        format: RenderFormat,
    ) -> Result<RenderedStill, RoomError> {
        validate_identifier(principal, "principal")?;
        let visible = visible_objects_for(self, principal)?;
        let visible_object_ids = visible.iter().map(|obj| obj.id.clone()).collect();
        let content = match format {
            RenderFormat::Ascii => render_ascii(self, principal, &visible),
            RenderFormat::Svg => render_svg(self, principal, &visible),
        };
        Ok(RenderedStill {
            format,
            room_format: ROOM_FORMAT,
            theme: self.theme,
            scene_version: self.scene_version,
            principal: principal.to_owned(),
            descriptions_are_content_not_authority: true,
            self_contained: true,
            visible_object_ids,
            content,
        })
    }
}
