use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::budget;
use crate::guide::{GuideOptions, PillarScore};
use crate::history::compute_overview_snapshot;
use crate::plugins;
use crate::{PeracError, Workspace};

/// Output format for shareable workspace reports and badges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportFormat {
    #[default]
    Markdown,
    Svg,
    Json,
}

/// Portable, path-scrubbed summary of workspace health, trust, budget, routing, and harnesses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceReport {
    pub health_score: u8,
    pub grade: String,
    pub trust_score: u8,
    pub active_assets: usize,
    pub total_tokens: usize,
    pub lazy_tokens: usize,
    pub routing_accuracy: Option<f64>,
    pub plugins: usize,
    pub detected_harnesses: Vec<String>,
    pub pillars: Vec<PillarScore>,
}

/// Computes a portable [`WorkspaceReport`] in a single read-only pass over `ws`.
pub fn build_report(ws: &Workspace, opts: &GuideOptions) -> Result<WorkspaceReport, PeracError> {
    let overview = compute_overview_snapshot(ws, opts)?;
    let lazy_tokens = budget::lazy_mode_tokens(&overview.active_items);
    let plugins = plugins::list(ws).len();
    let mut detected_harnesses: Vec<String> = overview
        .doctor
        .per_harness
        .iter()
        .filter(|h| h.present)
        .map(|h| h.target.as_str().to_string())
        .collect();
    detected_harnesses.sort();
    detected_harnesses.dedup();

    Ok(WorkspaceReport {
        health_score: overview.guide.health_score,
        grade: overview.guide.grade,
        trust_score: overview.guide.trust_score,
        active_assets: overview.guide.active_assets,
        total_tokens: overview.guide.total_tokens,
        lazy_tokens,
        routing_accuracy: overview.guide.routing_accuracy,
        plugins,
        detected_harnesses,
        pillars: overview.guide.pillars,
    })
}

/// Renders a self-contained flat SVG shield badge for `report` with zero filesystem paths.
pub fn render_svg_badge(report: &WorkspaceReport) -> String {
    let left_text = "PerAc";
    let right_text = format!(
        "{} {}/100 · Trust {}",
        report.grade, report.health_score, report.trust_score
    );
    let right_color = match report.grade.trim() {
        "A" | "B" => "#10b981",
        "C" => "#f59e0b",
        _ => "#ef4444",
    };

    let left_width = 54usize;
    let right_width = (right_text.chars().count() * 7 + 18).max(120);
    let total_width = left_width + right_width;
    let left_x_10 = left_width * 5;
    let right_x_10 = (left_width * 10) + (right_width * 5);

    let left_escaped = xml_escape(left_text);
    let right_escaped = xml_escape(&right_text);
    let aria_escaped = xml_escape(&format!("{left_text}: {right_text}"));

    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{total_width}\" height=\"20\" role=\"img\" aria-label=\"{aria_escaped}\">\
<title>{aria_escaped}</title>\
<linearGradient id=\"s\" x2=\"0\" y2=\"100%\">\
<stop offset=\"0\" stop-color=\"#bbb\" stop-opacity=\".1\"/>\
<stop offset=\"1\" stop-opacity=\".1\"/>\
</linearGradient>\
<clipPath id=\"r\">\
<rect width=\"{total_width}\" height=\"20\" rx=\"3\" fill=\"#fff\"/>\
</clipPath>\
<g clip-path=\"url(#r)\">\
<rect width=\"{left_width}\" height=\"20\" fill=\"#1e293b\"/>\
<rect x=\"{left_width}\" width=\"{right_width}\" height=\"20\" fill=\"{right_color}\"/>\
<rect width=\"{total_width}\" height=\"20\" fill=\"url(#s)\"/>\
</g>\
<g fill=\"#fff\" text-anchor=\"middle\" font-family=\"Verdana,Geneva,DejaVu Sans,sans-serif\" text-rendering=\"geometricPrecision\" font-size=\"110\">\
<text aria-hidden=\"true\" x=\"{left_x_10}\" y=\"150\" fill=\"#010101\" fill-opacity=\".3\" transform=\"scale(.1)\">{left_escaped}</text>\
<text x=\"{left_x_10}\" y=\"140\" transform=\"scale(.1)\" fill=\"#fff\">{left_escaped}</text>\
<text aria-hidden=\"true\" x=\"{right_x_10}\" y=\"150\" fill=\"#010101\" fill-opacity=\".3\" transform=\"scale(.1)\">{right_escaped}</text>\
<text x=\"{right_x_10}\" y=\"140\" transform=\"scale(.1)\" fill=\"#fff\">{right_escaped}</text>\
</g>\
</svg>"
    )
}

/// Renders a clean shareable Markdown summary for `report` with zero filesystem paths.
pub fn render_markdown(report: &WorkspaceReport) -> String {
    let saved_tokens = report.total_tokens.saturating_sub(report.lazy_tokens);
    let savings_pct = if report.total_tokens > 0 {
        (saved_tokens as f64 / report.total_tokens as f64) * 100.0
    } else {
        0.0
    };
    let routing_text = match report.routing_accuracy {
        Some(acc) => format!("{:.1}%", acc * 100.0),
        None => "N/A".to_string(),
    };
    let harnesses_text = if report.detected_harnesses.is_empty() {
        "none".to_string()
    } else {
        report.detected_harnesses.join(", ")
    };

    let mut md = String::new();
    let _ = writeln!(md, "# PerAc Workspace Report\n");
    let _ = writeln!(
        md,
        "- **Health Score:** {}/100 (Grade {})",
        report.health_score, report.grade
    );
    let _ = writeln!(md, "- **Trust Score:** {}/100", report.trust_score);
    let _ = writeln!(md, "- **Active Assets:** {}", report.active_assets);
    let _ = writeln!(
        md,
        "- **Standing Context Budget:** {} tokens (Lazy mode: {} tokens, {:.0}% savings)",
        report.total_tokens, report.lazy_tokens, savings_pct
    );
    let _ = writeln!(md, "- **Routing Accuracy:** {routing_text}");
    let _ = writeln!(md, "- **Active Plugins:** {}", report.plugins);
    let _ = writeln!(md, "- **Detected Harnesses:** {harnesses_text}");

    let _ = writeln!(md, "\n## Health Pillars\n");
    let _ = writeln!(md, "| Pillar | Score | Max | Summary |");
    let _ = writeln!(md, "| ------ | ----: | --: | ------- |");
    for pillar in &report.pillars {
        let name = escape_md_cell(&pillar.pillar);
        let summary = escape_md_cell(&pillar.summary);
        let _ = writeln!(
            md,
            "| {name} | {} | {} | {summary} |",
            pillar.score, pillar.max_score
        );
    }

    md
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_md_cell(input: &str) -> String {
    input.replace('|', "\\|").replace('\n', " ")
}
