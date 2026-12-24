//! Mermaid diagrams: ```` ```mermaid ```` blocks. `merman` parses them and lays them out, in the
//! colours of the app's theme unless the diagram names a Mermaid theme.
//!
//! It draws most diagrams as a list of shapes. The rest, such as those with actors, icons or bold
//! labels, it can only draw as SVG, which takes several times as long. `figure` turns both into
//! the shapes that the app paints and typesets.

mod figure;
mod font;
mod geometry;
mod source;
mod theme;

use merman::svg::SvgPipeline;
use merman::theme::ThemePrecedence;
use merman::{MermaidConfig, RenderError, Renderer};
use serde_json::json;
use tephra_plugin_api::{export_plugin, BlockRequest, Colors, Figure, Output, Plugin};
use usvg::{Resolvers, Tree};

pub struct Mermaid;

export_plugin!(Mermaid);

impl Plugin for Mermaid {
    fn render_block(request: &BlockRequest) -> Output {
        match draw(request) {
            Ok(figure) => Output::Figure(figure),
            Err(e) => Output::Message { text: format!("Mermaid: {e}"), error: true },
        }
    }
}

fn draw(request: &BlockRequest) -> Result<Figure, String> {
    let code = source::plain(&request.code);
    let renderer = renderer(&request.colors).map_err(|e| e.to_string())?;
    let shapes = renderer.default_draw_list_request().with_expand_markers(true);
    match renderer.render_draw_list_with(&code, shapes, Default::default()) {
        Ok(drawing) => Ok(figure::of_drawing(&drawing, request.width, request.colors.background)),
        Err(e @ (RenderError::Parse(_) | RenderError::NoDiagram)) => Err(e.to_string()),
        Err(_) => {
            let svg = renderer.render_svg(&code).map_err(|e| e.to_string())?;
            let resolvers = Resolvers { font: &font::InterfaceFont, ..Default::default() };
            let tree = Tree::from_str(svg.svg(), &Default::default(), &resolvers).map_err(|e| e.to_string())?;
            Ok(figure::of_svg(&tree, request.width))
        }
    }
}

fn renderer(colors: &Colors) -> Result<Renderer, RenderError> {
    let theme = theme::of(colors)?.with_precedence(ThemePrecedence::Source);
    Ok(Renderer::builder()
        .with_site_config(MermaidConfig::from_value(site_config()))
        .with_line_text_measurer(font::InterfaceFont)
        .with_native_theme(theme)
        .with_svg_pipeline(SvgPipeline::resvg_safe())
        .build()
        .expect("the options don't depend on the diagram"))
}

/// What a drawing made of shapes and plain text needs. A diagram can't change the settings listed
/// under `secure`.
fn site_config() -> serde_json::Value {
    json!({
        "look": "classic",
        "htmlLabels": false,
        "flowchart": { "htmlLabels": false },
        "class": { "htmlLabels": false },
        "secure": ["secure", "securityLevel", "startOnLoad", "maxTextSize", "maxEdges", "suppressErrorRendering", "look", "layout", "htmlLabels", "themeCSS"],
    })
}

#[cfg(test)]
mod tests;
