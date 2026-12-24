//! The app's colours as a theme for diagrams.

use merman::theme::{Appearance, ThemeCompiler, ThemeError, ThemeSelection};
use serde_json::json;
use tephra_plugin_api::{Colors, Rgba};

const ACCENT: Rgba = Rgba(0x4c, 0x8d, 0xd6, 1.0);

pub fn of(colors: &Colors) -> Result<ThemeSelection, ThemeError> {
    let canvas = Rgba(colors.background.0, colors.background.1, colors.background.2, 1.0);
    let ink = mix(canvas, colors.text, 1.0);
    let muted = mix(canvas, colors.muted, 1.0);
    let dark = luminance(canvas) < 0.5;
    let appearance = if dark { "dark" } else { "light" };
    let document = json!({
        "schema_version": 2,
        "id": "app",
        "name": "App",
        "default_appearance": appearance,
        "form": { "radius": 5, "container_radius": 5, "stroke_width": 1.2, "connector_width": 1.4 },
        "appearances": { appearance: {
            "seed": { "canvas": hex(canvas), "ink": hex(ink), "accent": hex(ACCENT) },
            "roles": {
                "surface.node": hex(mix(canvas, ACCENT, if dark { 0.2 } else { 0.1 })),
                "surface.container": hex(mix(canvas, ink, 0.04)),
                "stroke.border": hex(mix(canvas, ACCENT, 0.75)),
                "stroke.connector": hex(muted),
                "text.primary": hex(ink),
                "text.muted": hex(muted),
                "text.title": hex(ink),
            },
        } },
    });
    let theme = ThemeCompiler::new().compile_json(document.to_string().as_bytes(), Some(if dark { Appearance::Dark } else { Appearance::Light }))?;
    Ok(ThemeSelection::compiled(theme))
}

/// `share` of `over`, itself possibly see-through, on `under`.
fn mix(under: Rgba, over: Rgba, share: f32) -> Rgba {
    let a = (over.3 * share).clamp(0.0, 1.0);
    let c = |u: u8, o: u8| (u as f32 * (1.0 - a) + o as f32 * a).round() as u8;
    Rgba(c(under.0, over.0), c(under.1, over.1), c(under.2, over.2), 1.0)
}

fn luminance(c: Rgba) -> f32 {
    (0.299 * c.0 as f32 + 0.587 * c.1 as f32 + 0.114 * c.2 as f32) / 255.0
}

fn hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}
